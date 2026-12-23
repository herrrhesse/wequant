//! The first build (wequant.data.build): the last years of the stocks a scope picks, from BaoStock into a data
//! directory without any data, as its first version; then the days since, as an update adds them.
//!
//! Each stock costs one request for its days and one for its factors, so a build takes hours. Every answer is kept, and
//! build.json says which days they are of: one cut short anywhere goes on where it was, and makes the version it would
//! have made. Its last day is one that every stock has its row of before the first is asked for: a stock asked for
//! before BaoStock published a day, and never again, would lack that day for good.

mod plan;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use wq_source::protocol::PACKAGE_VERSION;
use wq_source::{Config, Query, RawCache, Table};
use wq_store::date::{iso, timestamp};
use wq_store::scope::Scope;
use wq_store::version::VersionDoc;
use wq_store::{BuildPlan, Error, TradingDays, Unfinished, finish_first};

use crate::merge::{self, HISTORY_FIELDS, Histories, HistoryInput, INDEX_FIELDS, MergeError, Stop, is_beijing};
use crate::update::pace::{Expected, Pace};
use crate::update::source::{self, INDEXES, Source};
use crate::update::{self, Failure, Result, Step, Watch, calendar, part, patiently};

pub use plan::Restarted;

/// One stock's factor table (measured 2026-11-14).
pub const FACTOR_SECONDS: f64 = 0.51;
/// The indexes' bars and monthly member lists.
pub const INDEX_SECONDS: f64 = 180.0;
/// The calendar, and the last day's rows of every stock.
const CALENDAR_SECONDS: f64 = 60.0;
/// Merging and writing a stock's day.
const MERGE_SECONDS: f64 = 5e-6;
/// The days since the build's last one: often one or two.
const UPDATE_SECONDS: f64 = 90.0;
/// How often in a row, and after how long a wait, BaoStock is asked again while it cannot be reached.
const RECONNECTS: u32 = 5;
const RECONNECT_AFTER: Duration = Duration::from_secs(60);
/// The last days BaoStock may be late with. None of so many published is no delay.
const LATE_DAYS: usize = 5;

/// What the user asked for.
#[derive(Clone, Debug)]
pub struct Asked {
    pub years: u32,
    pub scope: Scope,
    /// What the scope's list of stocks is to be called.
    pub pool_name: Option<String>,
}

/// What a build did.
#[derive(Debug, Default)]
pub struct Outcome {
    /// The first version it committed; None where BaoStock has no bar of the stocks on the days.
    pub version: Option<u64>,
    /// The version is that of the build before, for which this was asked: only its last step was missing.
    pub completed: Option<Before>,
    /// BaoStock has the days, but on none of them a bar of the stocks.
    pub no_bars: bool,
    pub restarted: Option<Restarted>,
    /// What came of the days since the build's last one. A failure leaves them to the next update.
    pub since: Option<Result<update::Outcome>>,
    /// The requests sent, logins included.
    pub requests: u64,
}

/// One stock's history over some years, in seconds (measured 2026-11-14 for 3 years).
pub fn history_seconds(years: u32) -> f64 {
    match years {
        0..=1 => 2.0,
        2..=3 => 3.9,
        _ => 5.8,
    }
}

/// How far the first build of root got (wq_store::unfinished).
pub fn unfinished(root: &Path) -> wq_store::Result<Option<Unfinished>> {
    wq_store::unfinished(root, RawCache::in_data_dir(root).has_answers())
}

/// What a build cut short was asked for, as far as it can be told.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Before {
    pub years: Option<u32>,
    pub scope: Option<Scope>,
    pub pool_name: Option<String>,
}

impl Before {
    /// What the [`unfinished`] build of root was asked for.
    pub fn of(root: &Path, found: &Unfinished) -> Before {
        match found {
            Unfinished::Downloading(None) => Before::default(),
            Unfinished::Downloading(Some(plan)) => Before {
                years: Some(plan.years),
                scope: Some(plan.scope.clone()),
                pool_name: plan.pool_name.clone(),
            },
            Unfinished::Written(doc) => Before {
                years: doc.source["years"].as_u64().and_then(|years| years.try_into().ok()),
                scope: asked_scope(doc),
                pool_name: BuildPlan::read(root).ok().flatten().and_then(|plan| plan.pool_name),
            },
        }
    }
}

