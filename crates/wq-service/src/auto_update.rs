//! The updates WeQuant starts by itself, for a data root whose settings have them on: whether one starts now, decided
//! here alone, and what there was so far (docs/app-format.md, 自动更新).
//!
//! New trading days are tried once, by the user's own update too; where BaoStock had not published them, again after an
//! hour. Three a day are started at most, whatever came of them. Once BaoStock turns this computer away none is, until a
//! download the user started went well or a check of the connection did.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use wq_data::update::{last_closed, midnight, today};
use wq_store::TradingDays;
use wq_store::date::{iso, parse_timestamp, timestamp};

use crate::Context;
use crate::error::not_written;
use crate::files::{self, NotWritten};
use crate::jobs::{End, Job};
use crate::models::{
    AutoUpdate, AutoUpdateRests, DataStatus, ErrorBody, ErrorDetail, RestsWhy, SourceKind, SourceState,
};
use crate::operations::Answer;
use crate::root_settings;
use crate::types::Exit;

const FILE: &str = "auto_update.json";
const MOST_A_DAY: u32 = 3;
const HOUR: i64 = 3_600;
/// The jobs that ask BaoStock.
const DOWNLOADS: [&str; 6] = [
    "data_build",
    "data_update",
    "data_backfill",
    "data_extend",
    "data_fill",
    "data_refetch",
];
/// One change of the file at a time.
static CHANGING: Mutex<()> = Mutex::new(());

