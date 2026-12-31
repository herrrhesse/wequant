//! data build-estimate | build (wequant/service/build.py): what a first build of a scope takes in time and on the disk,
//! before anything is downloaded, and the build itself (wq_data::build), as one background job.
//!
//! Once the first version is there, nothing that comes after fails the build: its text says what is still to do.

use std::path::Path;
use std::time::{Duration, Instant};

use wq_data::backfill::{Size, ahead};
use wq_data::build::{Asked, Before, FACTOR_SECONDS, INDEX_SECONDS, Outcome, Restarted};
use wq_data::build::{build, history_seconds, left, without_data};
use wq_data::update::Failure;
use wq_store::date::parse_iso;
use wq_store::fields::FIELDS;
use wq_store::scope::Scope;

use super::data::{day_of, open, reading, trading_range};
use super::folder_check::{target, unreadable};
use super::homes::{home, refusal};
use super::pools;
use super::scopes::{Data, SHOWN_MISSING, latest_floor, member_floors, scope_label};
use super::source::{Job, calendar_days, days_of, missing_of, source};
use super::update::{self, more, why};
use crate::folders::{self, Holds};
use crate::models::{
    BuildEstimate, BuildEstimateRequest, BuildRequest, BuildResult, BuildStatus, DataScope, ErrorBody, ErrorDetail,
    Years,
};
use crate::operations::Answer;
use crate::{Context, Exit};

/// A year's trading days, for an estimate before the calendar is known.
const TRADING_DAYS: i64 = 243;
/// What the pool of a scope's stocks is called unless the request says.
const POOL_NAME: &str = "首次建库名单";
/// What a user whose list has only stocks of the Beijing exchange is told.
const NO_DATA: &str = "名单里都是北京的股票，BaoStock 没有它们的数据，建不了库：请加上沪深的股票，或者选一个指数";

/// SH/SZ stocks listed in the last 1, 3 and 5 years (stock_basic, 2026-11-14), and ever since 2000.
const ALL_STOCKS: [i64; 4] = [5_250, 5_330, 5_418, 5_566];
/// Those listed by the end of 2000, 2005 and so on, but for the ones delisted before 2000.
const LISTED: [i64; 6] = [1_061, 1_393, 2_110, 2_897, 4_266, 5_498];
/// Stocks that were members at some time in the last 1, 3 and 5 years, and since the first list (monthly lists,
/// 2026-11-14): of CSI 300, of CSI 500, of either.
const CSI300_STOCKS: [i64; 4] = [331, 380, 440, 931];
const CSI500_STOCKS: [i64; 4] = [603, 776, 933, 1_805];
const BOTH_STOCKS: [i64; 4] = [892, 1_042, 1_176, 2_018];
/// Of the members since some day, so many were not listed yet for each year ago: 6 % three years ago, 36 % 18.
const UNLISTED_A_YEAR: f64 = 0.02;

/// The first day a backfill reaches back to, without an index whose member lists start later.
const OLDEST: &str = "2000-01-01";
/// A stock's day as BaoStock sends it, compressed: 36 bytes measured (2026-12-11).
pub(super) const BYTES_PER_REPLY_ROW: i64 = 40;
/// A stock's factor history and the unfilled ends of its two files.
pub(super) const BYTES_PER_STOCK: i64 = 8_192;
/// What does not grow with the stocks: lists of stocks and members, the indexes' bars, the version's own tables.
const BYTES_FIXED: i64 = 20_000_000;

