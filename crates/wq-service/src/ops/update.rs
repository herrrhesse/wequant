//! data update (wequant/service/update.py): the trading days closed since the data's last one, fetched from BaoStock
//! and merged (wq_data::update), as one background job.
//!
//! Once the days are a version, nothing that comes after fails the update: its text says what is still to do, and the
//! next update does it.

use std::any::Any;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use wq_data::merge::{MergeError, Stop};
use wq_data::update::{Failure, Outcome, Step, Watch, update};
use wq_store::date::parse_timestamp;
use wq_store::delistings::{OVERRIDES, overrides_bytes};

use super::data::{damaged, day_of, open};
use super::homes::home;
use super::labels::{SCOPES, update_text};
use super::own::OWN_DATA;
use crate::Context;
use crate::error::{Closed, closed, usage};
use crate::files::{Why, failure};
use crate::jobs::{Progress, alone, interrupted};
use crate::lock::Lock;
use crate::models::{ErrorBody, ErrorDetail, FilledDay, UpdateRequest, UpdateResult, UpdateStatus};
use crate::operations::Answer;
use crate::types::{Exit, Param};

pub(super) const DEVELOPMENT: &str = "这个试用版不连接 BaoStock，没法下载数据；数据库没有改动";
const TAKEN_OVER: &str = "有别的程序在用 BaoStock，请先停掉它再继续；已下载的保留";
const OUTDATED: &str = "BaoStock 要求新版本，请更新 WeQuant；已下载的保留";
const UNREACHABLE: &str = "连不上 BaoStock，已经下载的不会丢，请检查网络后再试一次";
const DISK_FULL: &str = "磁盘满了，已下载的保留，腾出空间后继续";
/// The stocks a day's sentence names, where more of its rows came late.
const NAMED: usize = 5;

/// Fetch and merge the closed trading days after the data's last one; a second run the same day changes nothing.
pub fn data_update(_: UpdateRequest, context: &Context) -> Answer<UpdateResult> {
    let (home, _) = home(context)?;
    open(&home, None)?;
    let (source, _alone) = source(context)?;
    let outcome = update(&home, source, now(context), Job::of(context));
    let failure = outcome.as_ref().map_or_else(Some, |outcome| {
        outcome.unfinished.as_ref().or(outcome.unfilled.as_ref())
    });
    if let Some(Failure::Source(wq_source::Error::TakenOver)) = failure {
        // history that went on now would only take the login back
        context.progress.bar(source_failed(wq_source::Error::TakenOver));
    }
    result(&home, outcome.map_err(|failure| failed(&home, failure, "更新一次"))?)
}

/// Where BaoStock is asked, and the right to ask it, to keep until it was.
pub(super) fn source(context: &Context) -> Answer<(wq_source::Config, Option<Lock>)> {
    let alone = alone(context)?;
    let config = wq_source::Config {
        server: context.baostock.clone(),
        ..wq_source::Config::default()
    };
    Ok((config, alone))
}

/// In seconds since 1970.
pub(super) fn now(context: &Context) -> i64 {
    parse_timestamp(&(context.fresh.now)()).expect("now is a time")
}

/// The job an update or a build runs as.
pub(super) struct Job(Progress);

impl Job {
    pub fn of(context: &Context) -> Arc<Job> {
        Arc::new(Job(context.progress.clone()))
    }
}

impl Watch for Job {
    fn report(&self, step: Step) {
        let params = step.params.into_iter().map(|(name, value)| (name, param(&value)));
        self.0.report(step.stage, step.fraction, params.collect());
    }

    fn wait(&self, time: Duration) -> bool {
        self.0.wait(time).is_ok()
    }

    fn commit(&self) -> Option<Box<dyn Any>> {
        let committing = self.0.commit().ok()?;
        Some(Box::new(committing))
    }
}

fn param(value: &serde_json::Value) -> Option<Param> {
    match value {
        serde_json::Value::String(text) => Some(text.as_str().into()),
        value => value.as_i64().map(Param::Int),
    }
}

