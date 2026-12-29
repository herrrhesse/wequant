//! data_rebuild_manifest, an operation only the App has: manifest.json from the version files (wq_store::rebuild), and
//! what the user should know before agreeing to it.

use std::path::Path;

use wq_data::backfill::ahead;
use wq_data::build::history_seconds;
use wq_store::date::{iso, parse_iso};
use wq_store::scope::{Scope, held};
use wq_store::version::VersionDoc;
use wq_store::{Found, Problem, Rebuilt, rebuild_manifest};

use super::build::listed_by;
use super::data::incomplete;
use super::homes::{home, refusal};
use super::scopes::scope_label;
use super::status::day;
use super::update::{failed, now, refused};
use super::versions::{busy, roles, way_out, wrong};
use crate::folders::{self, Holds, Incomplete};
use crate::models::{ErrorBody, FoundVersion, PassedOver, Rebuild, RebuildRequest};
use crate::operations::Answer;
use crate::types::Date;
use crate::{Context, Exit};

const YEAR: f64 = 365.25;

/// What the data would be by the version files, and with the version the user saw it say, make it so. Refused while a
/// job of the folder's data is not finished, and wherever manifest.json is not what is wrong.
pub fn data_rebuild_manifest(request: RebuildRequest, context: &Context) -> Answer<Rebuild> {
    let (home, _) = home(context)?;
    let jobs = context.jobs.as_ref();
    let _between = jobs
        .map(|queue| queue.without_jobs_in(&super::folder_check::shown(&home), busy))
        .transpose()?;
    needed(&home)?;
    let agreed = |found: &Rebuilt| match (request.version, &found.manifest) {
        (Some(seen), Some(manifest)) => manifest.current == seen.unsigned_abs(),
        _ => false,
    };
    let found = rebuild_manifest(&home, now(context), agreed).map_err(|error| unreadable(&home, error))?;
    let Some(manifest) = &found.manifest else {
        return Err(none_whole(&home, &found.found));
    };
    if request.version.is_some() && !agreed(&found) {
        let message = format!("version {} would be in use, not the one asked for", manifest.current);
        let hint = "文件刚刚变了，现在会用的不是你看到的那一版。请重新看一遍再决定";
        return Err(refused(Exit::Usage, "versions_changed", message, hint.into()));
    }
    Ok(Rebuild {
        done: agreed(&found),
        version: manifest.current as i64,
        passed_over: passed_over(&home, &found.found, manifest.current),
        versions: found
            .found
            .iter()
            .map(|version| described(&home, version, roles(manifest, version.id)))
            .collect(),
        copy: found.copy,
    })
}

/// An error unless manifest.json, and only it, is gone or damaged.
fn needed(home: &Path) -> Answer<()> {
    let holds = folders::holds(home).map_err(|why| super::folder_check::unreadable(home, why))?;
    match holds {
        Holds::Incomplete(Incomplete::NoManifest | Incomplete::DamagedManifest) => Ok(()),
        Holds::AppData | Holds::Incomplete(Incomplete::Missing { .. } | Incomplete::Unreadable) => {
            let hint = way_out(home).unwrap_or_else(|| "manifest.json 没有坏，不用重建".into());
            let message = "manifest.json is there and reads".into();
            Err(refused(Exit::Usage, "change_not_possible", message, hint))
        }
        holds => {
            let mut refusal = refusal(home, &holds, false);
            refusal.detail[0].loc.clear();
            Err(refusal)
        }
    }
}

/// The refusal of files that may be whole, of a newer WeQuant's or not to be read now.
fn unreadable(home: &Path, error: wq_store::Error) -> ErrorBody {
    match &error {
        wq_store::Error::OtherFormat { .. } => {
            incomplete(error.to_string(), Holds::Incomplete(Incomplete::Newer).why(), vec![])
        }
        _ => failed(home, error.into(), "重建一次"),
    }
}

fn none_whole(home: &Path, found: &[Found]) -> ErrorBody {
    let problems: Vec<String> = found.iter().filter_map(|version| said(home, version)).collect();
    let hint = format!(
        "留着的数据版本都不完整，不能根据它们重建 manifest.json：{}。请先从备份恢复这些文件；确定不要这些数据，就选一个空文件夹重新建库",
        problems.join("；")
    );
    incomplete("no version is whole".into(), Some(hint), vec![])
}

/// What is wrong with a version, with its name.
fn said(home: &Path, version: &Found) -> Option<String> {
    let problem = version.problem.as_ref()?;
    Some(format!("{}：{}", name(version), wrong(home, version.id, problem)))
}

/// 版本 20261211.1, by its number where its record does not read.
fn name(version: &Found) -> String {
    let name = version.doc.as_ref().map(|doc| doc.name.clone());
    format!("版本 {}", name.unwrap_or_else(|| format!("#{}", version.id)))
}

fn described(home: &Path, version: &Found, roles: Vec<crate::models::VersionRole>) -> FoundVersion {
    let doc = version.doc.as_ref();
    let problem = version.problem.as_ref();
    FoundVersion {
        id: version.id as i64,
        name: doc.map(|doc| doc.name.clone()),
        roles,
        first_date: doc.and_then(|doc| day(doc.calendar.first.as_deref())),
        last_trade_date: doc.and_then(|doc| day(doc.calendar.last.as_deref())),
        scope_label: doc.and_then(|doc| Some(scope_label(&scope(doc)?))),
        stock_count: doc.map(|doc| doc.codes as i64),
        problem: problem.map(|problem| wrong(home, version.id, problem)),
        file: problem.map(|problem| problem.path.clone()),
    }
}

