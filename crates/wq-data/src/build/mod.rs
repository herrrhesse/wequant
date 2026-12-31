//! The first build (wequant.data.build): the last years of the stocks a scope picks, from BaoStock into a data
//! directory without any data, as its first version; then the days since, as an update adds them.
//!
//! Each stock costs one request for its days and one for its factors, so a build takes hours. Every answer is kept, and
//! build.json says which days they are of: one cut short anywhere goes on where it was, and makes the version it would
//! have made. Its last day is one that every stock has its row of before the first is asked for: a stock asked for
//! before BaoStock published a day, and never again, would lack that day for good.

mod left;
mod plan;

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use wq_source::protocol::PACKAGE_VERSION;
use wq_source::{Config, Query, RawCache};
use wq_store::date::timestamp;
use wq_store::scope::Scope;
use wq_store::version::VersionDoc;
use wq_store::{BuildPlan, Error, TradingDays, Unfinished, finish_first};

use crate::downloads::{Downloads, MERGE_SECONDS};
use crate::merge::{self, Histories, HistoryInput, MergeError, Stop, Wanted, is_beijing};
use crate::stocks::{Days, Listed, enough, whole};
use crate::update::pace::{Expected, Pace};
use crate::update::{self, Failure, Result, Step, Watch, calendar, part, patiently};

pub use crate::downloads::{FACTOR_SECONDS, INDEX_SECONDS, history_seconds};
pub use left::{Left, left};
pub use plan::Restarted;

/// The calendar, and the last day's rows of every stock.
const CALENDAR_SECONDS: f64 = 60.0;
/// The days since the build's last one: often one or two.
const UPDATE_SECONDS: f64 = 90.0;
/// The last days BaoStock may be late with, or have in part. None of so many published is no delay.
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
        let mut job = Build {
            root,
            now: clock(),
            plan,
            downloads: Downloads::open(root, config.clone(), pace, &watch)?,
        };
        let done = job.run();
        outcome.requests = job.downloads.source.requests();
        pace = job.downloads.pace;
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

/// Who hears the update that follows a build: its share of the whole comes after the build's. It is not waited for: the
/// data is there, and the next update brings the days as well.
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

    fn is_patient(&self) -> bool {
        false
    }

    fn failed(&self, error: &wq_source::Error, again: Option<Duration>) {
        self.watch.failed(error, again);
    }

    fn answered(&self) {
        self.watch.answered();
    }

    fn note(&self, line: &str) {
        self.watch.note(line);
    }

    fn commit(&self) -> Option<Box<dyn std::any::Any>> {
        self.watch.commit()
    }
}

struct Build<'a> {
    root: &'a Path,
    now: i64,
    plan: BuildPlan,
    downloads: Downloads,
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
    stocks: Vec<Wanted>,
}

