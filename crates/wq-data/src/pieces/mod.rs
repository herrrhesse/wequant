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
use crate::merge::{self, HISTORY_FIELDS, Histories, Plan, Wanted, to_baostock};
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
    pub basic: Table,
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
            basic: Table::default(),
            downloads,
            events: Events::default(),
            requests: 0,
        })
    }

    /// Ask which stocks there are, whatever was answered before.
    pub fn know_stocks(&mut self) -> Result<()> {
        self.basic = self.downloads.ask(|source| source.fresh(Query::stock_basic()))?;
        Ok(())
    }

    /// Download what the stocks asked for need and merge it into store's version, as the merge begun for them does.
    /// What keeps that from being a version comes apart from what keeps the answers from coming.
    pub fn plan<'s>(
        &mut self,
        store: &'s Store,
        wanted: &[Wanted],
        begin: impl FnOnce(&Self) -> Result<Histories<'s>>,
    ) -> Result<merge::Result<Plan>> {
        let with_rows = self.histories(wanted)?;
        let factors = self.factors(&with_rows, store.calendar())?;
        let histories = begin(self)?;
        Ok(self.fed(histories, &with_rows)?.finish(&factors))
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

    /// The merge, once it has the stocks' histories.
    fn fed<'s>(&mut self, mut histories: Histories<'s>, stocks: &[Wanted]) -> Result<Histories<'s>> {
        self.downloads.pace.costs(true);
        for (done, stock) in stocks.iter().enumerate() {
            self.downloads.go_on()?;
            let part = part(done, stocks.len());
            self.downloads.pace.at("build_merge", part, json!({}));
            histories.stock(&stock.code, &self.history(stock)?)?;
        }
        Ok(histories)
    }

    /// Download each stock's history; the stocks with a row.
    fn histories(&mut self, wanted: &[Wanted]) -> Result<Vec<Wanted>> {
        let mut with_rows = Vec::new();
        for (done, stock) in wanted.iter().enumerate() {
            self.downloads.at_stock(&stock.code, (done, wanted.len()))?;
            let sent = self.downloads.source.requests();
            let rows = self.history(stock)?;
            self.downloads.pace.costs(self.downloads.source.requests() > sent);
            if !rows.is_empty() {
                with_rows.push(stock.clone());
            }
        }
        Ok(with_rows)
    }

    /// A stock's days. One the version does not have is asked for up to its last day; where an update has moved that
    /// since, for the days from there on alone.
    fn history(&mut self, stock: &Wanted) -> Result<Table> {
        let (code, last) = (&stock.code, stock.last);
        let of = |first: i32, last: i32| source::bars(code, &HISTORY_FIELDS, &iso(first), &iso(last));
        let asked = self.downloads.source.asked_until(&of(stock.first, last));
        let until = asked.unwrap_or(last);
        let mut rows = self.downloads.history(code, of(stock.first, until))?;
        if until < last && !self.is_gone(code, until) {
            let since = self.downloads.history(code, of(until + 1, last))?;
            match rows.is_empty() {
                true => rows = since,
                false => rows.rows.extend(since.rows),
            }
        }
        Ok(rows)
    }

    /// Whether a stock was delisted by a day: it has no row after it.
    fn is_gone(&self, code: &str, day: i32) -> bool {
        let code = to_baostock(code);
        let row = self.basic.rows.iter().find(|row| row[0] == code);
        row.is_some_and(|row| !row[3].is_empty() && row[3] <= iso(day))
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