fn asked_scope(doc: &VersionDoc) -> Option<Scope> {
    let layers = wq_store::scope::held(doc).ok()?;
    layers.into_iter().next_back().map(|layer| layer.scope)
}

/// The stocks of a scope's list that BaoStock has no data of: those of the Beijing exchange.
pub fn without_data(scope: &Scope) -> Vec<&str> {
    let stocks = scope.stocks.iter().map(String::as_str);
    stocks.filter(|code| is_beijing(code)).collect()
}

/// Build root's first version, or go on with the build cut short before; then add the days since. clock says what time
/// it is, in seconds since 1970. Root has no manifest.json, and what is there is a first build's or no data. built is
/// called once, when the version is there and none of the days since: with what it was asked for, where that is not
/// asked.
pub fn build(
    root: &Path,
    config: Config,
    asked: &Asked,
    clock: impl Fn() -> i64,
    watch: Arc<dyn Watch>,
    built: impl FnOnce(Option<&Before>),
) -> Result<Outcome> {
    fs::create_dir_all(root).map_err(|source| Error::Io {
        path: root.into(),
        source,
    })?;
    let mut outcome = Outcome::default();
    let mut pace = Pace::new(Arc::clone(&watch));
    pace.at("build_calendar", 0.0, json!({}));
    let mut before = unfinished(root)?;
    if let Some(found @ Unfinished::Written(_)) = &before {
        let was = Before::of(root, found);
        if patiently(&*watch, || finish_first(root, || !watch.wait(Duration::ZERO)))? {
            (outcome.version, outcome.completed) = (Some(1), Some(was));
        } else {
            before = Some(Unfinished::Downloading(Some(planned(root)?)));
        }
    }
    if outcome.version.is_none() {
        update::usable_overrides(root)?;
        let (plan, restarted) = plan::plan(root, before, asked, clock());
        outcome.restarted = restarted;
        patiently(&*watch, || plan.write(root))?;
        let config = update::told(config.clone(), &watch);
        let opened = asking(&mut pace, &*watch, || Source::open(root, config.clone()))?;
        let mut job = Build {
            root,
            now: clock(),
            plan,
            source: opened,
            pace,
            watch: &watch,
        };
        let done = job.run();
        outcome.requests = job.source.requests();
        pace = job.pace;
        (outcome.version, outcome.no_bars) = match done? {
            Made::Version(version) => (Some(version), false),
            made => (None, matches!(made, Made::NoBars)),
        };
    }
    if outcome.version.is_some() {
        built(outcome.completed.as_ref());
        let after = Arc::new(After {
            from: pace.done(),
            watch,
        });
        let since = since(root, config, clock(), after);
        outcome.requests += since.as_ref().map_or(0, |since| since.requests);
        outcome.since = Some(since);
    }
    Ok(outcome)
}

/// What the build that left a damaged version 1 goes on with; an error where nothing says what it was asked for.
fn planned(root: &Path) -> Result<BuildPlan> {
    let damaged = || Error::Format {
        path: root.join("versions/1.json"),
        message: "a file of the version does not hold what it says".into(),
    };
    let plan = BuildPlan::read(root).ok().flatten();
    plan.ok_or_else(|| damaged().into())
}

/// Add the trading days closed since the version's last one; without any, only check the version, as an update does.
fn since(root: &Path, config: Config, now: i64, watch: Arc<dyn Watch>) -> Result<update::Outcome> {
    let last = wq_store::Store::open(root)?.calendar().last().copied();
    let published = TradingDays::read(root).ok().flatten();
    if last.is_some_and(|last| calendar::closed_since(published.as_ref(), last, now) > 0) {
        return update::update(root, config, now, watch);
    }
    let _ = update::check(root, now, &*watch); // the data is there whatever comes of it: the next update checks it then
    Ok(update::Outcome::default())
}

/// Who hears the update that follows a build: its share of the whole comes after the build's.
struct After {
    from: f64,
    watch: Arc<dyn Watch>,
}

impl Watch for After {
    fn report(&self, step: Step) {
        self.watch.report(Step {
            fraction: self.from + (1.0 - self.from) * step.fraction,
            ..step
        });
    }

    fn wait(&self, time: Duration) -> bool {
        self.watch.wait(time)
    }

    fn commit(&self) -> Option<Box<dyn std::any::Any>> {
        self.watch.commit()
    }
}