impl Build<'_> {
    fn run(&mut self) -> Result<Made> {
        let begun = self.begin();
        if let Err(Failure::Rejected(_)) = begun {
            self.downloads.source.discard(); // the stocks' own answers are refused one by one
        }
        let Some(Begun { days, input, stocks }) = begun? else {
            return Ok(Made::NoDays);
        };
        let basic = input.stock_basic.clone();
        let about = Days {
            stages: ["build_stocks", "build_factors"],
            days: &days,
            listed: &Listed::of(&basic),
            published: true,
        };
        let history = |job: &mut Downloads, stock: &Wanted| job.history(&stock.code, &whole(stock));
        let mut came = self.downloads.histories(&stocks, &about, history, |_, _| {})?;
        let last = self.plan.last;
        let factors = self
            .downloads
            .factors((&stocks, &mut came), &about, |_| last, history)?;
        let asked = enough(&stocks, &came, &about)?;
        self.downloads.go_on()?;
        self.downloads.pace.at("build_merge", 0.0, json!({}));
        let mut histories = Histories::first_build(self.root, &self.plan.scope, &days, input)?;
        self.downloads.pace.costs(true);
        let with_rows: Vec<&Wanted> = stocks
            .iter()
            .filter(|stock| factors.contains_key(&stock.code))
            .collect();
        for (done, stock) in with_rows.iter().enumerate() {
            self.downloads.go_on()?;
            let part = part(done, with_rows.len());
            self.downloads.pace.at("build_merge", part, json!({}));
            histories.stock(&stock.code, &history(&mut self.downloads, stock)?)?;
        }
        let mut plan = match histories.finish(&factors) {
            Err(MergeError::Stop(Stop::NoBars)) => return Ok(Made::NoBars),
            plan => plan?,
        };
        plan.note("years", self.plan.years.into());
        plan.lacks(&merge::lacking_after(Vec::new(), &asked, &days));
        self.downloads.go_on()?;
        let version = update::commit(
            self.root,
            plan,
            (&mut self.downloads.pace, "build_commit"),
            &self.downloads.watch,
        )?;
        Ok(Made::Version(version))
    }

    /// None where BaoStock has none of the days.
    fn begin(&mut self) -> Result<Option<Begun>> {
        self.downloads.pace.plan(&self.expected(guess(&self.plan.scope)));
        let stock_basic = self.downloads.fresh_rows(&Query::stock_basic())?;
        let days = self.days(&Listed::of(&stock_basic))?;
        if days.is_empty() {
            return Ok(None);
        }
        let mut input = HistoryInput {
            client: PACKAGE_VERSION.into(),
            stock_basic,
            ..HistoryInput::default()
        };
        let (first, last) = (self.plan.first, self.plan.last);
        let asked = merge::days_to_ask(None, &days);
        self.downloads.indexes((first, last), (&days, &asked), &mut input)?;
        let stocks = merge::first_stocks(&self.plan.scope, &days, &input)?;
        let stocks: Vec<Wanted> = stocks.into_iter().map(|code| Wanted { code, first, last }).collect();
        self.downloads.pace.plan(&self.expected(stocks.len()));
        Ok(Some(Begun { days, input, stocks }))
    }

    /// The stages ahead, of so many stocks.
    fn expected(&self, stocks: usize) -> [Expected; 7] {
        let (stocks, days) = (stocks as f64, f64::from(self.plan.years) * 243.0);
        [
            ("build_calendar", CALENDAR_SECONDS),
            ("build_indexes", INDEX_SECONDS),
            ("build_stocks", stocks * history_seconds(self.plan.years.into())),
            ("build_factors", stocks * FACTOR_SECONDS),
            ("build_merge", stocks * days * MERGE_SECONDS),
            ("build_commit", stocks * days * MERGE_SECONDS),
            ("update", UPDATE_SECONDS),
        ]
    }

    /// The trading days of the plan, up to the last one BaoStock has every stock's row of; none where it has none of
    /// the last ones. The data directory gets the calendar, and the plan that day: what is downloaded is of it.
    fn days(&mut self, listed: &Listed) -> Result<Vec<i32>> {
        let answer = self.downloads.fresh_rows(&calendar::query(self.plan.first, self.now))?;
        let published = calendar::published(&answer)
            .ok_or_else(|| Failure::Rejected("BaoStock 给的交易日历是空的，或者格式不对".into()))?;
        let at = timestamp(self.now);
        patiently(&*self.downloads.watch, || {
            TradingDays::publish(self.root, published.clone(), &[], "baostock", &at)
        })?;
        let mut days = plan::days(&self.plan, &published.days);
        for _ in 0..LATE_DAYS {
            let Some(&last) = days.last() else { break };
            if last != self.plan.last {
                self.plan.last = last;
                patiently(&*self.downloads.watch, || self.plan.write(self.root))?;
            }
            if self.is_published(last, listed)? {
                return Ok(days);
            }
            days.pop();
        }
        Ok(Vec::new())
    }

    /// Whether BaoStock has the rows of a day's stocks.
    fn is_published(&mut self, day: i32, listed: &Listed) -> Result<bool> {
        self.downloads.go_on()?;
        let (rows, is_whole) = self.downloads.snapshot(day, listed.count(day), &mut |_, _| {})?;
        if is_whole {
            merge::Day::read(day, &rows, PACKAGE_VERSION).map_err(MergeError::Stop)?;
        }
        Ok(is_whole)
    }
}

/// About how many stocks a scope picks, before BaoStock says so.
fn guess(scope: &Scope) -> usize {
    match scope.all {
        true => 5_400,
        false => 600 * scope.indexes.len() + scope.stocks.len(),
    }
}
