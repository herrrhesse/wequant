//! Years of history that come into a version some at a time, from the newest back: those before its first day
//! ([`backfill`](crate::backfill)) and those of more stocks ([`extend`](crate::extend)). Each piece is a version of its
//! own, so that a job cut short leaves what it added and goes on before it.
//!
//! In however many pieces they come, the version ends as a build of all the days makes it (merge::Histories). A stock
//! costs a request a piece, and its factor table one in all ([`factors`]).

mod factors;
mod size;

use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};
use wq_source::{Config, Query, Table};
use wq_store::Store;
use wq_store::date::{days_from_civil, iso, year_of};

use crate::downloads::Downloads;
use crate::merge::{self, HISTORY_FIELDS, Histories, Plan, Wanted};
use crate::stocks::{Days, Listed, enough};
use crate::update::pace::Pace;
use crate::update::source;
use crate::update::{self, Failure, Result, Watch, part};

use factors::Events;
pub use size::{Size, TRADING_DAYS, ahead};

/// The years of one piece. Fewer would cost more requests, more would hold more of them in memory.
pub const YEARS: i32 = 5;

/// A piece that was added.
#[derive(Clone, Debug, PartialEq)]
pub struct Added {
    pub version: u64,
    pub name: String,
    /// The first trading day it brought and the last.
    pub first: i32,
    pub last: i32,
    /// How many it brought; 0 where none of its stocks has a row.
    pub days: usize,
    /// The stocks of the version, and those of them the one before did not have.
    pub stocks: usize,
    pub new: usize,
    /// The requests sent since the piece before, logins included.
    pub requests: u64,
}

/// The first day of the piece that ends on a day: the first of January some years before.
pub(crate) fn first_of(last: i32) -> i32 {
    days_from_civil(year_of(last) - YEARS + 1, 1, 1)
}

/// The years a piece of the days is of, for its stages.
pub(crate) fn years_of(days: &[i32]) -> Value {
    json!({"first_year": year_of(days[0]), "last_year": year_of(days[days.len() - 1])})
}

pub(crate) struct Pieces<'a> {
    pub root: &'a Path,
    pub now: i64,
    /// The stocks' names and dates.
    pub basic: Arc<Table>,
    pub downloads: Downloads,
    events: Events,
    /// Those sent for the pieces that are there.
    requests: u64,
}

impl Pieces<'_> {
    /// Logs in, for root's version, now being in seconds since 1970.
    pub fn begin(root: &Path, config: Config, now: i64, watch: Arc<dyn Watch>) -> Result<Pieces<'_>> {
        update::usable_overrides(root)?;
        let mut pace = Pace::new(Arc::clone(&watch));
        pace.at("build_calendar", 0.0, json!({}));
        let mut downloads = Downloads::open(root, config, pace, &watch)?;
        downloads.settled = true;
        Ok(Pieces {
            root,
            now,
            basic: Arc::default(),
            downloads,
            events: Events::default(),
            requests: 0,
        })
    }

    /// Ask which stocks there are, whatever was answered before.
    pub fn know_stocks(&mut self) -> Result<()> {
        self.basic = Arc::new(self.downloads.fresh_rows(&Query::stock_basic())?);
        Ok(())
    }

    /// Download what the stocks asked for need, on some of the days before store's version and on its own, and merge
    /// it into that one, as the merge begun for them does. What keeps that from being a version comes apart from what
    /// keeps the answers from coming.
    pub fn plan<'s>(
        &mut self,
        (store, before): (&'s Store, &[i32]),
        wanted: &[Wanted],
        begin: impl FnOnce(&Self) -> Result<Histories<'s>>,
    ) -> Result<merge::Result<Plan>> {
        let days = [before, store.calendar()].concat();
        let basic = Arc::clone(&self.basic);
        let listed = Listed::of(&basic);
        let about = Days {
            stages: ["build_stocks", "build_factors"],
            days: &days,
            listed: &listed,
            published: true,
        };
        let history = |job: &mut Downloads, stock: &Wanted| history(job, &listed, stock);
        let mut came = self.downloads.histories(wanted, &about, history, |_, _| {})?;
        let as_of = self.factors_as_of(wanted, &came, store.calendar())?;
        let factors = self
            .downloads
            .factors((wanted, &mut came), &about, |code| as_of[code], history)?;
        let asked = enough(wanted, &came, &about)?;
        let mut histories = begin(self)?;
        self.downloads.pace.costs(true);
        let with_rows: Vec<&Wanted> = wanted
            .iter()
            .filter(|stock| factors.contains_key(&stock.code))
            .collect();
        for (done, stock) in with_rows.iter().enumerate() {
            self.downloads.go_on()?;
            let part = part(done, with_rows.len());
            self.downloads.pace.at("build_merge", part, json!({}));
            histories.stock(&stock.code, &history(&mut self.downloads, stock)?)?;
        }
        let lacking = merge::lacking_after(merge::lacking(store)?, &asked, &days);
        Ok(histories.finish(&factors).map(|mut plan| {
            plan.lacks(&lacking);
            plan
        }))
    }

    /// Write a plan's version; its number.
    pub fn commit(&mut self, plan: Plan) -> Result<u64> {
        self.downloads.go_on()?;
        update::commit(
            self.root,
            plan,
            (&mut self.downloads.pace, "build_commit"),
            &self.downloads.watch,
        )
    }

    /// What a version brought that is there now: days from first to last, to one of so many stocks.
    pub fn added(&mut self, version: u64, (first, last, days): (i32, i32, usize), before: usize) -> Result<Added> {
        let store = Store::open(self.root)?;
        let sent = self.downloads.source.requests();
        let requests = sent - std::mem::replace(&mut self.requests, sent);
        Ok(Added {
            version,
            name: store.doc().name.clone(),
            first,
            last,
            days,
            stocks: store.codes().len(),
            new: store.codes().len() - before,
            requests,
        })
    }

    /// Check the version now, so that none who comes next has to wait for it.
    pub fn check(&self) {
        let _ = update::check(self.root, self.now, &*self.downloads.watch); // whoever comes next checks it then
    }

    /// What was begun for a piece, whose answers are asked for again the next time where one is of no use: not the
    /// stocks' own, which are refused one by one.
    pub fn begun<T>(&mut self, begin: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.downloads.source.trust();
        let begun = begin(self);
        if let Err(Failure::Rejected(_)) = begun {
            self.downloads.source.discard();
        }
        begun
    }
}

/// A stock's days. One the version does not have is asked for up to its last day; where an update has moved that since,
/// for the days from there on alone.
fn history(job: &mut Downloads, listed: &Listed, stock: &Wanted) -> Result<Table> {
    let (code, last) = (&stock.code, stock.last);
    let of = |first: i32, last: i32| source::bars(code, &HISTORY_FIELDS, &iso(first), &iso(last));
    let until = job.source.asked_until(&of(stock.first, last)).unwrap_or(last);
    let mut rows = job.history(code, &of(stock.first, until))?;
    if until < last && !listed.is_gone(code, until) {
        let since = job.history(code, &of(until + 1, last))?;
        match rows.is_empty() {
            true => rows = since,
            false => rows.rows.extend(since.rows),
        }
    }
    Ok(rows)
}