/// What BaoStock answers: while it cannot be reached, it is asked again after a minute, [`RECONNECTS`] times.
fn asking<T>(pace: &mut Pace, watch: &dyn Watch, mut ask: impl FnMut() -> Result<T>) -> Result<T> {
    let mut attempt = 0;
    loop {
        match ask() {
            Err(Failure::Source(error)) if error.may_pass() && attempt < RECONNECTS => {
                attempt += 1;
                let params = json!({"seconds": RECONNECT_AFTER.as_secs(), "attempt": attempt, "of": RECONNECTS});
                pace.at("build_reconnect", 0.0, params);
                if !watch.wait(RECONNECT_AFTER) {
                    return Err(Failure::Stopped);
                }
            }
            answer => return answer,
        }
    }
}

struct Build<'a> {
    root: &'a Path,
    now: i64,
    plan: BuildPlan,
    source: Source,
    pace: Pace,
    watch: &'a Arc<dyn Watch>,
}

enum Made {
    Version(u64),
    /// BaoStock has none of the days.
    NoDays,
    /// None of the stocks has a bar on them.
    NoBars,
}

/// What a build knows before it downloads the first stock.
struct Begun {
    days: Vec<i32>,
    /// What it reads besides the stocks' own answers.
    input: HistoryInput,
    stocks: Vec<String>,
}

