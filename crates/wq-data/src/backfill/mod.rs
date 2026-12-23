//! The years before a version's first day (wequant.data.build.backfill), from the newest back: some years at a time,
//! each a version of its own, so that a backfill cut short leaves what it added and goes on before it.
//!
//! In however many pieces they come, the version ends as a build of all the days makes it (merge::Histories). A stock
//! costs a request a piece, and its factor table one in all ([`factors`]).

mod factors;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use serde_json::json;
use wq_source::protocol::PACKAGE_VERSION;
use wq_source::{Config, Query, Table};
use wq_store::date::{days_from_civil, iso, timestamp, year_of};
use wq_store::{Store, TradingDays};

use crate::downloads::{Downloads, FACTOR_SECONDS, INDEX_SECONDS, MERGE_SECONDS, history_seconds};
use crate::merge::{self, HISTORY_FIELDS, Histories, HistoryInput, MergeError, Plan, Stop, Wanted, to_baostock};
use crate::update::pace::{Expected, Pace};
use crate::update::source;
use crate::update::{self, Failure, Result, Watch, calendar, part, patiently};

use factors::Events;

/// The years of one piece. Fewer would cost more requests, more would hold more of them in memory.
pub const YEARS: i32 = 5;
/// A stock's days in a year, for how long a merge of them takes.
const TRADING_DAYS: usize = 243;

/// A piece that was added.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Added {
    pub version: u64,
    /// The first trading day it brought and the last.
    pub first: i32,
    pub last: i32,
    pub days: usize,
    /// The stocks of the version.
    pub stocks: usize,
    /// The requests sent since the piece before, logins included.
    pub requests: u64,
}

/// Add the trading days from since to root's first one, for its oldest layer, now being in seconds since 1970. added
/// hears of each piece once it is there: a failure after it leaves it.
pub fn backfill(
    root: &Path,
    config: Config,
    since: i32,
    now: i64,
    watch: Arc<dyn Watch>,
    added: impl FnMut(Added),
) -> Result<()> {
    let first = Store::open(root)?.calendar()[0];
    if first <= since {
        return Ok(());
    }
    update::usable_overrides(root)?;
    let mut pace = Pace::new(Arc::clone(&watch));
    pace.at("build_calendar", 0.0, json!({}));
    let mut downloads = Downloads::open(root, config, pace, &watch)?;
    downloads.settled = true;
    let mut job = Backfill {
        root,
        now,
        since,
        basic: Table::default(),
        events: Events::default(),
        requests: 0,
        downloads,
    };
    job.run(added)
}

struct Backfill<'a> {
    root: &'a Path,
    now: i64,
    since: i32,
    /// The stocks' names and dates.
    basic: Table,
    events: Events,
    /// Those sent for the pieces that are there.
    requests: u64,
    downloads: Downloads,
}