/// How long a first build of a scope takes and how much of the disk, without what one cut short in the same folder left
/// that this one uses again; sends no request.
pub fn data_build_estimate(request: BuildEstimateRequest, context: &Context) -> Answer<BuildEstimate> {
    let BuildEstimateRequest {
        years,
        scope,
        home: folder,
    } = request;
    let (picked, now) = (scope_of(&scope), (context.fresh.now)());
    let asked = Asked {
        years: years.count() as u32,
        scope: picked.clone(),
        pool_name: None,
    };
    let folder = match folder.filter(|path| !path.is_empty()) {
        Some(path) => target(&path, context, "path"),
        None => home(context).map(|(home, _)| home),
    };
    let found = folder
        .ok()
        .and_then(|folder| left(&folder, &asked, update::now(context)));
    let stocks = found.map_or_else(|| scope_size(&picked, years), |left| left.stocks as i64);
    let already = found.map_or(0, |left| left.already as i64);
    let (histories, factors) = (stocks - already, found.map_or(stocks, |left| left.factors as i64));
    let days = years.count() * TRADING_DAYS;
    // a build asks for the indexes before the first stock
    let (index_requests, index_seconds) = match found {
        None => (2 * 12 * years.count(), INDEX_SECONDS),
        Some(_) => (0, 0.0),
    };
    let seconds =
        histories as f64 * history_seconds(asked.years.into()) + factors as f64 * FACTOR_SECONDS + index_seconds;
    let there = match found {
        Some(left) if left.written => bytes(stocks, days) - BYTES_FIXED,
        _ => already * days * BYTES_PER_REPLY_ROW + (stocks - factors) * BYTES_PER_STOCK,
    };
    let requests = histories + factors + index_requests + 10;
    let history = backfill(&picked, years, &now);
    Ok(BuildEstimate {
        years: years.count(),
        stocks,
        days,
        requests,
        seconds: seconds.round_ties_even() as i64,
        already,
        member_floors: member_floors(&picked),
        bytes: Some(bytes(stocks, days) - there),
        history_bytes: Some(history_bytes(&picked, years, &now)),
        calendar_days: calendar_days(requests, context),
        history_seconds: history.map(|(seconds, _)| seconds),
        history_calendar_days: history.map(|(_, requests)| days_of(requests)),
        scope,
    })
}

/// Build the last years from BaoStock into a data root without data as its first version, or go on with the build cut
/// short there; then add the days since. A cancel before the version leaves none, and the downloads.
pub fn data_build(request: BuildRequest, context: &Context) -> Answer<BuildResult> {
    let started = Instant::now();
    let (home, _) = home(context)?;
    let mut result = match folders::holds(&home) {
        Ok(Holds::AppData) => exists(&home)?,
        Ok(holds @ (Holds::PythonData | Holds::Incomplete(_) | Holds::UnfinishedCopy(_))) => {
            return Err(unlocated(refusal(&home, &holds, true)));
        }
        Ok(Holds::Missing | Holds::Empty | Holds::UnfinishedBuild(_) | Holds::Other) => {
            let asked = Asked {
                years: request.years.count() as u32,
                scope: scope_of(&request.scope),
                pool_name: request.pool_name,
            };
            not_only_without_data(&asked.scope, NO_DATA)?;
            let clock = || update::now(context);
            let mut pool = Ok(None);
            let save = |was: Option<&Before>| {
                let built = built_of(was, &asked);
                pool = saved_pool(
                    &home,
                    &built.scope,
                    built.pool_name.as_deref().unwrap_or(POOL_NAME),
                    context,
                );
            };
            let (source, _alone) = source(context)?;
            let what = format!("{}，最近 {} 年", scope_label(&asked.scope), asked.years);
            let job = Job::asks(&home, context, &source, Some(what));
            let outcome = build(&home, source, &asked, clock, job.clone(), save);
            let outcome = outcome.map_err(|failure| job.failed(failure, "建库"))?;
            let since = outcome.since.as_ref();
            let unfinished =
                since.and_then(|since| since.as_ref().map_or_else(Some, |since| since.unfinished.as_ref()));
            let stopped = job.stopped(unfinished);
            BuildResult {
                stopped,
                ..made(&home, &asked, outcome, pool)?
            }
        }
        Err(why) => return Err(unlocated(unreadable(&home, why))),
    };
    result.seconds = tenths(started.elapsed());
    Ok(result)
}

/// A time in seconds, to the tenth.
pub(super) fn tenths(time: Duration) -> f64 {
    (time.as_secs_f64() * 10.0).round_ties_even() / 10.0
}

/// The refusal of a data root that no field of the request names.
fn unlocated(mut failure: ErrorBody) -> ErrorBody {
    for detail in &mut failure.detail {
        detail.loc.clear();
    }
    failure
}

/// Refuses a list whose every stock is of the Beijing exchange, with what the user is told then.
pub(super) fn not_only_without_data(scope: &Scope, hint: &str) -> Answer<()> {
    let listed = scope.stocks.len();
    if listed == 0 || !scope.indexes.is_empty() || without_data(scope).len() < listed {
        return Ok(());
    }
    let message = format!("BaoStock has no data of the {listed} stocks listed");
    let detail = ErrorDetail {
        hint: Some(hint.into()),
        ..ErrorDetail::new("no_data", message.clone(), vec!["scope".into(), "stocks".into()])
    };
    Err(ErrorBody::new(Exit::NotFound, message, vec![detail], true))
}

