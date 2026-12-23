//! The daily update (wequant.data.update and build.join): the trading days that closed after the data's last one,
//! asked of BaoStock and committed as one version, then the history of the stocks those days brought in, as another.
//!
//! A day costs two requests, its rows and its adjustment events; the calendar, the stocks' names and dates, each
//! index's bars and its member lists cost one or a few an update, a stock with an event or new to the data one more.
//! What was downloaded stays in the raw files, so an update cut short goes on from there. A version is written whole
//! or not at all, and what comes after a committed one no longer fails the update ([`Outcome::unfinished`]).

pub(crate) mod calendar;
pub(crate) mod pace;
pub(crate) mod source;

use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use wq_source::protocol::PACKAGE_VERSION;
use wq_source::{Config, Pause, Query, Table};
use wq_store::date::{iso, timestamp};
use wq_store::scope::held;
use wq_store::{Options, Store, TradingDays, Writer};

use crate::derive::overrides::Loaded;
use crate::merge::{self, Histories, MergeError, Params, Plan, RawInput, Stop};

use pace::{Expected, Pace};
use source::{INDEXES, Source};

pub use calendar::{is_due, today};
pub use pace::Step;

/// One day's rows of every stock (59.8 s, BaoStock's probe of 2026-11-14).
const SECONDS_PER_DAY: f64 = 60.0;
/// One stock's days (0.3 to 1.5 s, the same probe).
const SECONDS_PER_STOCK: f64 = 0.8;
/// One stock's factor table.
const FACTOR_SECONDS: f64 = 0.5;
/// Stocks with an adjustment event on a trading day (21 over the year to 2026-11-06).
const FACTORS_PER_DAY: f64 = 20.0;
const MERGE: Expected = ("update_merge", 10.0);
const COMMIT: Expected = ("update_commit", 5.0);
/// How long a write waits for another writer, a clean-up say.
const LOCK_PATIENCE: Duration = Duration::from_secs(60);

/// Who started a job: hears how far it is and says when it is to stop.
pub trait Watch: Send + Sync {
    fn report(&self, step: Step);

    /// Waits, but no longer than until the job is to stop: whether it goes on. Without a time it only asks.
    fn wait(&self, time: Duration) -> bool;

    /// The job writes its version until the answer is dropped, and is not to be stopped before; None where it is to
    /// stop already.
    fn commit(&self) -> Option<Box<dyn Any>>;
}

/// Why a job ended without what it was to do; what was downloaded stays.
#[derive(Debug)]
pub enum Failure {
    /// It was told to stop.
    Stopped,
    /// BaoStock's answers are not usable, in words for the user: they are asked for again the next time.
    Rejected(String),
    Source(wq_source::Error),
    Merge(MergeError),
}

impl From<wq_source::Error> for Failure {
    fn from(error: wq_source::Error) -> Failure {
        match error {
            wq_source::Error::Stopped => Failure::Stopped,
            error => Failure::Source(error),
        }
    }
}

impl From<MergeError> for Failure {
    fn from(error: MergeError) -> Failure {
        match error {
            MergeError::Store(wq_store::Error::Stopped) => Failure::Stopped,
            MergeError::Stop(
                stop @ (Stop::Fields { .. } | Stop::SnapshotMissing { .. } | Stop::SnapshotDate { .. } | Stop::NoBars),
            ) => Failure::Rejected(stop.to_string()),
            error => Failure::Merge(error),
        }
    }
}

impl From<wq_store::Error> for Failure {
    fn from(error: wq_store::Error) -> Failure {
        MergeError::from(error).into()
    }
}

pub(crate) type Result<T> = std::result::Result<T, Failure>;

/// What an update did.
#[derive(Debug, Default)]
pub struct Outcome {
    /// The version it began with.
    pub base: u64,
    /// The last version it committed.
    pub version: Option<u64>,
    /// The days it added.
    pub days: Vec<i32>,
    /// The first closed trading day BaoStock has no row of yet.
    pub waiting: Option<i32>,
    /// The days' data_issues rows by kind.
    pub issues: BTreeMap<String, usize>,
    /// The index bars added, by index.
    pub indexes: BTreeMap<String, usize>,
    /// The indexes BaoStock has no bar of on the last of the days yet: the update of the next day asks for it again.
    pub indexes_behind: Vec<String>,
    /// How many stocks got the history the data owed them.
    pub joined: usize,
    /// The derived fields were computed again, without a new day: the rules or the overrides file had changed.
    pub recomputed: bool,
    /// Why BaoStock's answers were not used; nothing was committed then.
    pub rejected: Option<String>,
    /// What kept the update, its days committed, from the new stocks' history: the next one goes on with it.
    pub unfinished: Option<Failure>,
    /// The requests sent, logins included.
    pub requests: u64,
}