fn result(home: &Path, outcome: Outcome) -> Answer<UpdateResult> {
    let current = open(home, None)?;
    let status = match &outcome {
        Outcome { rejected: Some(_), .. } => UpdateStatus::Rejected,
        Outcome { days, .. } if !days.is_empty() => UpdateStatus::Updated,
        Outcome { waiting: Some(_), .. } => UpdateStatus::NotPublished,
        _ => UpdateStatus::UpToDate,
    };
    let counts = |rows: &std::collections::BTreeMap<String, usize>| {
        rows.iter().map(|(name, count)| (name.clone(), *count as i64)).collect()
    };
    let mut result = UpdateResult {
        ok: outcome.rejected.is_none(),
        status,
        text: String::new(),
        data_version: current.id() as i64,
        data_version_name: current.doc().name.clone(),
        previous_version: outcome.base as i64,
        days: outcome.days.iter().copied().map(day_of).collect(),
        waiting: outcome.waiting.map(day_of),
        proposed: 0,
        unresolved: 0,
        issues: counts(&outcome.issues),
        indexes: counts(&outcome.indexes),
        problems: outcome.rejected.iter().cloned().collect(),
        requests: outcome.requests as i64,
        joined: outcome.joined as i64,
        filled: filled(&outcome),
        missing: None,
        stopped: None,
    };
    let whole = (outcome.left == 0).then(|| update_text(&result));
    let sentences: Vec<String> = whole.into_iter().chain(more(home, outcome)).collect();
    result.text = sentences.join("。");
    Ok(result)
}

/// The rows that came late, by day.
fn filled(outcome: &Outcome) -> Vec<FilledDay> {
    let of_day = |(&day, codes): (&i32, &Vec<String>)| FilledDay {
        date: day_of(day),
        codes: codes.clone(),
    };
    outcome.filled.iter().map(of_day).collect()
}

/// A day and the first stocks of it, with how many there are where that is not all.
fn of_day(FilledDay { date, codes }: &FilledDay) -> String {
    let named = codes[..codes.len().min(NAMED)].join("、");
    match codes.len() {
        ..=NAMED => format!("{date} 的 {named}"),
        all => format!("{date} 的 {named} 等 {all} 只"),
    }
}

/// What the App did or left beside the days, a sentence each.
pub(super) fn more(home: &Path, outcome: Outcome) -> Vec<String> {
    let mut more = Vec::new();
    if outcome.recomputed {
        more.push("涨跌停规则或退市类型的覆盖文件改过，已经按新的重新计算，存成了新版本".to_string());
    }
    if let Some(stocks) = outcome.issues.get("own_not_joined") {
        more.push(format!(
            "你导入的股票里有 {stocks} 只没有接上 BaoStock 的新数据，停在导入的最后一天：每只的原因记在数据页的“导入时的改动”里"
        ));
    }
    if outcome.joined > 0 {
        more.push(format!("另外补上了 {} 只新调入成分股的历史", outcome.joined));
    }
    let days: Vec<String> = filled(&outcome).iter().map(of_day).collect();
    if !days.is_empty() {
        more.push(format!("之前没有取到的行情已经补上：{}", days.join("；")));
    }
    if let Some(failure) = outcome.unfilled {
        more.push(format!(
            "前几天有几只股票的行情还缺着，这次没有补上（{}），下次更新再试",
            why(home, failure)
        ));
    }
    for index in &outcome.indexes_behind {
        let name = SCOPES
            .iter()
            .find(|(code, ..)| code == index)
            .map_or(index.as_str(), |scope| scope.1);
        more.push(format!(
            "{name}最后一天的日线 BaoStock 还没有给，更新下一个交易日时会再取"
        ));
    }
    let Some(failure) = outcome.unfinished else {
        return more;
    };
    let why = why(home, failure);
    match (outcome.days.last(), outcome.left) {
        (Some(&last), left @ 1..) => more.push(format!(
            "已经更新到 {}，后面还有 {left} 个交易日没有更新（{why}），再更新一次会从那里接着",
            day_of(last)
        )),
        _ => {
            more.push(format!("新的交易日已经存好，但新调入成分股的历史还没有补完：{why}"));
            more.push("下次更新会接着补".to_string());
        }
    }
    more
}

/// What stopped the job, in words for the user.
pub(super) fn why(home: &Path, failure: Failure) -> String {
    if matches!(failure, Failure::Stopped) {
        return "任务中途停下了".to_string();
    }
    let refusal = failed(home, failure, "更新一次");
    let hint = refusal.detail.into_iter().next().and_then(|detail| detail.hint);
    match refusal.exit {
        Exit::Internal => format!("程序出错了（{}）", refusal.message),
        _ => hint.unwrap_or(refusal.message),
    }
}