fn exists(home: &Path) -> Answer<BuildResult> {
    let store = open(home, None)?;
    Ok(BuildResult {
        version: Some(store.id() as i64),
        version_name: Some(store.doc().name.clone()),
        ..nothing(BuildStatus::Exists)
    })
}

/// The result of a build that makes no version.
pub(super) fn nothing(status: BuildStatus) -> BuildResult {
    BuildResult {
        status,
        version: None,
        version_name: None,
        first: None,
        last: None,
        days: 0,
        requests: 0,
        seconds: 0.0,
        stocks: 0,
        pool_id: None,
        text: String::new(),
        missing: None,
        stopped: None,
    }
}

/// What a build came to: the data as it is now, the days added after it included.
fn made(home: &Path, asked: &Asked, outcome: Outcome, pool: Result<Option<String>, String>) -> Answer<BuildResult> {
    let mut result = BuildResult {
        requests: outcome.requests as i64,
        ..nothing(BuildStatus::NotPublished)
    };
    let mut text = Vec::new();
    text.extend(outcome.restarted.map(|why| restarted(why).to_string()));
    if outcome.version.is_none() {
        let no_bars = "选的股票在这段时间里 BaoStock 一根日线都没有：可能一直停牌，也可能代码不对。请换一些股票再建库";
        text.extend(outcome.no_bars.then(|| no_bars.to_string()));
        result.text = text.join("。");
        return Ok(result);
    }
    let was = outcome.completed.as_ref();
    text.extend(was.and_then(|was| completed(was, asked)));
    let store = open(home, None)?;
    let (range, data) = reading(home, &store, |store| Ok((trading_range(store)?, Data::of(store)?)))?;
    text.extend(missing(&built_of(was, asked).scope, &data));
    text.extend(later(home, outcome.since));
    text.extend(pool.as_ref().err().cloned());
    Ok(BuildResult {
        status: BuildStatus::Built,
        version: Some(store.id() as i64),
        version_name: Some(store.doc().name.clone()),
        first: Some(day_of(range.0)),
        last: Some(day_of(range.1)),
        days: data.days as i64,
        stocks: data.stocks.len() as i64,
        pool_id: pool.ok().flatten(),
        text: text.join("。"),
        missing: missing_of(&store),
        ..result
    })
}

/// What the version is of: where it was the build's before, what that one was asked for, as far as it can be told.
fn built_of(was: Option<&Before>, asked: &Asked) -> Asked {
    let was = was.cloned().unwrap_or_default();
    Asked {
        years: was.years.unwrap_or(asked.years),
        scope: was.scope.unwrap_or_else(|| asked.scope.clone()),
        pool_name: was.pool_name.or_else(|| asked.pool_name.clone()),
    }
}

fn restarted(why: Restarted) -> &'static str {
    match why {
        Restarted::Lost => "上次建库的记录读不出来，不知道已经下载的是哪些日子，所以重新下载了行情",
        Restarted::Old => "上次建库停下已经很久，所以按今天的日期重新下载了行情",
    }
}

/// What the version completed is of, where that is not what was asked for now.
fn completed(was: &Before, asked: &Asked) -> Option<String> {
    let other = was.years.is_some_and(|years| years != asked.years)
        || was.scope.as_ref().is_some_and(|scope| *scope != asked.scope);
    let years = was.years.map(|years| format!("最近 {years} 年"));
    let scope = was.scope.as_ref().map(scope_label);
    let what: Vec<String> = years.into_iter().chain(scope).collect();
    other.then(|| {
        format!(
            "上次建库只差最后一步，已经照上次选的建好：{}；这次选的没有用上",
            what.join("，")
        )
    })
}

/// The stocks the user listed that the data has no bar of.
pub(super) fn missing(scope: &Scope, data: &Data) -> Option<String> {
    let missing: Vec<&String> = scope
        .stocks
        .iter()
        .filter(|code| !data.stocks.contains(*code))
        .collect();
    let shown: Vec<&str> = missing.iter().take(SHOWN_MISSING).map(|code| code.as_str()).collect();
    let more = if missing.len() > shown.len() { "…" } else { "" };
    (!missing.is_empty()).then(|| {
        format!(
            "名单里有 {} 只股票 BaoStock 没有这段时间的数据：{}{more}",
            missing.len(),
            shown.join("、")
        )
    })
}