/// Bring root's data up to now (seconds since 1970). A session waits as watch says, whatever config does.
pub fn update(root: &Path, config: Config, now: i64, watch: Arc<dyn Watch>) -> Result<Outcome> {
    let store = Store::open(root)?;
    usable_overrides(root)?;
    let config = told(config, &watch);
    let mut pace = Pace::new(Arc::clone(&watch));
    pace.at("update_calendar", 0.0, json!({}));
    let mut job = Update {
        root,
        now,
        source: Source::open(root, config)?,
        pace,
        watch,
        basic: None,
        outcome: Outcome {
            base: store.id(),
            ..Outcome::default()
        },
    };
    let done = job.run(store);
    let mut outcome = job.outcome;
    outcome.requests = job.source.requests();
    match done {
        Ok(()) => {}
        Err(failure) if outcome.version.is_some() => outcome.unfinished = Some(failure),
        Err(Failure::Rejected(problem)) => outcome.rejected = Some(problem),
        Err(failure) => return Err(failure),
    }
    let _ = check(root, now, &*job.watch); // the update is done whatever comes of it: the next one checks it then
    Ok(outcome)
}

/// config for a session that waits as watch says.
pub(crate) fn told(config: Config, watch: &Arc<dyn Watch>) -> Config {
    let watch = Arc::clone(watch);
    Config {
        pause: Pause::new(move |time| watch.wait(time)),
        ..config
    }
}

/// A mistake in the overrides file would stop the merge, after everything is downloaded.
pub(crate) fn usable_overrides(root: &Path) -> Result<()> {
    match Loaded::read(root) {
        Ok(_) => Ok(()),
        Err(invalid) => Err(MergeError::Stop(Stop::Overrides { problem: invalid.0 }).into()),
    }
}

/// Check the current version, unless its record is there, and move the roles on: this job made it, or one that ended
/// before the check, or right after it.
pub(crate) fn check(root: &Path, now: i64, watch: &dyn Watch) -> Result<()> {
    let current = Store::open(root)?.id();
    if !matches!(wq_store::read_check(root, current), Ok(Some(_))) {
        let stopped = || !watch.wait(Duration::ZERO);
        patiently(watch, || {
            wq_store::record_check_until(root, current, Options::default(), stopped)
        })?;
    }
    patiently(watch, || wq_store::advance(root, now))?;
    Ok(())
}

/// What a write gives, tried again while another writer holds the lock.
pub(crate) fn patiently<T>(watch: &dyn Watch, mut write: impl FnMut() -> wq_store::Result<T>) -> Result<T> {
    let end = Instant::now() + LOCK_PATIENCE;
    loop {
        match write() {
            Err(wq_store::Error::Locked { .. }) if Instant::now() < end => {
                if !watch.wait(Duration::from_millis(100)) {
                    return Err(Failure::Stopped);
                }
            }
            done => return Ok(done?),
        }
    }
}

/// Commit a plan. Stopped between two files it leaves none; from the version's own file on it is not stopped.
pub(crate) fn commit(
    root: &Path,
    plan: Plan,
    (pace, stage): (&mut Pace, &'static str),
    watch: &Arc<dyn Watch>,
) -> Result<u64> {
    go_on(&**watch)?;
    pace.at(stage, 0.0, json!({}));
    let asked = Arc::clone(watch);
    let writer = patiently(&**watch, || Writer::begin(root))?;
    let writer = writer.until(move || !asked.wait(Duration::ZERO));
    let version = merge::write(writer, plan, None, || watch.commit())?;
    pace.at(stage, 1.0, json!({}));
    Ok(version)
}

/// Answers from the raw files come without a wait, where a job hears that it is to stop.
pub(crate) fn go_on(watch: &dyn Watch) -> Result<()> {
    match watch.wait(Duration::ZERO) {
        true => Ok(()),
        false => Err(Failure::Stopped),
    }
}

struct Update<'a> {
    root: &'a Path,
    now: i64,
    source: Source,
    pace: Pace,
    watch: Arc<dyn Watch>,
    /// The stocks' names and dates, once asked for.
    basic: Option<Table>,
    outcome: Outcome,
}

