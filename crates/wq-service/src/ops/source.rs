//! What the operations that download from BaoStock share: where it is asked, what their jobs say while they wait for
//! it, and what is wrong with it, in words for the user.

use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use wq_data::Wait;
use wq_data::merge::{self, Lacking};
use wq_data::update::{Failure, Step, Watch};
use wq_source::{Again, Config, Error, Ledger, Limits, Trouble};
use wq_store::Store;
use wq_store::date::{now_seconds, timestamp};

use super::data::{day_of, trading_range};
use super::update::{failed, refused};
use crate::Context;
use crate::jobs::{Progress, alone};
use crate::lock::Lock;
use crate::models::{ErrorBody, Kept, Missing, MissingStock, SourceKind, SourceState, StoppedShort};
use crate::operations::Answer;
use crate::types::{Exit, Param};

/// The file beside the App's settings that counts what this computer sent BaoStock.
const LEDGER: &str = "baostock.json";
/// How many stocks an answer names.
const NAMED: usize = 50;
const DAY: i64 = 86_400;
/// Beijing's clock is ahead of UTC.
const BEIJING: i64 = 8 * 3_600;

/// Where BaoStock is asked, and the right to ask it, to keep until it was.
pub(super) fn source(context: &Context) -> Answer<(Config, Option<Lock>)> {
    let alone = alone(context)?;
    let config = match &context.baostock {
        None => Config {
            ledger: ledger(context),
            ..Config::default()
        },
        // a stand-in on this computer is not spared
        Some(server) => Config {
            server: Some(server.clone()),
            waits: vec![Duration::ZERO; Config::default().waits.len()],
            limits: Limits::none(),
            ..Config::default()
        },
    };
    Ok((config, alone))
}

fn ledger(context: &Context) -> Ledger {
    let settings = context.settings.as_ref().or(context.app_settings.as_ref());
    settings.map_or_else(Ledger::default, |settings| Ledger::at(settings.with_file_name(LEDGER)))
}

/// On how many days so many requests are sent, today the first one: some of today's were sent already.
pub(super) fn calendar_days(requests: i64, context: &Context) -> i64 {
    let sent = match context.baostock {
        None => ledger(context).today() as i64,
        Some(_) => 0,
    };
    days_after(sent, requests)
}

/// So many were sent today before.
fn days_after(sent: i64, requests: i64) -> i64 {
    let a_day = Limits::default().requests as i64;
    1 + days_of(requests - (a_day - sent).max(0))
}

/// On how many whole days so many requests are sent.
pub(super) fn days_of(requests: i64) -> i64 {
    let a_day = Limits::default().requests as i64;
    (requests.max(0) + a_day - 1) / a_day
}

/// The job an operation runs as that downloads into a data root.
pub(super) struct Job {
    progress: Progress,
    home: PathBuf,
    /// How many of the stocks it downloads are there, and how many there are to be.
    stocks: Mutex<Option<(usize, usize)>>,
    /// How often in a row what it asked of BaoStock failed.
    failures: AtomicU32,
}

impl Job {
    pub fn of(home: &Path, context: &Context) -> Arc<Job> {
        Arc::new(Job {
            progress: context.progress.clone(),
            home: home.into(),
            stocks: Mutex::default(),
            failures: AtomicU32::default(),
        })
    }

    /// The job an operation runs as that asks BaoStock at source; the log says so. asked is what the user wants, where
    /// that is not the whole data.
    pub fn asks(home: &Path, context: &Context, source: &Config, asked: Option<String>) -> Arc<Job> {
        context.progress.begins(home, &source.ledger, asked);
        Job::of(home, context)
    }

    /// The refusal of a job that ended without what it was to do; again is what the user does then. The job shows what
    /// is wrong with BaoStock, if that is why, and what is there for the next time.
    pub fn failed(&self, failure: Failure, again: &str) -> ErrorBody {
        let state = self.barred(&failure);
        let mut kept = self.kept();
        if let Failure::Missing { stocks, of } = &failure {
            (kept.stocks, kept.of) = (Some((of - stocks.len()) as i64), Some(*of as i64));
        }
        self.progress.ends(state, kept);
        failed(&self.home, failure, again)
    }