/// The widest layer of a version's stocks.
fn scope(doc: &VersionDoc) -> Option<Scope> {
    Some(held(doc).ok()?.first()?.scope.clone())
}

/// Of the damaged versions newer than the one in use, the one that costs the most: one that has more history or stocks,
/// else one that does not say what it has, else the newest.
fn passed_over(home: &Path, found: &[Found], used: u64) -> Option<PassedOver> {
    let used = found.iter().find(|version| version.id == used)?;
    let newer = found.iter().take_while(|version| version.id > used.id);
    let costs = newer.filter_map(|version| {
        let problem = version.problem.as_ref()?;
        Some(cost(home, version, problem, used.doc.as_ref()?))
    });
    costs.min_by_key(|cost| (cost.update_restores, cost.seconds.is_none()))
}

fn cost(home: &Path, version: &Found, problem: &Problem, used: &VersionDoc) -> PassedOver {
    let what = format!("{}：{}。", name(version), wrong(home, version.id, problem));
    let restore = format!("请先看看备份里有没有 {}：有就放回原处，再重新看一遍", problem.path);
    let instead = format!("改用版本 {}", used.name);
    let known = PassedOver {
        id: version.id as i64,
        lost_from: None,
        lost_to: None,
        lost_stocks: 0,
        seconds: None,
        update_restores: false,
        hint: format!("{what}不知道它有哪些日子和股票，{instead} 可能会少一段历史。{restore}"),
    };
    let Some(lost) = version.doc.as_ref().and_then(|doc| Lost::of(doc, used)) else {
        return known;
    };
    let mut missing = Vec::new();
    if let Some((from, to)) = lost.days {
        missing.push(format!("{} 到 {} 的历史", iso(from), iso(to)));
    }
    if lost.stocks > 0 {
        missing.push(format!("{} 只股票", lost.stocks));
    }
    let hint = match (missing.is_empty(), lost.later) {
        (false, _) => format!(
            "{what}{instead} 会少掉 {}，更新补不回来，要重新下载，最多大约{}。{restore}",
            missing.join("，还有 "),
            about(lost.seconds)
        ),
        (true, true) => format!("{what}{instead}，后面几天的数据更新一次就能补上"),
        (true, false) => format!("{what}{instead}，日期和股票一样多"),
    };
    PassedOver {
        lost_from: lost.days.map(|(from, _)| date(from)),
        lost_to: lost.days.map(|(_, to)| date(to)),
        lost_stocks: lost.stocks,
        seconds: (!missing.is_empty()).then_some(lost.seconds as i64),
        update_restores: missing.is_empty(),
        hint,
        ..known
    }
}

/// What a version has that the one used in its place has not.
struct Lost {
    /// The first and the last day of its earlier history.
    days: Option<(i32, i32)>,
    /// How many stocks its wider scope brought.
    stocks: i64,
    /// It has later days, which an update brings.
    later: bool,
    /// Downloading the days and the stocks again.
    seconds: f64,
}

impl Lost {
    /// None where a record lacks what tells.
    fn of(doc: &VersionDoc, used: &VersionDoc) -> Option<Lost> {
        let days = |doc: &VersionDoc| {
            let [first, last] = [&doc.calendar.first, &doc.calendar.last].map(|day| parse_iso(day.as_deref()?));
            Some((first?, last?))
        };
        let ((first, last), (used_first, used_last)) = (days(doc)?, days(used)?);
        let (wide, narrow) = (scope(doc)?, scope(used)?);
        let more = (doc.codes as i64 - used.codes as i64).max(0);
        // listed since, or from an index's later lists: an update adds them; those delisted before come with the days
        let stocks = if wide.within(&narrow) { 0 } else { more };
        let earlier = (first < used_first).then_some((first, used_first - 1));
        let years = |from: i32, to: i32| f64::from(to - from + 1) / YEAR;
        let of_stocks = stocks as f64 * history_seconds(years(used_first, last));
        let of_days = earlier.map_or(0.0, |(from, to)| {
            let share = |from: i32, to: i32| years(from, to) / years(first, used_first - 1);
            let asks = |from: i32, to: i32| {
                let listed = match wide.all {
                    true => listed_by(from.midpoint(to)).min(doc.codes as f64),
                    false => doc.codes as f64,
                };
                (listed as usize, (more as f64 * share(from, to)) as usize)
            };
            let pieces = ahead(from, to, used.calendar.days as usize, asks);
            pieces.iter().map(wq_data::backfill::Size::seconds).sum()
        });
        Some(Lost {
            days: earlier,
            stocks,
            later: last > used_last,
            seconds: of_stocks + of_days,
        })
    }
}

fn date(day: i32) -> Date {
    Date::parse(&iso(day)).expect("a date")
}

/// A length of time in Chinese: 12 小时, 5 分钟.
fn about(seconds: f64) -> String {
    let minutes = (seconds / 60.0).ceil() as i64;
    match minutes {
        ..90 => format!(" {} 分钟", minutes.max(1)),
        _ => format!(" {} 小时", (seconds / 3600.0).round() as i64),
    }
}