/// What came of the days since the build's last one, where it is not all of them.
fn later(home: &Path, since: Option<Result<wq_data::update::Outcome, Failure>>) -> Vec<String> {
    let left = |why: String| format!("之后的数据还没有补上：{why}。下次更新会接着补");
    match since {
        None => Vec::new(),
        Some(Err(failure)) => vec![left(why(home, failure))],
        Some(Ok(outcome)) => {
            let rejected = outcome.rejected.clone().map(left);
            let waiting = outcome
                .waiting
                .map(|day| format!("{} 的数据 BaoStock 还没有发布，收盘几小时后更新一次就有", day_of(day)));
            rejected.or(waiting).into_iter().chain(more(home, outcome)).collect()
        }
    }
}

/// The id of the pool the scope's list is saved as, None without a list; what to say where it is not saved.
pub(super) fn saved_pool(home: &Path, scope: &Scope, name: &str, context: &Context) -> Result<Option<String>, String> {
    if scope.stocks.is_empty() {
        return Ok(None);
    }
    let saved = pools::save(home, name, scope.stocks.clone(), None, context);
    saved.map(|pool| Some(pool.id)).map_err(|refusal| {
        let hint = refusal.detail.into_iter().next().and_then(|detail| detail.hint);
        format!("名单没有存成股票池「{name}」：{}", hint.unwrap_or(refusal.message))
    })
}

pub(super) fn scope_of(scope: &DataScope) -> Scope {
    let indexes: Vec<String> = scope.indexes.iter().map(|index| index.as_str().to_string()).collect();
    let stocks: Vec<String> = scope.stocks.iter().map(|code| code.0.clone()).collect();
    Scope::new(scope.all, &indexes, &stocks).expect("the request's checks are the scope's")
}

/// The stocks a first build of the last years of a scope fetches, from measured counts and the list.
fn scope_size(scope: &Scope, years: Years) -> i64 {
    let [one, three, five, _] = counts(scope);
    let counted = match years {
        Years::One => one,
        Years::Three => three,
        Years::Five => five,
    };
    counted + scope.stocks.len() as i64
}

/// The measured counts of a scope's stocks without its list's: over the last 1, 3 and 5 years, and ever.
fn counts(scope: &Scope) -> [i64; 4] {
    match (scope.covers("000300.SH"), scope.covers("000905.SH")) {
        _ if scope.all => ALL_STOCKS,
        (true, true) => BOTH_STOCKS,
        (true, false) => CSI300_STOCKS,
        (false, true) => CSI500_STOCKS,
        (false, false) => [0; 4],
    }
}

/// What so many stocks take over so many trading days: the version's grids, which hold every stock on every day, and
/// the downloads it was made from, which stay.
fn bytes(stocks: i64, days: i64) -> i64 {
    stocks * days * (bytes_per_cell() + BYTES_PER_REPLY_ROW) + stocks * BYTES_PER_STOCK + BYTES_FIXED
}

/// A stock's day in the version's grids.
pub(super) fn bytes_per_cell() -> i64 {
    let cell: usize = FIELDS.iter().map(|field| field.dtype.size()).sum();
    cell as i64
}

/// The day a backfill reaches back to: the latest first member list of the scope's indexes, else OLDEST.
fn oldest_day(scope: &Scope) -> String {
    latest_floor(scope).map_or_else(|| OLDEST.into(), |floor| floor.date.to_string())
}

/// What the years before the build's take: their own days, and the build's for the stocks they bring, which get their
/// whole history. Those of a scope of every stock were delisted before the build: BaoStock has no row to send for its
/// days.
fn history_bytes(scope: &Scope, years: Years, now: &str) -> i64 {
    let (since, first) = history_days(scope, years, now);
    let earlier = i64::from(first - since).max(0);
    let stocks = counts(scope)[3] + scope.stocks.len() as i64;
    let new = (stocks - scope_size(scope, years)) * years.count() * TRADING_DAYS;
    let row = if scope.all { 0 } else { BYTES_PER_REPLY_ROW };
    bytes(stocks, earlier * TRADING_DAYS / 365) + new * (bytes_per_cell() + row)
}