    /// What kept a job that did its main part from the rest, where that is BaoStock.
    pub fn stopped(&self, failure: Option<&Failure>) -> Option<StoppedShort> {
        let source = self.bars(failure?)?;
        Some(StoppedShort {
            source,
            kept: self.kept(),
        })
    }

    /// BaoStock kept a job from a part of what it was to do. What is wrong with it; None for a failure that is not of
    /// BaoStock.
    pub fn bars(&self, failure: &Failure) -> Option<SourceState> {
        self.progress.log(&format!("停下了：{}", trouble(failure)?.message));
        self.barred(failure)
    }

    /// The history that gave way to this job does not go on after it where BaoStock cannot be used: that would ask it
    /// once more. What is wrong with it; None for a failure that is not of BaoStock.
    fn barred(&self, failure: &Failure) -> Option<SourceState> {
        let (state, refusal) = (state_of(failure)?, trouble(failure)?);
        let state = SourceState {
            tries: self.failures.load(Ordering::Relaxed).into(),
            ..state
        };
        let answers_others = matches!(state.kind, SourceKind::TooManyMissing | SourceKind::BadRequest);
        if !answers_others {
            self.progress.bar(refusal, state.clone());
        }
        Some(state)
    }

    /// What the job shows while it waits so long after an error, and gives up after longest.
    fn waits(&self, error: (Trouble, Option<&str>), time: Duration, longest: Option<Duration>) -> SourceState {
        let after = |time: Duration| timestamp(now_seconds() + time.as_secs() as i64);
        SourceState {
            kind: kind_of(error.0),
            number: error.1.map(String::from),
            next_at: Some(after(time)),
            until: longest.map(after),
            tries: self.failures.load(Ordering::Relaxed).max(1).into(),
            missing: None,
        }
    }

    fn kept(&self) -> Kept {
        let stocks = *self.stocks.lock().unwrap_or_else(PoisonError::into_inner);
        let days = Store::open(&self.home).and_then(|store| trading_range(&store)).ok();
        Kept {
            stocks: stocks.map(|(done, _)| done as i64),
            of: stocks.map(|(_, of)| of as i64),
            first_day: days.map(|(first, _)| day_of(first)),
            last_day: days.map(|(_, last)| day_of(last)),
        }
    }
}

impl Watch for Job {
    fn report(&self, step: Step) {
        let params = step.params.into_iter().map(|(name, value)| (name, param(&value)));
        self.progress.report(step.stage, step.fraction, params.collect());
    }

    fn wait(&self, time: Duration) -> bool {
        self.progress.wait(time).is_ok()
    }

    /// Who asks without a job, at a command line, is told at once.
    fn is_patient(&self) -> bool {
        self.progress.is_job()
    }

    fn hold(&self, wait: &Wait) -> Option<Duration> {
        let source = self.waits((wait.trouble, wait.number.as_deref()), wait.time, Some(wait.longest));
        let ((_, why, _), time) = (said(source.kind), in_words(wait.time));
        self.progress.log(&format!("{why}，{time}后再试"));
        self.progress
            .hold(wait.time, (source, self.kept()), &[("why", why), ("wait", &time)])
    }

    fn failed(&self, error: &Error, again: Option<Duration>) {
        self.failures.fetch_add(1, Ordering::Relaxed);
        if let Some((trouble, time)) = error.trouble().zip(again) {
            self.progress
                .ails(Some(self.waits((trouble, error.code()), time, None)));
        }
    }

    fn answered(&self) {
        self.failures.store(0, Ordering::Relaxed);
        self.progress.ails(None);
    }

    fn downloaded(&self, done: usize, total: usize) {
        *self.stocks.lock().unwrap_or_else(PoisonError::into_inner) = Some((done, total));
    }

    fn note(&self, line: &str) {
        self.progress.log(line);
    }

    fn commit(&self) -> Option<Box<dyn Any>> {
        let committing = self.progress.commit().ok()?;
        Some(Box::new(committing))
    }
}