impl Backfill<'_> {
    fn run(&mut self, mut added: impl FnMut(Added)) -> Result<()> {
        let days = self.days()?;
        if days.is_empty() {
            return Ok(());
        }
        self.basic = self.downloads.ask(|source| source.fresh(Query::stock_basic()))?;
        let mut left = days.len(); // the days not looked at yet
        while let Some(&last) = days[..left].last() {
            let from = days.partition_point(|&day| day < first_of(last));
            let store = Store::open(self.root)?;
            let end = days.partition_point(|&day| day < store.calendar()[0]);
            left = from;
            // where BaoStock had no row of any stock, those days belong to the next piece: it reaches up to the version
            let Some(piece) = self.piece(store, &days[from..end], from)? else {
                continue;
            };
            added(piece);
            let _ = update::check(self.root, self.now, &*self.downloads.watch); // whoever comes next checks it then
        }
        Ok(())
    }

    /// The trading days to add. The data directory gets the calendar.
    fn days(&mut self) -> Result<Vec<i32>> {
        let known = Store::open(self.root)?.calendar().to_vec();
        let query = calendar::query(self.since, self.now);
        let answer = self.downloads.ask(|source| source.fresh(query.clone()))?;
        let published = calendar::published(&answer)
            .ok_or_else(|| Failure::Rejected("BaoStock 给的交易日历是空的，或者格式不对".into()))?;
        let at = timestamp(self.now);
        patiently(&*self.downloads.watch, || {
            TradingDays::publish(self.root, published.clone(), &known, "baostock", &at)
        })?;
        let wanted = |day: &i32| (self.since..known[0]).contains(day);
        Ok(published.days.into_iter().filter(wanted).collect())
    }

    /// The days, every one up to the version's first, as a version of their own; None where no stock has a row on
    /// them. So many days are left after them.
    fn piece(&mut self, store: Store, days: &[i32], left: usize) -> Result<Option<Added>> {
        let years = json!({"first_year": year_of(days[0]), "last_year": year_of(days[days.len() - 1])});
        self.downloads.pace.about(years);
        let (input, wanted) = self.begin(&store, days, left)?;
        let with_rows = self.histories(&wanted)?;
        let factors = self.factors(&with_rows, store.calendar())?;
        let histories = Histories::earlier(&store, days, input)?;
        let Some(plan) = self.merged(histories, &with_rows, &factors)? else {
            return Ok(None);
        };
        let held = store.calendar().len();
        drop(store);
        self.downloads.go_on()?;
        let pace = (&mut self.downloads.pace, "build_commit");
        let version = update::commit(self.root, plan, pace, &self.downloads.watch)?;
        self.added(version, held).map(Some)
    }

    /// What a merge of the days reads besides the stocks' own answers, and the stocks to ask for.
    fn begin(&mut self, store: &Store, days: &[i32], left: usize) -> Result<(HistoryInput, Vec<Wanted>)> {
        let mut size = Size {
            stocks: store.codes().len(),
            new: 0,
            days: days.len(),
            left,
            held: store.calendar().len(),
        };
        self.downloads.pace.plan(&size.expected());
        self.downloads.source.trust();
        let begun = self.input(days, store.calendar()[0]).and_then(|input| {
            let wanted = Histories::earlier(store, days, input.clone())?.stocks().to_vec();
            Ok((input, wanted))
        });
        if let Err(Failure::Rejected(_)) = begun {
            self.downloads.source.discard(); // the stocks' own answers are refused one by one
        }
        let (input, wanted) = begun?;
        size.stocks = wanted.len();
        size.new = wanted.iter().filter(|stock| stock.last > days[days.len() - 1]).count();
        self.downloads.pace.plan(&size.expected());
        Ok((input, wanted))
    }

    /// The stocks' histories merged; None where none has a row.
    fn merged(
        &mut self,
        mut histories: Histories,
        stocks: &[Wanted],
        factors: &BTreeMap<String, Table>,
    ) -> Result<Option<Plan>> {
        self.downloads.pace.costs(true);
        for (done, stock) in stocks.iter().enumerate() {
            self.downloads.go_on()?;
            let part = part(done, stocks.len());
            self.downloads.pace.at("build_merge", part, json!({}));
            histories.stock(&stock.code, &self.history(stock)?)?;
        }
        match histories.finish(factors) {
            Err(MergeError::Stop(Stop::NoBars)) => Ok(None),
            plan => Ok(Some(plan?)),
        }
    }

    /// What the version brought to one of so many days.
    fn added(&mut self, version: u64, held: usize) -> Result<Added> {
        let store = Store::open(self.root)?;
        let new = &store.calendar()[..store.calendar().len() - held];
        let sent = self.downloads.source.requests();
        let requests = sent - std::mem::replace(&mut self.requests, sent);
        Ok(Added {
            version,
            first: new[0],
            last: new[new.len() - 1],
            days: new.len(),
            stocks: store.codes().len(),
            requests,
        })
    }

    /// What a merge of the days reads besides the stocks' own answers; until is the version's first day.
    fn input(&mut self, days: &[i32], until: i32) -> Result<HistoryInput> {
        let mut input = HistoryInput {
            client: PACKAGE_VERSION.into(),
            stock_basic: self.basic.clone(),
            ..HistoryInput::default()
        };
        let asked = [merge::days_to_ask(None, days), vec![until]].concat();
        let range = (days[0], days[days.len() - 1]);
        self.downloads.indexes(range, &asked, &mut input)?;
        Ok(input)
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
        let of = |first: i32| source::bars(&stock.code, &HISTORY_FIELDS, &iso(first), &iso(stock.last));
        let whole = of(stock.first);
        let before = self
            .downloads
            .source
            .asked_until(&whole)
            .filter(|&day| day < stock.last);
        let Some((day, there)) = before.and_then(|day| Some((day, whole.until(&iso(day))?))) else {
            return self.downloads.history(&stock.code, whole);
        };
        let mut rows = self.downloads.history(&stock.code, there)?;
        if !self.is_gone(&stock.code, day) {
            let since = self.downloads.history(&stock.code, of(day + 1))?;
            rows = if rows.is_empty() {
                since
            } else {
                Table {
                    rows: [rows.rows, since.rows].concat(),
                    ..rows
                }
            };
        }
        Ok(rows)
    }

    /// Whether a stock was delisted by a day: it has no row after it.
    fn is_gone(&self, code: &str, day: i32) -> bool {
        let code = to_baostock(code);
        let row = self.basic.rows.iter().find(|row| row[0] == code);
        row.is_some_and(|row| !row[3].is_empty() && row[3] <= iso(day))
    }
}

/// The first day of the piece that ends on a day: the first of January some years before.
fn first_of(last: i32) -> i32 {
    days_from_civil(year_of(last) - YEARS + 1, 1, 1)
}

/// How much work a piece is.
struct Size {
    /// The stocks to ask for, and those of them that need a factor table.
    stocks: usize,
    new: usize,
    /// Its trading days, those left after it, and those of the version before it.
    days: usize,
    left: usize,
    held: usize,
}

impl Size {
    /// The stages ahead; the days left are taken to cost as much each as these.
    fn expected(&self) -> [Expected; 6] {
        let years = self.days.div_ceil(TRADING_DAYS) as u32;
        let stocks = self.stocks as f64 * history_seconds(years);
        let factors = self.new as f64 * FACTOR_SECONDS;
        let merge = (self.stocks * (self.days + self.held)) as f64 * MERGE_SECONDS;
        let left = self.left as f64 / self.days as f64;
        [
            ("build_indexes", INDEX_SECONDS),
            ("build_stocks", stocks),
            ("build_factors", factors),
            ("build_merge", merge),
            ("build_commit", merge),
            ("later", left * (INDEX_SECONDS + stocks + factors + 2.0 * merge)),
        ]
    }
}