/// What there was so far. It is kept beside the App's settings, not in a data root: BaoStock turns away a computer,
/// whichever data it asks for.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    /// How many were started, on the last day any was.
    started: Option<Started>,
    /// What came of the last update of each data root, by its folder.
    tried: IndexMap<String, Tried>,
    halted: Option<Halted>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Started {
    /// In Shanghai.
    day: String,
    times: u32,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Tried {
    /// The last trading day that had closed.
    closed: String,
    how: How,
    at: String,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum How {
    NotPublished,
    /// By the user.
    Cancelled,
    /// It ended in any other way: what is due after it, it could not do.
    Ended,
}

/// How BaoStock turned this computer away.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Halted {
    kind: SourceKind,
    number: Option<String>,
    /// Until when, for a day's last request; None: until it is asked something again and answers.
    until: Option<String>,
}

impl Halted {
    fn of(source: &SourceState) -> Option<Halted> {
        let halts = matches!(
            source.kind,
            SourceKind::Blocked
                | SourceKind::LoginRefused
                | SourceKind::Outdated
                | SourceKind::TakenOver
                | SourceKind::DayLimit
        );
        halts.then(|| Halted {
            kind: source.kind,
            number: source.number.clone(),
            until: source.next_at.clone(),
        })
    }

    fn lasts(&self, now: i64) -> bool {
        let until = self.until.as_deref().and_then(parse_timestamp);
        until.is_none_or(|until| now < until)
    }
}

/// What the queue has before an update.
#[derive(Clone, Copy, PartialEq)]
pub enum Ahead {
    /// Nothing that keeps it from asking BaoStock soon.
    Nothing,
    /// An update of the same data.
    Update,
    /// Another job that asks BaoStock and does not give way.
    Busy,
}

/// What the data root itself says.
#[derive(Clone)]
pub struct Facts {
    home: String,
    on: bool,
    due: bool,
    /// The last trading day that has closed.
    closed: String,
    rolled_back: bool,
    damaged: bool,
    now: i64,
}

impl Facts {
    pub fn of(status: &DataStatus, context: &Context) -> Facts {
        let now = (context.fresh.now)();
        let settings = root_settings::load(Path::new(&status.home));
        Facts {
            home: status.home.clone(),
            on: settings.is_ok_and(|found| found.settings.auto_update()),
            due: status.update_due == Some(true),
            closed: closed(&status.home, &now),
            rolled_back: status.rolled_back_from.is_some(),
            damaged: !status.unreadable_versions.is_empty(),
            now: seconds(&now),
        }
    }

    fn judged(&self, ahead: Ahead, saved: &Saved) -> AutoUpdate {
        let rests = self.on.then(|| self.rests(ahead, saved)).flatten();
        AutoUpdate {
            on: self.on,
            start: self.on && self.due && ahead == Ahead::Nothing && rests.is_none(),
            rests,
        }
    }

    /// Why none starts though they are on.
    fn rests(&self, ahead: Ahead, saved: &Saved) -> Option<AutoUpdateRests> {
        if let Some(halted) = saved.halted.as_ref().filter(|halted| halted.lasts(self.now)) {
            return Some(AutoUpdateRests {
                kind: Some(halted.kind),
                number: halted.number.clone(),
                next_at: halted.until.clone(),
                ..rests(RestsWhy::Source)
            });
        }
        if !self.due || ahead == Ahead::Update {
            return None;
        }
        let tried = saved.tried.get(&self.home).filter(|tried| tried.closed >= self.closed);
        let today = today(self.now);
        let started = saved.started.as_ref().filter(|started| started.day == iso(today));
        let until = |why, time| AutoUpdateRests {
            next_at: Some(timestamp(time)),
            ..rests(why)
        };
        match tried.map(|tried| (tried.how, seconds(&tried.at) + HOUR)) {
            _ if self.rolled_back => Some(rests(RestsWhy::RolledBack)),
            _ if self.damaged => Some(rests(RestsWhy::Damaged)),
            Some((How::Cancelled, _)) => Some(rests(RestsWhy::Cancelled)),
            Some((How::Ended, _)) => Some(rests(RestsWhy::Unfinished)),
            _ if ahead == Ahead::Busy => Some(rests(RestsWhy::Busy)),
            _ if started.is_some_and(|started| started.times >= MOST_A_DAY) => {
                Some(until(RestsWhy::Often, midnight(today + 1)))
            }
            Some((How::NotPublished, again)) if self.now < again => Some(until(RestsWhy::NotPublished, again)),
            _ => None,
        }
    }
}

fn rests(why: RestsWhy) -> AutoUpdateRests {
    AutoUpdateRests {
        why,
        kind: None,
        number: None,
        next_at: None,
    }
}

/// Whether an update starts now by itself, for the page to do.
pub fn judge(facts: &Facts, context: &Context) -> AutoUpdate {
    let saved = file(context).map(|file| load(&file)).unwrap_or_default();
    let ahead = context.jobs.as_ref().map(|queue| queue.ahead_of_update(&facts.home));
    let judged = facts.judged(ahead.unwrap_or(Ahead::Nothing), &saved);
    AutoUpdate {
        start: judged.start && ahead.is_some(), // else nothing starts a job
        ..judged
    }
}

/// Counts the update that starts by itself now; refused where none is to.
pub fn begin(facts: &Facts, ahead: Ahead, context: &Context) -> Answer<()> {
    let mut judged = None;
    change(context, |saved| {
        let found = facts.judged(ahead, saved);
        if found.start {
            let day = iso(today(facts.now));
            let times = saved.started.take().filter(|started| started.day == day);
            let times = 1 + times.map_or(0, |started| started.times);
            saved.started = Some(Started { day, times });
        }
        judged = Some(found);
    })
    .map_err(|error| not_written(&error, vec![]))?;
    match judged {
        Some(AutoUpdate {
            start: false, rests, ..
        }) => Err(refusal(rests.map(|rests| rests.why))),
        _ => Ok(()),
    }
}

/// Takes note of what came of a job that began then. One that WeQuant's end cut short was no try.
pub fn ended(job: &Job, end: &End, result: Option<&str>, began: Option<&str>, context: &Context) {
    if !DOWNLOADS.contains(&job.kind.as_str()) {
        return;
    }
    let result: Value = result
        .and_then(|result| serde_json::from_str(result).ok())
        .unwrap_or_default();
    let source = match end {
        End::Failed(_) => job.source.clone(),
        End::Done => SourceState::deserialize(&result["stopped"]["source"]).ok(),
        _ => None,
    };
    let halted = source.as_ref().and_then(Halted::of);
    let how = match end {
        _ if halted.is_some() || job.kind != "data_update" => None,
        End::Interrupted => None,
        End::Cancelled => Some(How::Cancelled),
        End::Done if source.is_none() && !result["waiting"].is_null() => Some(How::NotPublished),
        End::Done | End::Failed(_) | End::Crashed(_) => Some(How::Ended),
    };
    let now = (context.fresh.now)();
    // A day that closed while it ran is for the next one, unless the user wants none now.
    let of = began.filter(|_| how != Some(How::Cancelled)).unwrap_or(&now);
    let tried = how.map(|how| Tried {
        closed: closed(&job.home, of),
        how,
        at: now.clone(),
    });
    let _ = change(context, |saved| {
        if let Some(halted) = halted {
            saved.halt(halted);
        } else if matches!(end, End::Done) && source.is_none() {
            saved.go_on();
        }
        if let Some(tried) = tried {
            saved.tried.insert(job.home.clone(), tried);
        }
    }); // what the disk does not take is as if there had been no such job
}

/// BaoStock answered all the user had it asked.
pub fn answered(context: &Context) {
    let _ = change(context, Saved::go_on);
}

/// The user turns them on: what is due is tried, whatever came of it before.
pub fn turned_on(home: &str, context: &Context) -> Result<(), NotWritten> {
    change(context, |saved| {
        saved.tried.shift_remove(home);
    })
}

impl Saved {
    /// A day's last request says nothing of what kept WeQuant from asking before it.
    fn halt(&mut self, halted: Halted) {
        let lasting = self.halted.as_ref().is_some_and(|there| there.until.is_none());
        if !(lasting && halted.until.is_some()) {
            self.halted = Some(halted);
        }
    }

    /// The day's requests are used up all the same.
    fn go_on(&mut self) {
        self.halted.take_if(|halted| halted.until.is_none());
    }
}

/// The refusal of an update that is not to start by itself; why is None where they are off or none is due.
pub fn refusal(why: Option<RestsWhy>) -> ErrorBody {
    let hint = match why {
        None => "自动更新没有打开，或者没有要更新的，或者更新已经在做了",
        Some(RestsWhy::Source) => "BaoStock 上次没有让 WeQuant 下载，自动更新先停着：请用“检查连接”看看，通过了就恢复",
        Some(RestsWhy::NotPublished) => "最新一天的数据 BaoStock 还没有公布，过一小时再自动更新",
        Some(RestsWhy::Cancelled) => "这几天的更新取消过，自动更新等下一个新交易日：现在就要的话，请自己点“更新到今天”",
        Some(RestsWhy::Unfinished) => {
            "这几天的更新试过了，没有做完，自动更新等下一个新交易日：请自己点“更新到今天”再试"
        }
        Some(RestsWhy::Often) => "今天已经自动更新过 3 次，明天再自动更新：现在就要的话，请自己点“更新到今天”",
        Some(RestsWhy::RolledBack) => "你退回过旧版本，所以不自动更新：要用新数据的话，请自己点“更新到今天”",
        Some(RestsWhy::Damaged) => "有的数据读不出来，所以不自动更新：请先到数据页看看是哪里坏了",
        Some(RestsWhy::Busy) => "别的任务正在从 BaoStock 下载，等它做完再自动更新",
    };
    let message = "no update starts by itself now";
    let detail = ErrorDetail {
        hint: Some(hint.into()),
        ..ErrorDetail::new("auto_update_rests", message, vec!["auto".into()])
    };
    ErrorBody::new(Exit::Locked, message, vec![detail], true)
}

/// The last trading day that had closed at a time, as home's calendar has it.
fn closed(home: &str, at: &str) -> String {
    let calendar = TradingDays::read(Path::new(home)).ok().flatten();
    iso(last_closed(calendar.as_ref(), seconds(at)))
}

fn seconds(time: &str) -> i64 {
    parse_timestamp(time).unwrap_or_default()
}

fn file(context: &Context) -> Option<PathBuf> {
    let settings = context.settings.as_ref().or(context.app_settings.as_ref())?;
    Some(settings.with_file_name(FILE))
}

/// Nothing where it does not read.
fn load(file: &Path) -> Saved {
    let bytes = files::read(file).ok();
    bytes
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn change(context: &Context, change: impl FnOnce(&mut Saved)) -> Result<(), NotWritten> {
    let Some(file) = file(context) else { return Ok(()) };
    let _one = CHANGING.lock().unwrap_or_else(PoisonError::into_inner);
    let before = load(&file);
    let mut saved = before.clone();
    change(&mut saved);
    if saved == before {
        return Ok(());
    }
    let text = serde_json::to_string_pretty(&saved).expect("what is saved serializes");
    files::write(&file, format!("{text}\n").as_bytes())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::files::tests::{Folder, folder};
    use crate::json::Object;
    use crate::models::JobState;
    use crate::types::Params;

    /// Tuesday 2026-01-06, seven in the evening in Shanghai, when that day has closed.
    const NOW: &str = "2026-01-06T11:00:00+00:00";

    fn fresh(name: &str) -> (Folder, Context) {
        let base = folder(&format!("auto-update-{name}"));
        let mut context = Context {
            settings: Some(base.join("settings.json")),
            ..Context::default()
        };
        context.fresh.now = || NOW.into();
        (base, context)
    }

    /// Data that lacks the last closed day, with automatic updates on.
    fn due(closed: &str, now: &str) -> Facts {
        Facts {
            home: "data".into(),
            on: true,
            due: true,
            closed: closed.into(),
            rolled_back: false,
            damaged: false,
            now: seconds(now),
        }
    }

    fn tuesday() -> Facts {
        due("2026-01-06", NOW)
    }

    fn judged(facts: &Facts, ahead: Ahead, context: &Context) -> (bool, Option<AutoUpdateRests>) {
        let found = facts.judged(ahead, &load(&file(context).unwrap()));
        (found.start, found.rests)
    }

    /// Whether one starts, why not, and until when.
    fn found(facts: &Facts, context: &Context) -> (bool, Option<RestsWhy>, Option<String>) {
        let (start, rests) = judged(facts, Ahead::Nothing, context);
        let why = rests.as_ref().map(|rests| rests.why);
        (start, why, rests.and_then(|rests| rests.next_at))
    }

    fn rests_for(why: RestsWhy) -> (bool, Option<RestsWhy>, Option<String>) {
        (false, Some(why), None)
    }

    const STARTS: (bool, Option<RestsWhy>, Option<String>) = (true, None, None);

    fn source(kind: SourceKind, next_at: Option<&str>) -> SourceState {
        SourceState {
            kind,
            number: Some("10001011".into()),
            next_at: next_at.map(String::from),
            until: None,
            tries: 1,
            missing: None,
        }
    }

    /// A job of the user's that began and ended now.
    fn ends(kind: &str, end: &End, source: Option<SourceState>, result: &Value, context: &Context) {
        let job = Job {
            id: 1,
            kind: kind.into(),
            auto: false,
            home: "data".into(),
            request: Object::new(),
            state: JobState::Running,
            position: None,
            stage: "start".into(),
            fraction: 0.0,
            params: Params::new(),
            error: None,
            source,
            kept: None,
            created_at: NOW.into(),
            started_at: Some(NOW.into()),
            ended_at: None,
            seq: 1,
            committing: false,
        };
        ended(&job, end, Some(&result.to_string()), Some(NOW), context);
    }

    fn failed() -> End {
        End::Failed(ErrorBody::new(Exit::Unreachable, "", vec![], true))
    }

    #[test]
    fn one_starts_when_it_is_due_unless_the_data_or_another_job_is_in_the_way() {
        let (_base, context) = fresh("facts");
        let facts = tuesday();
        assert_eq!(found(&facts, &context), STARTS);
        let nothing = (false, None, None);
        assert_eq!(
            found(
                &Facts {
                    on: false,
                    ..facts.clone()
                },
                &context
            ),
            nothing
        );
        assert_eq!(
            found(
                &Facts {
                    due: false,
                    ..facts.clone()
                },
                &context
            ),
            nothing
        );
        let rolled_back = Facts {
            rolled_back: true,
            ..facts.clone()
        };
        assert_eq!(found(&rolled_back, &context), rests_for(RestsWhy::RolledBack));
        let damaged = Facts {
            damaged: true,
            ..facts.clone()
        };
        assert_eq!(found(&damaged, &context), rests_for(RestsWhy::Damaged));
        assert_eq!(judged(&facts, Ahead::Update, &context), (false, None));
        assert_eq!(
            judged(&facts, Ahead::Busy, &context),
            (false, Some(rests(RestsWhy::Busy)))
        );
    }

    #[test]
    fn days_are_tried_once_until_another_has_closed_unless_the_user_turns_it_on_again() {
        let ways = [
            (End::Cancelled, RestsWhy::Cancelled),
            (failed(), RestsWhy::Unfinished),
            (End::Crashed(String::new()), RestsWhy::Unfinished),
        ];
        for (n, (end, why)) in ways.into_iter().enumerate() {
            let (_base, context) = fresh(&format!("once-{n}"));
            ends("data_update", &end, None, &Value::Null, &context);
            assert_eq!(found(&tuesday(), &context), rests_for(why));
            assert_eq!(found(&due("2026-01-07", "2026-01-07T11:00:00+00:00"), &context), STARTS);
            turned_on("data", &context).unwrap();
            assert_eq!(found(&tuesday(), &context), STARTS);
        }
    }

    #[test]
    fn an_update_that_the_end_of_wequant_cut_short_was_no_try() {
        let (_base, context) = fresh("interrupted");
        ends("data_update", &End::Interrupted, None, &Value::Null, &context);
        assert_eq!(found(&tuesday(), &context), STARTS);
    }

    /// At 19:00 the day was not published: at 20:00 again. After the third start the next is on the next day, which in
    /// Shanghai begins at 16:00 UTC.
    #[test]
    fn a_day_not_published_is_tried_each_hour_and_none_starts_more_than_three_times_a_day() {
        let (_base, context) = fresh("not-published");
        ends(
            "data_update",
            &End::Done,
            None,
            &json!({"waiting": "2026-01-06"}),
            &context,
        );
        let at = |now: &str| found(&due("2026-01-06", now), &context);
        let again = "2026-01-06T12:00:00+00:00";
        assert_eq!(
            at("2026-01-06T11:59:59+00:00"),
            (false, Some(RestsWhy::NotPublished), Some(again.into()))
        );
        assert_eq!(at(again), STARTS);

        let facts = due("2026-01-06", again);
        for _ in 0..3 {
            begin(&facts, Ahead::Nothing, &context).unwrap();
        }
        let midnight = "2026-01-06T16:00:00+00:00";
        assert_eq!(at(again), (false, Some(RestsWhy::Often), Some(midnight.into())));
        let refused = begin(&facts, Ahead::Nothing, &context).unwrap_err();
        assert_eq!(refused.detail[0].code, "auto_update_rests");
        assert_eq!(at(midnight), STARTS);
    }

    /// History is turned away, an update that did a part of the days, and either is known with nothing due.
    #[test]
    fn once_baostock_turns_wequant_away_none_starts_until_it_answers_the_user() {
        let kinds = [
            SourceKind::Blocked,
            SourceKind::LoginRefused,
            SourceKind::Outdated,
            SourceKind::TakenOver,
        ];
        let next_week = due("2026-01-13", "2026-01-13T11:00:00+00:00");
        for (n, kind) in kinds.into_iter().enumerate() {
            let (_base, context) = fresh(&format!("halted-{n}"));
            let there = source(kind, None);
            let halted = AutoUpdateRests {
                kind: Some(kind),
                number: Some("10001011".into()),
                ..rests(RestsWhy::Source)
            };
            ends("data_backfill", &failed(), Some(there.clone()), &Value::Null, &context);
            for facts in [
                next_week.clone(),
                Facts {
                    due: false,
                    ..tuesday()
                },
            ] {
                assert_eq!(judged(&facts, Ahead::Nothing, &context), (false, Some(halted.clone())));
            }
            ends("data_fill", &End::Done, None, &json!({}), &context);
            assert_eq!(found(&tuesday(), &context), STARTS);

            let part = json!({"waiting": null, "stopped": {"source": there, "kept": null}});
            ends("data_update", &End::Done, None, &part, &context);
            assert_eq!(judged(&next_week, Ahead::Nothing, &context), (false, Some(halted)));
            answered(&context);
            assert_eq!(found(&tuesday(), &context), STARTS, "the days were not tried");
        }
    }

    #[test]
    fn a_day_s_last_request_stops_them_until_midnight_and_changes_nothing_about_a_blacklist() {
        let (_base, context) = fresh("day-limit");
        let midnight = "2026-01-06T16:00:00+00:00";
        let limit = source(SourceKind::DayLimit, Some(midnight));
        ends("data_update", &failed(), Some(limit.clone()), &Value::Null, &context);
        answered(&context);
        assert_eq!(
            found(&tuesday(), &context),
            (false, Some(RestsWhy::Source), Some(midnight.into()))
        );
        assert_eq!(found(&due("2026-01-06", midnight), &context), STARTS);

        ends(
            "data_refetch",
            &failed(),
            Some(source(SourceKind::Blocked, None)),
            &Value::Null,
            &context,
        );
        ends("data_backfill", &failed(), Some(limit), &Value::Null, &context);
        assert_eq!(
            found(&due("2026-01-06", midnight), &context),
            rests_for(RestsWhy::Source)
        );
    }

    #[test]
    fn a_file_that_does_not_read_counts_as_none() {
        let (_base, context) = fresh("damaged");
        std::fs::write(file(&context).unwrap(), "{").unwrap();
        assert_eq!(found(&tuesday(), &context), STARTS);
    }
}