fn param(value: &serde_json::Value) -> Option<Param> {
    match value {
        serde_json::Value::String(text) => Some(text.as_str().into()),
        value => value.as_i64().map(Param::Int),
    }
}

/// A wait as the page and the log have it.
fn in_words(time: Duration) -> String {
    match time.as_secs() {
        seconds @ ..60 => format!("{} 秒", seconds.max(1)),
        seconds => format!("{} 分钟", seconds.div_ceil(60)),
    }
}

/// The stocks a version lacks days of, as an answer names them; None where it lacks none.
pub(super) fn missing(stocks: &[Lacking]) -> Option<Missing> {
    let named = |stock: &Lacking| MissingStock {
        code: stock.code.clone(),
        name: stock.name.clone(),
        first: day_of(stock.first),
        last: day_of(stock.last),
    };
    (!stocks.is_empty()).then(|| Missing {
        stocks: stocks.iter().take(NAMED).map(named).collect(),
        count: stocks.len() as i64,
    })
}

/// The stocks the data lacks days of; none where the files that say so do not read, which others tell of.
pub(super) fn missing_of(store: &Store) -> Option<Missing> {
    missing(&merge::lacking(store).unwrap_or_default())
}

/// Those of which BaoStock does not have the days either.
pub(super) fn absent_of(store: &Store) -> Option<Missing> {
    missing(&merge::absent(store).unwrap_or_default())
}

fn kind_of(trouble: Trouble) -> SourceKind {
    match trouble {
        Trouble::NoNetwork => SourceKind::NoNetwork,
        Trouble::NoConnection => SourceKind::NoConnection,
        Trouble::NoAnswer => SourceKind::NoAnswer,
        Trouble::Garbled => SourceKind::Garbled,
        Trouble::ServerError => SourceKind::ServerError,
        Trouble::Blocked => SourceKind::Blocked,
        Trouble::LoginFull => SourceKind::LoginFull,
        Trouble::LoginRefused => SourceKind::LoginRefused,
        Trouble::Outdated => SourceKind::Outdated,
        Trouble::TakenOver => SourceKind::TakenOver,
        Trouble::ManyLogins => SourceKind::ManyLogins,
        Trouble::DayLimit => SourceKind::DayLimit,
        Trouble::BadRequest => SourceKind::BadRequest,
    }
}

/// What is wrong with BaoStock once a job ended for it; None for one that did not.
fn state_of(failure: &Failure) -> Option<SourceState> {
    let (kind, number, stocks) = match failure {
        Failure::Source(error) => (kind_of(error.trouble()?), error.code(), None),
        Failure::Missing { stocks, .. } => (SourceKind::TooManyMissing, None, missing(stocks)),
        _ => return None,
    };
    let tomorrow = || timestamp(((now_seconds() + BEIJING) / DAY + 1) * DAY - BEIJING);
    Some(SourceState {
        kind,
        number: number.map(String::from),
        next_at: (kind == SourceKind::DayLimit).then(tomorrow),
        until: None,
        tries: 0,
        missing: stocks,
    })
}

/// Whether another request would fail as well, so that no job is to send one. A login that was taken was waited for.
pub(super) fn is_final(failure: &Failure) -> bool {
    let Failure::Source(error) = failure else { return false };
    match error.trouble() {
        None | Some(Trouble::BadRequest) => false,
        Some(Trouble::TakenOver) => true,
        Some(_) => error.again() == Again::Never,
    }
}