impl Update<'_> {
    fn run(&mut self, store: Store) -> Result<()> {
        let done = self.steps(store);
        if let Err(Failure::Rejected(_)) = done {
            self.source.discard();
        }
        done
    }

    fn steps(&mut self, store: Store) -> Result<()> {
        let due = self.due(&store)?;
        match due.is_empty() {
            true => drop(store),
            false => self.add(store, &due)?,
        }
        self.join()?;
        self.recompute()
    }

    /// The closed trading days the data lacks, by the calendar BaoStock has now, which the data directory gets too.
    fn due(&mut self, store: &Store) -> Result<Vec<i32>> {
        let known = store.calendar();
        let last = known[known.len() - 1];
        let answer = self.source.fresh(calendar::query(last, self.now))?;
        let published = calendar::published(&answer)
            .ok_or_else(|| Failure::Rejected("BaoStock 给的交易日历是空的，或者格式不对；数据库没有改动".into()))?;
        let at = timestamp(self.now);
        let calendar = patiently(&*self.watch, || {
            TradingDays::publish(self.root, published.clone(), known, "baostock", &at)
        })?;
        let latest = calendar::latest(self.now);
        let after = calendar.after(last).iter().copied();
        Ok(after.take_while(|&day| day <= latest).collect())
    }

    /// The due days BaoStock has, as one version.
    fn add(&mut self, store: Store, due: &[i32]) -> Result<()> {
        let mut raw = RawInput {
            client: PACKAGE_VERSION.into(),
            ..RawInput::default()
        };
        let days = match listed_alone(&store, due.len())? {
            None => self.by_day(&store, due, &mut raw)?,
            Some(stocks) => self.by_stock(&stocks, due, &mut raw)?,
        };
        self.outcome.waiting = due.get(days.len()).copied();
        let Some(&last) = days.last() else {
            return Ok(());
        };
        raw.stock_basic = Some(self.basic()?);
        for (index, list) in INDEXES {
            let asked = merge::days_to_ask(store.calendar().last().copied(), &days);
            let lists = asked
                .into_iter()
                .map(|day| Ok((day, self.source.get(list(&iso(day)))?)));
            raw.members.insert(index.into(), lists.collect::<Result<_>>()?);
        }
        let ahead = merge::ahead(&store, &raw, &days)?;
        let factors = ahead.factors.len() as f64 * FACTOR_SECONDS;
        self.pace.plan(&rest(factors, ahead.joining));
        for (done, code) in ahead.factors.iter().enumerate() {
            let progress = json!({"done": done, "total": ahead.factors.len()});
            self.pace
                .at("update_factors", part(done, ahead.factors.len()), progress);
            raw.factors.insert(code.clone(), self.factors(code, last)?);
        }
        self.pace.at("update_indexes", 0.0, json!({}));
        for (index, _) in INDEXES {
            let first = merge::index_lacks(&store, index)?.first().copied().unwrap_or(days[0]);
            let bars = source::bars(index, &merge::INDEX_FIELDS, &iso(first), &iso(last));
            raw.index_bars.insert(index.into(), self.source.get(bars)?);
        }
        self.go_on()?;
        self.pace.at("update_merge", 0.0, json!({}));
        let params = Params {
            factor_codes: ahead.factors,
            days,
        };
        let plan = merge::plan(&store, &raw, &params)?;
        let (issues, indexes, behind) = (
            plan.added.clone(),
            plan.index_bars_added(&store)?,
            plan.indexes_behind(),
        );
        drop((store, raw));
        self.commit(plan)?;
        self.outcome.days = params.days;
        self.outcome.issues = issues;
        self.outcome.indexes = indexes;
        self.outcome.indexes_behind = behind;
        Ok(())
    }

    /// Every stock's rows of each due day and its adjustment events, up to the first day BaoStock has no row of; the
    /// days it has.
    fn by_day(&mut self, store: &Store, due: &[i32], raw: &mut RawInput) -> Result<Vec<i32>> {
        let factors = due.len() as f64 * FACTORS_PER_DAY * FACTOR_SECONDS;
        let days = due.len() as f64 * SECONDS_PER_DAY;
        self.pace
            .plan(&[&[("update_snapshot", days)], &rest(factors, 0)[..]].concat());
        let mut rows = Rows {
            days: due.len(),
            expected: self.usual_rows(store),
            fetched: 0,
        };
        for (n, &day) in due.iter().enumerate() {
            self.go_on()?;
            let (text, pace) = (iso(day), &mut self.pace);
            rows.say(pace, (n, &text), 0, false);
            let on_page = &mut |found| rows.say(pace, (n, &text), found, false);
            let snapshot = self.source.paged(Query::daily_snapshot(&text), on_page)?;
            if snapshot.is_empty() {
                return Ok(due[..n].to_vec());
            }
            if let Err(stop) = merge::check_snapshot(day, &snapshot) {
                self.source.refuse(&Query::daily_snapshot(&text));
                return Err(MergeError::Stop(stop).into());
            }
            rows.say(&mut self.pace, (n, &text), snapshot.len(), true);
            raw.snapshots.insert(day, snapshot);
            raw.daily_factors
                .insert(day, self.source.get(Query::daily_adjust_factor(&text))?);
        }
        Ok(due.to_vec())
    }

    /// The rows a day usually has: the last day's, else the stocks BaoStock listed, else the data's.
    fn usual_rows(&self, store: &Store) -> usize {
        let last = store.calendar()[store.calendar().len() - 1];
        let kept = [Query::daily_snapshot(&iso(last)), Query::stock_basic()];
        let found = kept.iter().find_map(|query| self.source.kept(query));
        found.map_or(store.codes().len(), |table| table.len())
    }

    /// Each stock's rows over the due days, and the adjustment events of the days up to the last one with a row; those
    /// days.
    fn by_stock(&mut self, stocks: &[String], due: &[i32], raw: &mut RawInput) -> Result<Vec<i32>> {
        let factors = due.len() as f64 * FACTORS_PER_DAY * FACTOR_SECONDS;
        let seconds = stocks.len() as f64 * SECONDS_PER_STOCK;
        self.pace
            .plan(&[&[("update_stocks", seconds)], &rest(factors, 0)[..]].concat());
        let (first, last) = (iso(due[0]), iso(due[due.len() - 1]));
        for (done, code) in stocks.iter().enumerate() {
            self.go_on()?;
            let progress = json!({"code": code, "done": done, "total": stocks.len()});
            self.pace.at("update_stocks", part(done, stocks.len()), progress);
            let bars = source::bars(code, &merge::HISTORY_FIELDS, &first, &last);
            raw.histories.insert(code.clone(), self.source.get(bars)?);
        }
        let dates = raw
            .histories
            .values()
            .flat_map(|table| &table.rows)
            .filter_map(|row| row.first());
        let reached = dates.max().cloned().unwrap_or_default();
        let days: Vec<i32> = due.iter().copied().filter(|&day| iso(day) <= reached).collect();
        for &day in &days {
            let events = self.source.get(Query::daily_adjust_factor(&iso(day)))?;
            raw.daily_factors.insert(day, events);
        }
        Ok(days)
    }

    /// The history of the stocks the data owes some days before their first bar, as a version of its own.
    fn join(&mut self) -> Result<()> {
        let store = Store::open(self.root)?;
        if merge::joining_since(store.doc()).is_none() {
            return Ok(());
        }
        let basic = self.basic()?;
        let Some(mut histories) = Histories::joining(&store, (Some(basic), PACKAGE_VERSION))? else {
            return Ok(());
        };
        let last = store.calendar()[store.calendar().len() - 1];
        let stocks = histories.stocks().to_vec();
        self.pace.plan(&joining(stocks.len()));
        let mut factors = BTreeMap::new();
        for (done, stock) in stocks.iter().enumerate() {
            self.go_on()?;
            let progress = json!({"code": stock.code, "done": done, "total": stocks.len()});
            self.pace.at("update_join", part(done, stocks.len()), progress);
            let bars = source::bars(&stock.code, &merge::HISTORY_FIELDS, &iso(stock.first), &iso(stock.last));
            let rows = self.source.get(bars)?;
            histories.stock(&stock.code, &rows)?;
            if !rows.is_empty() {
                factors.insert(stock.code.clone(), self.factors(&stock.code, last)?);
            }
        }
        self.go_on()?;
        self.pace.at("update_merge", 0.0, json!({}));
        let plan = histories.finish(&factors)?;
        drop(store);
        let joined = plan.reason().params["count"].as_u64().unwrap_or(0) as usize;
        self.commit(plan)?;
        self.outcome.joined = joined;
        Ok(())
    }

    /// The derived fields again, where the update made no version, which has them, and the program's rules or the
    /// user's overrides are others than the data's.
    fn recompute(&mut self) -> Result<()> {
        if self.outcome.version.is_some() {
            return Ok(());
        }
        let store = Store::open(self.root)?;
        if merge::is_current(&store)? {
            return Ok(());
        }
        self.pace.plan(&[MERGE, COMMIT]);
        self.pace.at("update_merge", 0.0, json!({}));
        let plan = merge::rederive(&store)?;
        drop(store);
        self.commit(plan)?;
        self.outcome.recomputed = true;
        Ok(())
    }

    fn commit(&mut self, plan: Plan) -> Result<()> {
        let version = commit(self.root, plan, (&mut self.pace, "update_commit"), &self.watch)?;
        self.outcome.version = Some(version);
        Ok(())
    }

    /// The stocks' names and dates, asked for once an update.
    fn basic(&mut self) -> Result<Table> {
        if self.basic.is_none() {
            self.basic = Some(self.source.fresh(Query::stock_basic())?);
        }
        Ok(self.basic.clone().unwrap_or_default())
    }

    fn factors(&mut self, code: &str, as_of: i32) -> Result<Table> {
        self.go_on()?;
        self.source.get(source::factors(code, &iso(as_of)))
    }

    fn go_on(&self) -> Result<()> {
        go_on(&*self.watch)
    }
}

