//! The daily update (wequant.data.update and build.join): the trading days that closed after the data's last one,
//! asked of BaoStock and committed as one version (as several where they are many: [`days`]), then the history of the
//! stocks those days brought in, as another.
//!
//! A day costs two requests, its rows and its adjustment events; the calendar, the stocks' names and dates, each
//! index's bars and its member lists cost one or a few an update, a stock with an event or new to the data one more.
//! Last come the rows BaoStock published late ([`late`]), as another version still.
//! What was downloaded stays in the raw files, so an update cut short goes on from there. A version is written whole
//! or not at all, and what comes after a committed one no longer fails the update ([`Outcome::unfinished`]).

pub(crate) mod calendar;
mod days;
mod factors;
mod late;
pub(crate) mod pace;
pub(crate) mod source;

use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use wq_source::protocol::PACKAGE_VERSION;
use wq_source::{Again, Config, Query, Table, Trouble};
use wq_store::date::timestamp;
use wq_store::{Options, Store, TradingDays, Writer};

use crate::derive::overrides::Loaded;
use crate::downloads::Downloads;
use crate::merge::own::Seam;
use crate::merge::{self, Histories, Lacking, MergeError, Plan, Stop, Wanted};
use crate::stocks::{Days, Listed, enough, whole};
use crate::waits::Wait;

use pace::{Expected, Pace};

pub use calendar::{is_due, last_closed, midnight, today};
pub use days::MOST_DAYS;
pub use pace::Step;

/// One stock's days (0.3 to 1.5 s, the same probe).
pub(crate) const SECONDS_PER_STOCK: f64 = 0.8;
/// One stock's factor table.
const FACTOR_SECONDS: f64 = 0.5;
/// The stocks' names, two member lists and two indexes' bars.
const INDEXES_SECONDS: f64 = 5.0;
pub(crate) const MERGE: Expected = ("update_merge", 10.0);
pub(crate) const COMMIT: Expected = ("update_commit", 5.0);
/// How long a write waits for another writer, a clean-up say.
const LOCK_PATIENCE: Duration = Duration::from_secs(60);

/// Who started a job: hears how far it is and says when it is to stop.
pub trait Watch: Send + Sync {
    fn report(&self, step: Step);

    /// Waits, but no longer than until the job is to stop: whether it goes on. Without a time it only asks.
    fn wait(&self, time: Duration) -> bool;

    /// Whether whoever started the job has it wait for BaoStock while that cannot be used, for hours if need be.
    fn is_patient(&self) -> bool {
        true
    }

    /// BaoStock cannot be used: waits until it is asked again. How long that took; None where the job is to stop.
    fn hold(&self, wait: &Wait) -> Option<Duration> {
        self.wait(wait.time).then_some(wait.time)
    }

    /// So many of the stocks the job downloads now are there.
    fn downloaded(&self, _done: usize, _total: usize) {}

    /// Something asked of BaoStock failed. It is asked again after so long; None: not by itself.
    fn failed(&self, _error: &wq_source::Error, _again: Option<Duration>) {}

    /// BaoStock answers again.
    fn answered(&self) {}