impl Build<'_> {
    fn run(&mut self) -> Result<Made> {
        let begun = self.begin();
        if let Err(Failure::Rejected(_)) = begun {
            self.source.discard(); // the stocks' own answers are refused one by one
        }
        let Some(Begun { days, input, stocks }) = begun? else {
            return Ok(Made::NoDays);
        };
        let with_rows = self.histories(&stocks)?;
        let factors = self.factors(&with_rows)?;
        self.go_on()?;
        self.pace.at("build_merge", 0.0, json!({}));
        let mut histories = Histories::first_build(self.root, &self.plan.scope, &days, input)?;
        self.pace.costs(true);
        for (done, code) in with_rows.iter().enumerate() {
            self.go_on()?;
            self.pace.at("build_merge", part(done, with_rows.len()), json!({}));
            histories.stock(code, &self.history(code)?)?;
        }
        let mut plan = match histories.finish(&factors) {
            Err(MergeError::Stop(Stop::NoBars)) => return Ok(Made::NoBars),
            plan => plan?,
        };
        plan.note("years", self.plan.years.into());
        self.go_on()?;
        let version = update::commit(self.root, plan, (&mut self.pace, "build_commit"), self.watch)?;
        Ok(Made::Version(version))
    }

    /// None where BaoStock has none of the days.
    fn begin(&mut self) -> Result<Option<Begun>> {
        self.pace.plan(&self.expected(guess(&self.plan.scope)));
        let days = self.days()?;
        if days.is_empty() {
            return Ok(None);
        }
        let mut input = HistoryInput {
            client: PACKAGE_VERSION.into(),
            stock_basic: self.ask(|source| source.fresh(Query::stock_basic()))?,
            ..HistoryInput::default()
        };
        let asked = merge::days_to_ask(None, &days);
        let requests = INDEXES.len() * (asked.len() + 1);
        let mut done = 0;
        let mut one = |job: &mut Self, query: Query| {
            job.go_on()?;
            job.pace.at("build_indexes", part(done, requests), json!({}));
            job.pace.costs(!job.source.has(&query));
            done += 1;
            job.get(query)
        };
        for (index, list) in INDEXES {
            let bars = source::bars(index, &INDEX_FIELDS, &iso(self.plan.first), &iso(self.plan.last));
            input.index_bars.insert(index.into(), one(self, bars)?);
            let lists = asked.iter().map(|&day| Ok((day, one(self, list(&iso(day)))?)));
            input.members.insert(index.into(), lists.collect::<Result<_>>()?);
        }
        let stocks = merge::first_stocks(&self.plan.scope, &days, &input)?;
        self.pace.plan(&self.expected(stocks.len()));
        Ok(Some(Begun { days, input, stocks }))
    }

    /// The stages ahead, of so many stocks.
    fn expected(&self, stocks: usize) -> [Expected; 7] {
        let (stocks, days) = (stocks as f64, f64::from(self.plan.years) * 243.0);
        [
            ("build_calendar", CALENDAR_SECONDS),
            ("build_indexes", INDEX_SECONDS),
            ("build_stocks", stocks * history_seconds(self.plan.years)),
            ("build_factors", stocks * FACTOR_SECONDS),
            ("build_merge", stocks * days * MERGE_SECONDS),
            ("build_commit", stocks * days * MERGE_SECONDS),
            ("update", UPDATE_SECONDS),
        ]
    }

    /// The trading days of the plan, up to the last one BaoStock has every stock's row of; none where it has none of
    /// the last ones. The data directory gets the calendar.
    fn days(&mut self) -> Result<Vec<i32>> {
        let query = calendar::query(self.plan.first, self.now);
        let answer = self.ask(|source| source.fresh(query.clone()))?;
        let published = calendar::published(&answer)
            .ok_or_else(|| Failure::Rejected("BaoStock 给的交易日历是空的，或者格式不对".into()))?;
        let at = timestamp(self.now);
        patiently(&**self.watch, || {
            TradingDays::publish(self.root, published.clone(), &[], "baostock", &at)
        })?;
        let within = |day: &i32| (self.plan.first..=self.plan.last).contains(day);
        let mut days: Vec<i32> = published.days.into_iter().filter(within).collect();
        for _ in 0..LATE_DAYS {
            let Some(&last) = days.last() else { break };
            if self.is_published(last)? {
                return Ok(days);
            }
            days.pop();
            if let Some(&last) = days.last() {
                self.plan.last = last;
                patiently(&**self.watch, || self.plan.write(self.root))?;
            }
        }
        Ok(Vec::new())
    }

    /// Whether BaoStock has the stocks' rows of a day: they come all at once.
    fn is_published(&mut self, day: i32) -> Result<bool> {
        self.go_on()?;
        let query = Query::daily_snapshot(&iso(day));
        let rows = self.get(query.clone())?;
        if rows.is_empty() {
            return Ok(false);
        }
        merge::check_snapshot(day, &rows).map_err(MergeError::Stop)?;
        Ok(true)
    }

    /// Download each stock's history; the stocks with a row.
    fn histories(&mut self, stocks: &[String]) -> Result<Vec<String>> {
        let mut with_rows = Vec::new();
        for (done, code) in stocks.iter().enumerate() {
            self.go_on()?;
            let progress = json!({"code": code, "done": done, "total": stocks.len()});
            self.pace.at("build_stocks", part(done, stocks.len()), progress);
            self.pace.costs(!self.source.has(&self.history_of(code)));
            let rows = self.history(code)?;
            if !rows.is_empty() {
                with_rows.push(code.clone());
            }
        }
        Ok(with_rows)
    }

    fn history_of(&self, code: &str) -> Query {
        source::bars(code, &HISTORY_FIELDS, &iso(self.plan.first), &iso(self.plan.last))
    }

    fn history(&mut self, code: &str) -> Result<Table> {
        let query = self.history_of(code);
        let rows = self.get(query.clone())?;
        if let Err(stop) = merge::check_history(code, &rows) {
            self.source.refuse(&query);
            return Err(MergeError::Stop(stop).into());
        }
        Ok(rows)
    }

    /// Download each stock's factor table as of the build's last day.
    fn factors(&mut self, stocks: &[String]) -> Result<BTreeMap<String, Table>> {
        let mut factors = BTreeMap::new();
        for (done, code) in stocks.iter().enumerate() {
            self.go_on()?;
            let progress = json!({"done": done, "total": stocks.len()});
            self.pace.at("build_factors", part(done, stocks.len()), progress);
            let query = source::factors(code, &iso(self.plan.last));
            self.pace.costs(!self.source.has(&query));
            factors.insert(code.clone(), self.ask(|source| source.settled(query.clone()))?);
        }
        Ok(factors)
    }

    fn get(&mut self, query: Query) -> Result<Table> {
        self.ask(|source| source.get(query.clone()))
    }

    fn ask(&mut self, mut ask: impl FnMut(&mut Source) -> Result<Table>) -> Result<Table> {
        let source = &mut self.source;
        asking(&mut self.pace, &**self.watch, || ask(source))
    }

    fn go_on(&self) -> Result<()> {
        update::go_on(&**self.watch)
    }
}

/// About how many stocks a scope picks, before BaoStock says so.
fn guess(scope: &Scope) -> usize {
    match scope.all {
        true => 5_400,
        false => 600 * scope.indexes.len() + scope.stocks.len(),
    }
}