/// Why nothing was updated or built; again is what the user does once a mistake is put right.
pub(super) fn failed(home: &Path, failure: Failure, again: &str) -> ErrorBody {
    match failure {
        Failure::Stopped => interrupted(),
        Failure::Rejected(problem) => ErrorBody::new(Exit::Problems, problem, vec![], true),
        Failure::Source(error) => source_failed(error),
        Failure::Merge(MergeError::Stop(stop)) => match stop {
            Stop::Overrides { problem } => overrides_refused(home, problem, again),
            Stop::Linked { .. } => refused(Exit::Usage, "outside_data_root", stop.to_string(), stop.to_string()),
            Stop::StalePlan { .. } => busy(stop.to_string()),
            Stop::OtherFormat { .. } | Stop::NoManifest { .. } => {
                damaged(home, &wq_store::Error::Invalid(stop.to_string()))
            }
            Stop::NoFactors | Stop::NotJoined { .. } => {
                refused(Exit::Usage, OWN_DATA, stop.to_string(), stop.to_string())
            }
            stop => ErrorBody::new(Exit::Internal, stop.to_string(), vec![], true),
        },
        Failure::Merge(MergeError::Store(error)) => match error {
            wq_store::Error::Locked { .. } => busy(error.to_string()),
            wq_store::Error::Io { path, source } => disk_failed(&path, source),
            error => damaged(home, &error),
        },
    }
}

/// A session that failed; what it brought before stays in the raw files.
fn source_failed(error: wq_source::Error) -> ErrorBody {
    use wq_source::Error;
    let message = format!("BaoStock cannot be reached: {error}");
    let unreachable = |hint: String| refused(Exit::Unreachable, "source_unreachable", message.clone(), hint);
    match error {
        Error::Refused { .. } => refused(Exit::Unreachable, "source_missing", message, DEVELOPMENT.into()),
        Error::TakenOver => unreachable(TAKEN_OVER.into()),
        error if error.is_version_expired() => unreachable(OUTDATED.into()),
        Error::Server { code, message, .. } => unreachable(format!(
            "BaoStock 没有给出数据，它说：{message}（{code}）；已下载的保留，请过一会儿再继续"
        )),
        Error::Network { .. } | Error::Protocol(_) | Error::NotLoggedIn { .. } => unreachable(UNREACHABLE.into()),
        Error::Stopped => interrupted(),
        Error::Busy => busy(message),
        Error::Cache { path, detail, kind } => disk_failed(
            &path,
            io::Error::new(kind.unwrap_or(io::ErrorKind::InvalidData), detail),
        ),
        Error::InvalidRequest(_) | Error::InvalidApiKey(_) => ErrorBody::new(Exit::Internal, message, vec![], true),
    }
}

/// The system did not read or write a file.
pub(super) fn disk_failed(path: &Path, error: io::Error) -> ErrorBody {
    let message = format!("{}: {error}", path.display());
    let what = if path.is_dir() { Closed::folder } else { Closed::file };
    match failure(io::Error::new(error.kind(), error.to_string())) {
        Why::NoSpace => refused(Exit::Usage, "no_space", message, DISK_FULL.into()),
        _ => closed(what(path, error), vec![]),
    }
}

/// The overrides file: one the system does not let be read as every such file, one with a mistake as data delistings
/// has it (overrides_pending).
fn overrides_refused(home: &Path, problem: String, again: &str) -> ErrorBody {
    if let Err(wq_store::Error::Io { path, source }) = overrides_bytes(home) {
        return closed(Closed::file(&path, source), vec![]);
    }
    let message = format!("{}: {problem}", home.join(OVERRIDES).display());
    refused(Exit::Usage, "bad_file", message, format!("{problem}。改好后再{again}"))
}

/// store_busy: another writer has the data, or a BaoStock session is open.
fn busy(message: String) -> ErrorBody {
    ErrorBody::one(Exit::Locked, "store_busy", message)
}