    /// A line for the log: what went wrong with BaoStock, and what came of it.
    fn note(&self, _line: &str) {}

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
    /// BaoStock gave no whole answer of these stocks, of so many: too few for a version to be of use.
    Missing {
        stocks: Vec<Lacking>,
        of: usize,
    },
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

impl Outcome {
    /// What this update and the one before it did, which was stopped halfway.
    pub fn after(mut self, earlier: Outcome) -> Outcome {
        for (counts, before) in [
            (&mut self.issues, &earlier.issues),
            (&mut self.indexes, &earlier.indexes),
        ] {
            for (name, count) in before {
                *counts.entry(name.clone()).or_default() += count;
            }
        }
        for (day, codes) in earlier.filled {
            self.filled.entry(day).or_default().extend(codes);
        }
        self.recovered.extend(earlier.recovered);
        if self.days.is_empty() {
            self.indexes_behind = earlier.indexes_behind;
        }
        Outcome {
            base: earlier.base,
            version: self.version.or(earlier.version),
            days: [earlier.days, self.days].concat(),
            requests: earlier.requests + self.requests,
            joined: earlier.joined + self.joined,
            recomputed: earlier.recomputed || self.recomputed,
            ..self
        }
    }
}

pub(crate) type Result<T> = std::result::Result<T, Failure>;

impl Failure {
    /// Whether BaoStock may well answer other requests: this one it does not take, or it was not to be reached. Not
    /// where another program takes the login each time.
    pub(crate) fn is_of_one_request(&self) -> bool {
        let Failure::Source(error) = self else { return false };
        match error {
            wq_source::Error::TakenOver => false,
            error => error.again() != Again::Never || error.trouble() == Some(Trouble::BadRequest),
        }
    }
}

/// What an update did.
#[derive(Debug, Default)]
pub struct Outcome {
    /// The version it began with.
    pub base: u64,
    /// The last version it committed.
    pub version: Option<u64>,
    /// The days it added.
    pub days: Vec<i32>,
    /// The first closed trading day BaoStock has no row of yet, or too few.
    pub waiting: Option<i32>,
    /// How many stocks BaoStock has a row of on that day, and how many were listed; None where it has none.
    pub partly: Option<(usize, usize)>,
    /// The days' data_issues rows by kind.
    pub issues: BTreeMap<String, usize>,
    /// The index bars added, by index.
    pub indexes: BTreeMap<String, usize>,
    /// The indexes BaoStock has no bar of on the last of the days yet: the update of the next day asks for it again.
    pub indexes_behind: Vec<String>,
    /// How many stocks got the history the data owed them.
    pub joined: usize,
    /// The stocks whose rows came late and were filled in, by day.
    pub filled: BTreeMap<i32, Vec<String>>,
    /// The stocks BaoStock gave no whole answer of before and now gave days of.
    pub recovered: BTreeSet<String>,
    /// What kept such rows from being filled in: the next update tries again.
    pub unfilled: Option<Failure>,
    /// The derived fields were computed again, without a new day: the rules or the overrides file had changed.
    pub recomputed: bool,
    /// Why BaoStock's answers were not used; nothing was committed then.
    pub rejected: Option<String>,
    /// What kept the update, some days committed, from the days left or the new stocks' history: the next one goes on
    /// with them.
    pub unfinished: Option<Failure>,
    /// How many closed trading days were still to be added then.
    pub left: usize,
    /// The requests sent, logins included.
    pub requests: u64,
}

/// Bring root's data up to now (seconds since 1970). A session waits as watch says, whatever config does.
pub fn update(root: &Path, config: Config, now: i64, watch: Arc<dyn Watch>) -> Result<Outcome> {
    update_by(MOST_DAYS, root, config, now, watch)
}

/// An update that adds at most so many days a version.
pub fn update_by(most: usize, root: &Path, config: Config, now: i64, watch: Arc<dyn Watch>) -> Result<Outcome> {
    let store = Store::open(root)?;
    usable_overrides(root)?;
    if let Some(seam) = Seam::of(&store)? {
        seam.check()?;
    }
    let mut pace = Pace::new(Arc::clone(&watch));
    pace.at("update_calendar", 0.0, json!({}));
    let mut job = Update {
        root,
        now,
        most,
        downloads: Downloads::open(root, config, pace, &watch)?,
        basic: None,
        owed: merge::lacking(&store)?,
        outcome: Outcome {
            base: store.id(),
            ..Outcome::default()
        },
    };
    let done = job.run(store);
    let mut outcome = job.outcome;
    outcome.requests = job.downloads.source.requests();
    match done {
        Ok(()) => {}
        Err(failure) if outcome.version.is_some() => outcome.unfinished = Some(failure),
        Err(Failure::Rejected(problem)) => outcome.rejected = Some(problem),
        Err(failure) => return Err(failure),
    }
    let _ = check(root, now, &*watch); // the update is done whatever comes of it: the next one checks it then
    Ok(outcome)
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
    /// The most days a version adds.
    most: usize,
    downloads: Downloads,
    /// The stocks' names and dates, once asked for.
    basic: Option<Arc<Table>>,
    /// The stocks the data lacked days of before.
    owed: Vec<Lacking>,
    outcome: Outcome,
}

impl Update<'_> {
    fn run(&mut self, store: Store) -> Result<()> {
        let done = self.steps(store);
        if let Err(Failure::Rejected(_)) = done {
            self.downloads.source.discard();
        }
        done
    }

    fn steps(&mut self, store: Store) -> Result<()> {
        let due = self.due(&store)?;
        let before = late::watched(store.calendar()).to_vec();
        match due.is_empty() {
            true => drop(store),
            false => self.add(store, &due)?,
        }
        self.join()?;
        self.recompute()?;
        self.fill(&before);
        Ok(())
    }