/// The code of a kind of trouble, what is wrong and what the user does about it.
fn said(kind: SourceKind) -> (&'static str, &'static str, &'static str) {
    match kind {
        SourceKind::NoNetwork => (
            "source_no_network",
            "查不到 BaoStock 的地址，多半是这台电脑没有联网",
            "请连上网，再试一次",
        ),
        SourceKind::NoConnection => (
            "source_no_connection",
            "连不上 BaoStock 的服务器",
            "VPN、公司网络或防火墙可能挡住了它，请关掉 VPN，或者换成手机热点再试；它也可能在维护，过一会儿就好",
        ),
        SourceKind::NoAnswer => (
            "source_no_answer",
            "BaoStock 连上了却没有回答",
            "它可能正忙，请过一会儿再试一次",
        ),
        SourceKind::Garbled => (
            "source_garbled",
            "BaoStock 传来的内容读不出来",
            "请过一会儿再试一次，总是这样的话，请看看 WeQuant 有没有新版本",
        ),
        SourceKind::ServerError => (
            "source_server_error",
            "BaoStock 的服务器自己出错了",
            "它可能在维护，只能等它恢复，请过一会儿再试一次",
        ),
        SourceKind::Blocked => (
            "source_blocked",
            "BaoStock 把你的网络地址放进了黑名单",
            "WeQuant 已经停下，不再发请求，请等它自动解封，或者到 BaoStock 官网的 QQ 群找管理员",
        ),
        SourceKind::LoginFull => ("source_login_full", "BaoStock 现在登录的人太多", "请过十几分钟再试一次"),
        SourceKind::LoginRefused => (
            "source_login_refused",
            "BaoStock 拒绝了登录",
            "再试也没有用，请看看 WeQuant 有没有新版本",
        ),
        SourceKind::Outdated => ("source_outdated", "BaoStock 要求新版本", "请更新 WeQuant"),
        SourceKind::TakenOver => ("source_taken_over", "别的程序也在用 BaoStock", "请先停掉它，再试一次"),
        SourceKind::ManyLogins => (
            "source_many_logins",
            "十分钟里登录 BaoStock 的次数太多",
            "请歇十分钟再试一次",
        ),
        SourceKind::DayLimit => (
            "source_day_limit",
            "今天发给 BaoStock 的请求快到它的上限了",
            "请明天再试一次，会从停下的地方接着",
        ),
        SourceKind::TooManyMissing => (
            "source_too_many_missing",
            "没有取到的股票太多，这样的数据回测会不准",
            "请过一会儿再试一次，只会取还缺的",
        ),
        SourceKind::BadRequest => (
            "source_bad_request",
            "BaoStock 不接受这个请求，它的接口可能变了",
            "请看看 WeQuant 有没有新版本",
        ),
    }
}

/// The refusal for what is wrong with BaoStock; None for another failure.
pub(super) fn trouble(failure: &Failure) -> Option<ErrorBody> {
    let (code, what, remedy) = said(state_of(failure)?.kind);
    let (message, own) = match failure {
        Failure::Source(error) => (format!("BaoStock cannot be used: {error}"), own_words(error)),
        Failure::Missing { stocks, of } => {
            let message = format!("{} of {of} stocks are missing", stocks.len());
            (message, format!("（{of} 只里少了 {} 只）", stocks.len()))
        }
        _ => return None,
    };
    let hint = format!("{what}{own}：{remedy}；已经下载的不会丢");
    Some(refused(Exit::Unreachable, code, message, hint))
}

/// The refusal of a user's list, which BaoStock was asked about once.
pub(super) fn unlisted(error: &Error) -> Option<ErrorBody> {
    let (code, what, remedy) = said(kind_of(error.trouble()?));
    let message = format!("BaoStock gave no list of stocks: {error}");
    let hint = format!("{what}{}，没有取到股票名单：{remedy}", own_words(error));
    Some(refused(Exit::Unreachable, code, message, hint))
}

/// What kind of trouble an error is, with what the user does about it; None for one that is not of BaoStock.
pub(super) fn wrong(error: &Error) -> Option<(SourceKind, String)> {
    let kind = kind_of(error.trouble()?);
    let (_, what, remedy) = said(kind);
    Some((kind, format!("{what}{}：{remedy}", own_words(error))))
}

/// What BaoStock itself says is wrong.
fn own_words(error: &Error) -> String {
    match error {
        Error::Server { code, message, .. } if message.is_empty() => format!("（{code}）"),
        Error::Server { code, message, .. } => format!("（{message}，{code}）"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 45,000 a day, less what today had before.
    #[test]
    fn more_requests_than_a_day_takes_are_sent_on_several() {
        let days = [(0, 45_000), (0, 45_001), (40_000, 5_000), (40_000, 95_001), (46_000, 1)];
        assert_eq!(days.map(|(sent, requests)| days_after(sent, requests)), [1, 2, 1, 4, 2]);
    }
}