/// The stocks of a data scope that is lists alone, where to ask for each one's days costs less than for every stock's
/// on each day; None otherwise.
fn listed_alone(store: &Store, days: usize) -> Result<Option<Vec<String>>> {
    let layers = held(store.doc()).map_err(wq_store::Error::Invalid)?;
    let lists = layers
        .iter()
        .all(|layer| !layer.scope.all && layer.scope.indexes.is_empty());
    let stocks: BTreeSet<String> = layers.into_iter().flat_map(|layer| layer.scope.stocks).collect();
    let cheaper = stocks.len() as f64 * SECONDS_PER_STOCK < days as f64 * SECONDS_PER_DAY;
    Ok((lists && cheaper).then(|| stocks.into_iter().collect()))
}

/// The stages after the days' rows: factor tables that take some seconds, then a join of some stocks.
fn rest(factors: f64, joiners: usize) -> Vec<Expected> {
    let join = if joiners == 0 {
        0.0
    } else {
        joining(joiners).iter().map(|(_, seconds)| seconds).sum()
    };
    vec![
        ("update_factors", factors),
        ("update_indexes", 5.0), // the stocks' names, two member lists and two indexes' bars
        MERGE,
        COMMIT,
        ("update_join", join),
    ]
}

/// The stages of a join of some stocks.
fn joining(stocks: usize) -> [Expected; 3] {
    [("update_join", stocks as f64 * SECONDS_PER_STOCK), MERGE, COMMIT]
}

pub(crate) fn part(done: usize, total: usize) -> f64 {
    done as f64 / total.max(1) as f64
}

/// The days' stage counted in rows: those of the days done, and those a day is expected to have (as many as the day
/// before it) until its last page is in.
struct Rows {
    days: usize,
    expected: usize,
    fetched: usize,
}

impl Rows {
    /// Day n (from 0) has some rows so far; all of them once it is done.
    fn say(&mut self, pace: &mut Pace, (n, day): (usize, &str), rows: usize, done: bool) {
        let usual = if done { rows } else { rows.max(self.expected) };
        let of_day = if done {
            1.0
        } else {
            (part(rows, self.expected)).min(1.0)
        };
        let params = json!({
            "day": day,
            "day_n": n + 1,
            "days": self.days,
            "day_rows": rows,
            "day_total": usual,
            "rows": self.fetched + rows,
            "rows_total": self.fetched + usual * (self.days - n),
        });
        pace.at("update_snapshot", (n as f64 + of_day) / self.days as f64, params);
        if done {
            self.fetched += rows;
            self.expected = rows;
        }
    }
}