    /// The closed trading days the data lacks, by the calendar BaoStock has now, which the data directory gets too.
    fn due(&mut self, store: &Store) -> Result<Vec<i32>> {
        let known = store.calendar();
        let last = known[known.len() - 1];
        let answer = self.downloads.fresh_rows(&calendar::query(last, self.now))?;
        let published = calendar::published(&answer)
            .ok_or_else(|| Failure::Rejected("BaoStock 给的交易日历是空的，或者格式不对；数据库没有改动".into()))?;
        let at = timestamp(self.now);
        let calendar = patiently(&*self.downloads.watch, || {
            TradingDays::publish(self.root, published.clone(), known, "baostock", &at)
        })?;
        let latest = calendar::latest(self.now);
        let after = calendar.after(last).iter().copied();
        Ok(after.take_while(|&day| day <= latest).collect())
    }

    /// The history of the stocks the data owes some days before their first bar, as a version of its own.
    fn join(&mut self) -> Result<()> {
        let store = Store::open(self.root)?;
        if merge::joining_since(store.doc()).is_none() {
            return Ok(());
        }
        let basic = self.basic()?;
        let begun = Histories::joining(&store, (Some(Table::clone(&basic)), PACKAGE_VERSION))?;
        let Some(mut histories) = begun else {
            return Ok(());
        };
        let days = store.calendar().to_vec();
        let stocks = histories.stocks().to_vec();
        let about = Days {
            stages: ["update_join", "update_factors"],
            days: &days,
            listed: &Listed::of(&basic),
            published: true,
        };
        let history = |job: &mut Downloads, stock: &Wanted| job.history(&stock.code, &whole(stock));
        self.downloads.pace.plan(&joining(stocks.len()));
        let mut came = self.downloads.histories(&stocks, &about, history, |_, _| {})?;
        let last = days[days.len() - 1];
        let factors = self
            .downloads
            .factors((&stocks, &mut came), &about, |_| last, history)?;
        let asked = enough(&stocks, &came, &about)?;
        for stock in stocks.iter().filter(|stock| factors.contains_key(&stock.code)) {
            self.go_on()?;
            histories.stock(&stock.code, &history(&mut self.downloads, stock)?)?;
        }
        self.go_on()?;
        self.downloads.pace.at("update_merge", 0.0, json!({}));
        let mut plan = histories.finish(&factors)?;
        plan.lacks(&merge::lacking_after(merge::lacking(&store)?, &asked, &days));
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
        self.downloads.pace.plan(&[MERGE, COMMIT]);
        self.downloads.pace.at("update_merge", 0.0, json!({}));
        let plan = merge::rederive(&store)?;
        drop(store);
        self.commit(plan)?;
        self.outcome.recomputed = true;
        Ok(())
    }

    fn commit(&mut self, plan: Plan) -> Result<()> {
        let Downloads { pace, watch, .. } = &mut self.downloads;
        let version = commit(self.root, plan, (pace, "update_commit"), watch)?;
        self.outcome.version = Some(version);
        Ok(())
    }

    /// The stocks' names and dates, asked for once an update.
    fn basic(&mut self) -> Result<Arc<Table>> {
        if self.basic.is_none() {
            self.basic = Some(Arc::new(self.downloads.fresh_rows(&Query::stock_basic())?));
        }
        Ok(self.basic.clone().unwrap_or_default())
    }

    fn go_on(&self) -> Result<()> {
        self.downloads.go_on()
    }
}

/// The stages after some days' rows: factor tables that take some seconds, the later days, then a join of some stocks.
fn rest(factors: f64, later: f64, joiners: usize) -> Vec<Expected> {
    let join = if joiners == 0 {
        0.0
    } else {
        joining(joiners).iter().map(|(_, seconds)| seconds).sum()
    };
    vec![
        ("update_factors", factors),
        ("update_indexes", INDEXES_SECONDS),
        MERGE,
        COMMIT,
        ("later", later),
        ("update_join", join),
    ]
}

/// The stages of a join of some stocks.
fn joining(stocks: usize) -> [Expected; 4] {
    let stocks = stocks as f64;
    [
        ("update_join", stocks * SECONDS_PER_STOCK),
        ("update_factors", stocks * FACTOR_SECONDS),
        MERGE,
        COMMIT,
    ]
}

pub(crate) fn part(done: usize, total: usize) -> f64 {
    done as f64 / total.max(1) as f64
}