pub(super) fn refused(exit: Exit, code: &str, message: String, hint: String) -> ErrorBody {
    let detail = ErrorDetail {
        hint: Some(hint),
        ..ErrorDetail::new(code, message.clone(), vec![])
    };
    match exit {
        Exit::Usage => usage(vec![detail], true),
        exit => ErrorBody::new(exit, message, vec![detail], true),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use wq_source::{Error, NetworkKind};

    use super::*;

    fn network() -> Error {
        Error::Network {
            kind: NetworkKind::Connect,
            detail: "refused".into(),
        }
    }

    fn server(code: &str) -> Error {
        Error::Server {
            method: "login".into(),
            code: code.into(),
            message: "服务器忙".into(),
        }
    }

    fn cache(kind: io::ErrorKind) -> Error {
        Error::Cache {
            path: "/data/raw/baostock/a.raw".into(),
            detail: "failed".into(),
            kind: Some(kind),
        }
    }

    /// Each with words for the user that no other cause has.
    #[test]
    fn a_session_that_fails_says_why() {
        let failures = [
            (network(), Exit::Unreachable, "source_unreachable"),
            (server("10002007"), Exit::Unreachable, "source_unreachable"),
            (
                server(wq_source::error::VERSION_EXPIRED),
                Exit::Unreachable,
                "source_unreachable",
            ),
            (Error::TakenOver, Exit::Unreachable, "source_unreachable"),
            (
                Error::Refused { address: "x:1".into() },
                Exit::Unreachable,
                "source_missing",
            ),
            (cache(io::ErrorKind::StorageFull), Exit::Usage, "no_space"),
            (cache(io::ErrorKind::PermissionDenied), Exit::Usage, "no_access"),
        ];
        let hints = failures.map(|(error, exit, code)| {
            let refusal = failed(Path::new("/data"), error.into(), "");
            assert_eq!(
                (refusal.exit, refusal.detail[0].code.as_str()),
                (exit, code),
                "{refusal:?}"
            );
            refusal.detail[0].hint.clone().unwrap()
        });
        assert_eq!(BTreeSet::from(hints).len(), 7);
    }

    #[test]
    fn a_job_that_was_stopped_is_interrupted_and_another_writer_makes_the_store_busy() {
        let failed = |failure| failed(Path::new("/data"), failure, "");
        assert_eq!(failed(Error::Stopped.into()).exit, Exit::Interrupted);
        for store in [
            Failure::from(wq_store::Error::Locked {
                path: "/data/.lock".into(),
            }),
            Failure::Merge(Stop::StalePlan { planned: 1, current: 2 }.into()),
        ] {
            let refusal = failed(store);
            assert_eq!(
                (refusal.exit, refusal.detail[0].code.as_str()),
                (Exit::Locked, "store_busy")
            );
        }
    }

    /// The days are there, so the update has succeeded; the same causes as above, a fault of the program's too.
    #[test]
    fn what_kept_the_update_from_the_new_members_history_is_told_in_its_text() {
        let home = Path::new("/data");
        let failures = [
            Failure::Stopped,
            network().into(),
            Error::TakenOver.into(),
            Failure::Rejected("BaoStock 给错了日子".into()),
            Error::InvalidRequest("no such code".into()).into(),
        ];
        let causes = failures.map(|failure| why(home, failure));
        assert!(causes.iter().all(|cause| !cause.is_empty()), "{causes:?}");
        assert!(causes[4].contains("no such code"), "{causes:?}");
        let told = more(
            home,
            Outcome {
                joined: 7,
                indexes_behind: vec!["000905.SH".into()],
                unfinished: Some(Failure::Stopped),
                ..Outcome::default()
            },
        );
        assert!(told[0].contains('7') && told[1].contains("中证500"), "{told:?}");
        assert!(told[2].contains(&causes[0]), "{told:?}");
        let unfilled = Outcome {
            unfilled: Some(Failure::Stopped),
            ..Outcome::default()
        };
        let told = more(home, unfilled);
        assert!(told.len() == 1 && told[0].contains(&causes[0]), "{told:?}");
        assert_eq!(BTreeSet::from(causes).len(), 5);
        assert!(more(home, Outcome::default()).is_empty());
    }

    #[test]
    fn an_update_that_ended_among_its_days_names_the_last_one_and_how_many_are_left() {
        for left in [1, 2] {
            let ended = Outcome {
                days: vec![20_000],
                left,
                unfinished: Some(Failure::Stopped),
                ..Outcome::default()
            };
            let told = more(Path::new("/data"), ended).concat();
            assert!(
                told.contains("2024-10-04") && told.contains(&format!(" {left} ")),
                "{told}"
            );
        }
    }
}