/// The seconds and requests of a backfill of these years, asking as a real one does (backfill::ahead); None where there
/// are none.
/// Members are taken to have come in evenly from the first list to five years ago, and of the stocks of a piece those
/// listed by its middle are counted: BaoStock has fewer days to send of the others.
fn backfill(scope: &Scope, years: Years, now: &str) -> Option<(i64, i64)> {
    let (since, first) = history_days(scope, years, now);
    let ago = |day: i32| f64::from(first - day) / 365.0 + years.count() as f64;
    let (picked, [.., five, ever]) = (scope.stocks.len() as f64, counts(scope).map(|count| count as f64));
    let held = |from: i32| match from == first {
        true => scope_size(scope, years) as f64,
        false => picked + five + (ever - five) * (ago(from) - 5.0) / (ago(since) - 5.0),
    };
    let asks = |from: i32, last: i32| {
        let middle = from.midpoint(last);
        let listed = match scope.all {
            true => listed_by(middle),
            false => picked + (held(from) - picked) * (1.0 - UNLISTED_A_YEAR * ago(middle)),
        };
        let new = held(from) - held(last + 1);
        (listed as usize, new.min(listed) as usize)
    };
    let days = (years.count() * TRADING_DAYS) as usize;
    let pieces = ahead(since, first - 1, days, asks);
    let seconds: f64 = pieces.iter().map(Size::seconds).sum();
    let stocks: usize = pieces.iter().map(|piece| piece.stocks + piece.new).sum();
    let lists = 2 * 12 * i64::from(first - since) / 365; // of the members, month by month
    (seconds > 0.0).then_some((seconds as i64, stocks as i64 + lists))
}

/// The days a backfill after the build adds: from the first one to the build's own first.
fn history_days(scope: &Scope, years: Years, now: &str) -> (i32, i32) {
    let day = |iso: &str| parse_iso(iso).expect("a date");
    let first = day(&now[..10]) - years.count() as i32 * 365;
    (day(&oldest_day(scope)), first)
}

/// How many SH/SZ stocks had been listed by a day.
pub(super) fn listed_by(day: i32) -> f64 {
    let years = (0..).step_by(5).map(f64::from);
    let since = day - parse_iso("2000-12-31").expect("a date");
    along(years.zip(LISTED), f64::from(since) / 365.25)
}

/// How many were listed at some time from a day to the last one.
pub(super) fn listed_since(first: i32, last: i32) -> f64 {
    let since_2000 = 26.9; // on 2026-11-14
    let years = [1.0, 3.0, 5.0, since_2000];
    along(years.into_iter().zip(ALL_STOCKS), f64::from(last - first) / 365.25)
}

/// The count at a number of years, on the line through those measured; before the first and after the last, theirs.
fn along(measured: impl Iterator<Item = (f64, i64)>, years: f64) -> f64 {
    let points: Vec<(f64, f64)> = measured.map(|(at, count)| (at, count as f64)).collect();
    let next = points.partition_point(|(at, _)| *at < years).clamp(1, points.len() - 1);
    let [(from, low), (to, high)] = [points[next - 1], points[next]];
    low + (high - low) * ((years - from) / (to - from)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_history_goes_back_to_the_later_first_member_list() {
        let of = |all: bool, indexes: &[&str]| {
            let indexes: Vec<String> = indexes.iter().map(|index| index.to_string()).collect();
            let listed = if all { vec![] } else { vec!["600000.SH".to_string()] };
            oldest_day(&Scope::new(all, &indexes, &listed).unwrap())
        };
        assert_eq!(of(true, &[]), "2000-01-01");
        assert_eq!(of(false, &[]), "2000-01-01");
        assert_eq!(of(false, &["000300.SH"]), "2006-01-04");
        assert_eq!(of(false, &["000905.SH"]), "2007-01-15");
        assert_eq!(of(false, &["000300.SH", "000905.SH"]), "2007-01-15");
    }

    #[test]
    fn a_count_is_on_the_line_between_those_measured_and_the_nearest_one_beside_them() {
        let at = |years| along([(1.0, 10), (3.0, 20), (4.0, 50)].into_iter(), years);
        assert_eq!(
            [0.0, 1.0, 2.0, 3.0, 3.5, 4.0, 9.0].map(at),
            [10.0, 10.0, 15.0, 20.0, 35.0, 50.0, 50.0]
        );
    }
}
