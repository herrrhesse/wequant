//! Merges of whole histories, one stock's at a time so that no more than one is held as text: the first version of an
//! empty data directory, the years before a version's first day, a wider data scope, and the days before a new index
//! member's first bar (wequant.data.build: build, backfill, extend and join).
//!
//! In however many merges the days come, the version holds what one build of all of them holds: each merge fetches what
//! the data scope then owes and the version lacks (scope::owed). wequant picks the stocks of each segment on their own
//! instead, and so leaves years out of those that leave an index.
//!
//! Every stock with a row brings its whole factor table. wequant reads it only for stocks the data has no factors of,
//! and so loses the events of the days added to the others.

mod again;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::path::Path;

use serde_json::json;
use wq_source::Table;
use wq_store::Store;
use wq_store::date::{iso, parse_iso, year_of};
use wq_store::fields::{NA_I32, PRECLOSE_SOURCED};
use wq_store::roles::Issue;
use wq_store::scope::{DataScope, Layer, Scope, reach, widen};
use wq_store::version::Reason;

use crate::derive::overrides::Loaded;

use super::error::{Result, Stop};
use super::factors::{Around, Published};
use super::grid::{Grids, Onto, Pieces, Place};
use super::late::SUSPENDED;
use super::members::Span;
use super::own::first_bars;
use super::scope::{Wanted, due, owed};
use super::snapshot::Row;
use super::{
    Base, Merged, Plan, Written, before_first_bar, check_fields, clear_early, conclude, layers_of, lists, spans,
    stored_factors,
};
use super::{detect, factors, history, indexes, issues, joining, members, names, preclose, securities};

pub use again::Changes;

/// The raw answers over some days besides the stocks' histories and factors, as wq-source gives them.
#[derive(Debug, Clone, Default)]
pub struct HistoryInput {
    /// The BaoStock client version: the rows carry baostock@client.
    pub client: String,
    /// query_stock_basic: which stocks there are, their names, listing and delisting dates.
    pub stock_basic: Table,
    /// query_history_k_data_plus of each index over the days, by its code (000300.SH).
    pub index_bars: BTreeMap<String, Table>,
    /// Each index's member lists, by its code and the day each is as of ([`days_to_ask`](super::days_to_ask)): for
    /// earlier days, the version's first day too, whose list may date from before it.
    pub members: BTreeMap<String, BTreeMap<i32, Table>>,
}

enum Kind {
    First,
    Earlier,
    Joined,
    /// Rows the version lacks, and those alone.
    Filled,
    /// All rows of one stock, asked for again.
    Again,
    /// More stocks, of a scope the user gave this name.
    Widened(String),
}

/// A merge of histories under way: feed it the history of each of its stocks, then finish it into a plan.
pub struct Histories<'a> {
    kind: Kind,
    /// The version merged into; None for a first build.
    store: Option<&'a Store>,
    source: String,
    overrides: Loaded,
    /// The data scope's layers after the merge, those of new days to reach back to the first one delivered. None: they
    /// stay as they are.
    layers: Option<Vec<Layer>>,
    /// The trading days the merge is about, the first own ones, and after them the version's other days: a stock it
    /// does not have needs those too.
    days: Vec<i32>,
    own: usize,
    stocks: Vec<Wanted>,
    /// Of each stock the only days whose rows are put into the version; None: of all.
    only: Option<Vec<Vec<i32>>>,
    /// The cells put, by day and stock, where only is some.
    put: HashSet<(usize, usize)>,
    column: HashMap<String, usize>,
    stock_basic: Option<Table>,
    index_bars: BTreeMap<String, Table>,
    members: Vec<Span>,
    /// The version's issues that these days' member lists put into one of their own.
    gone: Vec<Issue>,
    /// The days some stock has a row for, and the stocks with a row.
    given: Vec<bool>,
    fed: Vec<bool>,
    /// What the rows hold: one column, each stock's days after those of the stock before it, from starts on. One block
    /// of memory, unlike a grid for each stock, goes back to the system when it is dropped.
    cells: Grids,
    starts: Vec<usize>,
    /// The cells, by day and stock, whose bar a rule dropped: their status row is no conflict.
    dropped: HashSet<(usize, usize)>,
    record: Vec<Issue>,
}

/// Where the merge's days and stocks are in the version: their rows and columns, None for those it does not get.
struct Places {
    rows: Vec<Option<usize>>,
    cols: Vec<Option<usize>>,
}

impl Places {
    /// The version's cell of one of the merge's.
    fn of(&self, (day, at): (usize, usize)) -> Option<(usize, usize)> {
        self.rows[day].zip(self.cols[at])
    }

    /// The version's rows from the first it has of some of the merge's days to the last.
    fn rows_of(&self, days: Range<usize>) -> Option<Range<usize>> {
        let mut rows = self.rows[days].iter().flatten().copied();
        let first = rows.next()?;
        Some(first..rows.next_back().unwrap_or(first) + 1)
    }
}

/// The stocks a first build of scope over days feeds, in its order, by the answers it begins with. A Stop when a
/// table's fields are not its query's.
pub fn first_stocks(scope: &Scope, days: &[i32], input: &HistoryInput) -> Result<Vec<String>> {
    check_fields(Some(&input.stock_basic), &input.index_bars, lists(&input.members))?;
    let (first, last) = (days[0], days[days.len() - 1]);
    let (spans, _) = members::from_lists(&input.members, days, &input.client);
    let layers = [Layer {
        scope: scope.clone(),
        since: first,
    }];
    let due = due(&layers, last, &input.stock_basic, &spans);
    let stocks = owed((&HashMap::new(), &due), |_| None, days, &input.stock_basic);
    Ok(stocks.into_iter().map(|stock| stock.code).collect())
}

impl Histories<'static> {
    /// The first version of root: the stocks scope picks over days, the trading days to look at. A Stop when there is
    /// no day, a table's fields are not its query's or root's overrides file cannot be used.
    pub fn first_build(root: &Path, scope: &Scope, days: &[i32], input: HistoryInput) -> Result<Histories<'static>> {
        let days = sorted(days)?;
        let since = days[0];
        let layers = vec![Layer {
            scope: scope.clone(),
            since,
        }];
        let new = Histories::new((Kind::First, None), root, &input.client, days)?;
        new.of_days(layers, input)
    }
}

impl<'a> Histories<'a> {
    /// Days before store's first, every trading day up to it, for its oldest layer. Stops as a first build does.
    pub fn earlier(store: &'a Store, days: &[i32], input: HistoryInput) -> Result<Histories<'a>> {
        let days = sorted(days)?;
        assert!(
            days.last() < store.calendar().first(),
            "days before the version's first"
        );
        let mut layers = layers_of(store)?;
        layers.last_mut().expect("a version has a layer").since = days[0];
        let new = Histories::new((Kind::Earlier, Some(store)), store.root(), &input.client, days)?;
        new.of_days(layers, input)
    }

    /// The stocks of added over the version's days from since on; name is what the user calls the scope. Stops when the
    /// version has no such day before those it holds added's stocks on, stock_basic's fields are not its query's or the
    /// overrides file cannot be used.
    pub fn widening(
        store: &'a Store,
        (added, name): (&Scope, &str),
        since: i32,
        (stock_basic, client): (Table, &str),
    ) -> Result<Histories<'a>> {
        check_fields(Some(&stock_basic), &BTreeMap::new(), std::iter::empty())?;
        let layers = layers_of(store)?;
        let until = reach(&layers, added).unwrap_or(i32::MAX);
        let lacking = |day: &&i32| (since..until).contains(*day);
        let days = sorted(&store.calendar().iter().filter(lacking).copied().collect::<Vec<_>>())?;
        let layers = widen(&layers, added, days[0]);
        let kind = (Kind::Widened(name.to_string()), Some(store));
        let mut new = Histories::new(kind, store.root(), client, days)?;
        new.owe(&layers, &members::stored(store)?, &stock_basic)?;
        new.layers = Some(layers);
        new.stock_basic = Some(stock_basic);
        Ok(new)
    }

    /// After updates that picked stocks the version did not have, new members for one: their days before their first
    /// bar. None when the version says that no stock lacks any ([`joining_since`](super::joining_since)). stock_basic,
    /// when there is one, spares the histories of stocks not listed then and names those the updates had no row of.
    ///
    /// Where no stock is left to feed, or none has a row, the merge is finished all the same: its version says so.
    pub fn joining(store: &'a Store, (stock_basic, client): (Option<Table>, &str)) -> Result<Option<Histories<'a>>> {
        let Some(since) = joining::joining_since(store.doc()) else {
            return Ok(None);
        };
        check_fields(stock_basic.as_ref(), &BTreeMap::new(), std::iter::empty())?;
        let days = store.calendar().to_vec();
        let mut new = Histories::new((Kind::Joined, Some(store)), store.root(), client, days)?;
        let (layers, spans) = (layers_of(store)?, members::stored(store)?);
        let listed = stock_basic.clone().unwrap_or_default();
        new.want((&layers, since), &layers, &spans, &listed)?;
        new.stock_basic = stock_basic;
        Ok(Some(new))
    }

    /// Days that stocks have no row of in the version, each in order: their rows go there once they are fed, and no
    /// other cell is touched, whatever BaoStock says of it now.
    pub fn filling(store: &'a Store, gaps: Vec<(String, Vec<i32>)>, basic: (Table, &str)) -> Result<Histories<'a>> {
        Histories::putting((Kind::Filled, store), gaps, basic)
    }

    /// Of some stocks the days whose rows go into the version, once they are fed.
    fn putting(
        (kind, store): (Kind, &'a Store),
        gaps: Vec<(String, Vec<i32>)>,
        (stock_basic, client): (Table, &str),
    ) -> Result<Histories<'a>> {
        check_fields(Some(&stock_basic), &BTreeMap::new(), std::iter::empty())?;
        let days = store.calendar().to_vec();
        let mut new = Histories::new((kind, Some(store)), store.root(), client, days)?;
        let wanted = |(code, days): &(String, Vec<i32>)| Wanted {
            code: code.clone(),
            first: days[0],
            last: days[days.len() - 1],
        };
        new.of(gaps.iter().map(wanted).collect());
        new.only = Some(gaps.into_iter().map(|(_, days)| days).collect());
        new.stock_basic = Some(stock_basic);
        Ok(new)
    }

    /// Without a stock yet; the version's days follow days, the merge's own.
    fn new(
        (kind, store): (Kind, Option<&'a Store>),
        root: &Path,
        client: &str,
        mut days: Vec<i32>,
    ) -> Result<Histories<'a>> {
        store.map_or(Ok(()), Store::check_sources)?;
        let own = days.len();
        let last = *days.last().expect("days to merge");
        days.extend(
            store
                .map_or(&[][..], Store::calendar)
                .iter()
                .copied()
                .filter(|&d| d > last),
        );
        Ok(Histories {
            kind,
            store,
            source: format!("baostock@{client}"),
            overrides: Loaded::read(root).map_err(|e| Stop::Overrides { problem: e.0 })?,
            layers: None,
            given: vec![false; days.len()],
            days,
            own,
            stocks: Vec::new(),
            only: None,
            put: HashSet::new(),
            column: HashMap::new(),
            stock_basic: None,
            index_bars: BTreeMap::new(),
            members: Vec::new(),
            gone: Vec::new(),
            fed: Vec::new(),
            cells: Grids::empty(0, 1),
            starts: Vec::new(),
            dropped: HashSet::new(),
            record: Vec::new(),
        })
    }

    /// With the other tables of its days, new to the version.
    fn of_days(mut self, layers: Vec<Layer>, input: HistoryInput) -> Result<Histories<'a>> {
        check_fields(Some(&input.stock_basic), &input.index_bars, lists(&input.members))?;
        let (own, later) = self.days.split_at(self.own);
        let issues = self.store.map(Store::issues).transpose()?.unwrap_or_default();
        let found = members::earlier(&input.members, own, (later, &issues), &self.source);
        (self.members, self.record, self.gone) = (found.spans, found.issues, found.gone);
        let mut spans = self.store.map(members::stored).transpose()?.unwrap_or_default();
        spans.extend(self.members.iter().cloned());
        self.owe(&layers, &spans, &input.stock_basic)?;
        self.layers = Some(layers);
        self.stock_basic = Some(input.stock_basic);
        self.index_bars = input.index_bars;
        Ok(self)
    }

    /// Set the stocks to feed: those layers owe more of than the version's do.
    fn owe(&mut self, layers: &[Layer], spans: &[Span], basic: &Table) -> Result<()> {
        let held = self.store.map(layers_of).transpose()?.unwrap_or_default();
        self.want((&held, self.days[self.days.len() - 1]), layers, spans, basic)
    }

    /// Set the stocks to feed: those layers owe more of on the last day than the version's did on the day given.
    fn want(&mut self, (held, on): (&[Layer], i32), layers: &[Layer], spans: &[Span], basic: &Table) -> Result<()> {
        let last = self.days[self.days.len() - 1];
        let (before, now) = (due(held, on, basic, spans), due(layers, last, basic, spans));
        self.feed((&before, &now), basic)
    }

    /// Set the stocks to feed: those owed since an earlier day now than before.
    fn feed(&mut self, owe: (&HashMap<String, i32>, &HashMap<String, i32>), basic: &Table) -> Result<()> {
        let bars = self.store.map(first_bars).transpose()?.unwrap_or_default();
        self.of(owed(owe, |code| bars.get(code).copied(), &self.days, basic));
        Ok(())
    }

    /// Set the stocks to feed.
    fn of(&mut self, stocks: Vec<Wanted>) {
        self.stocks = stocks;
        self.column = self
            .stocks
            .iter()
            .enumerate()
            .map(|(at, s)| (s.code.clone(), at))
            .collect();
        self.fed = vec![false; self.stocks.len()];
        let mut cells = 0;
        for at in 0..self.stocks.len() {
            self.starts.push(cells);
            cells += self.window(at).len();
        }
        self.cells = Grids::empty(cells, 1);
    }

    /// The trading days the merge is about, in order.
    pub fn days(&self) -> &[i32] {
        &self.days[..self.own]
    }

    /// The stocks to feed and the days of each, in the order of BaoStock's codes.
    pub fn stocks(&self) -> &[Wanted] {
        &self.stocks
    }

    /// No stock has a row on the merge's days.
    pub fn is_empty(&self) -> bool {
        !self.given[..self.own].contains(&true)
    }

    /// One stock's history over its days; one left out counts as empty. A Stop when its fields are not the query's.
    pub fn stock(&mut self, code: &str, table: &Table) -> Result<()> {
        let at = *self.column.get(code).expect("a stock to feed");
        let (days, start) = (self.window(at), self.starts[at]);
        let from = days.start;
        let mut found = history::read(code, &self.days[days], table, &self.source)?;
        let puts = self.puts(at, from, &found.days);
        if let Some(puts) = &puts {
            let put: HashSet<String> = puts.iter().map(|&day| iso(self.days[day])).collect();
            found.issues.retain(|issue| put.contains(&issue.date));
        }
        self.record.extend(found.issues);
        let mut prior = None;
        for (row, r) in found.days {
            let is_put = puts.as_ref().is_none_or(|puts| puts.contains(&(from + row)));
            self.given[from + row] |= is_put;
            self.fed[at] |= is_put;
            let Some(r) = r else { continue };
            if r.dropped {
                self.dropped.insert((from + row, at));
            }
            if !is_put {
                prior = r.bar.map(|bar| (bar.volume, bar.amount)).or(prior);
                continue;
            }
            if let Some(status) = r.status {
                self.cells.put_status(start + row, 0, status);
            }
            let Some(bar) = &r.bar else { continue };
            self.cells.put_bar(start + row, 0, bar);
            let merged = detect::Merged {
                code,
                day: self.days[from + row],
                bar,
                status: r.status,
            };
            self.record.extend(detect::flag(&merged, prior, &self.source));
            prior = Some((bar.volume, bar.amount));
        }
        self.put.extend(puts.into_iter().flatten().map(|day| (day, at)));
        Ok(())
    }

    /// The days of a stock's rows that go into the version, where not all do: those asked for whose row is of use, a
    /// bar or a suspension. The first day of the rows is the merge's from-th.
    fn puts(&self, at: usize, from: usize, rows: &[(usize, Option<Row>)]) -> Option<BTreeSet<usize>> {
        let only = &self.only.as_ref()?[at];
        let is_of_use = |row: &Row| row.bar.is_some() || row.status.is_some_and(|s| s.tradestatus == SUSPENDED);
        let rows = rows.iter().filter(|(_, row)| row.as_ref().is_some_and(is_of_use));
        let days = rows.map(|(row, _)| from + row);
        Some(
            days.filter(|&day| only.binary_search(&self.days[day]).is_ok())
                .collect(),
        )
    }

    /// The days so far that get their row in the version, by stock: none before its first bar, where a suspension is
    /// recorded as an issue.
    pub fn filled(&self) -> Result<BTreeMap<String, Vec<i32>>> {
        let bars = self.store.map(first_bars).transpose()?.unwrap_or_default();
        let mut filled = BTreeMap::new();
        for (at, stock) in self.stocks.iter().enumerate() {
            let start = self.window(at).start;
            let is_bar = |day: &usize| self.cells.bar(self.starts[at] + day - start, 0);
            let put: Vec<usize> = self.runs(at).into_iter().flatten().collect();
            let new = put.iter().copied().find(is_bar).map(|day| self.days[day]);
            let Some(first) = new.into_iter().chain(bars.get(&stock.code).copied()).min() else {
                continue;
            };
            let days: Vec<i32> = put
                .iter()
                .map(|&day| self.days[day])
                .filter(|&day| day >= first)
                .collect();
            if !days.is_empty() {
                filled.insert(stock.code.clone(), days);
            }
        }
        Ok(filled)
    }

    /// The runs of a stock's days whose cells go into the version: its window, or what was put of it.
    fn runs(&self, at: usize) -> Vec<Range<usize>> {
        let window = self.window(at);
        if self.only.is_none() {
            return vec![window];
        }
        let mut runs: Vec<Range<usize>> = Vec::new();
        for day in window.filter(|&day| self.put.contains(&(day, at))) {
            match runs.last_mut() {
                Some(run) if run.end == day => run.end += 1,
                _ => runs.push(day..day + 1),
            }
        }
        runs
    }

    /// Where a stock's days are among the merge's.
    fn window(&self, at: usize) -> Range<usize> {
        let stock = &self.stocks[at];
        self.days.partition_point(|&d| d < stock.first)..self.days.partition_point(|&d| d <= stock.last)
    }

    /// The plan of the version with the histories in it, with the factor table of each stock that has a row (one
    /// missing is recorded, the stock's factors stay as they are, or 1.0). A Stop when no stock has a row on the
    /// merge's days, or none a bar in the version; a scope is widened and members join all the same, their stocks not
    /// having traded then.
    pub fn finish(mut self, factors: &BTreeMap<String, Table>) -> Result<Plan> {
        self.store.map_or(Ok(()), Store::check_sources)?; // the histories may have taken hours to come
        let (axis, adds_days) = (self.axis(), matches!(self.kind, Kind::First | Kind::Earlier));
        if axis.is_empty() || (self.is_empty() && adds_days) {
            return Err(Stop::NoBars.into());
        }
        let own = self.delivered().to_vec();
        let calendar = sorted(&[self.store.map_or(&[][..], Store::calendar), &own].concat())?;
        on_trading_days(&mut self.record, &calendar);
        let last = calendar[calendar.len() - 1];
        let column: HashMap<&str, usize> = axis.iter().enumerate().map(|(c, code)| (code.as_str(), c)).collect();
        let places = self.places(&calendar, &column);
        self.leave_out(&places);
        let codes: Vec<String> = self.with_rows().map(|at| self.stocks[at].code.clone()).collect();
        let ranges = self.ranges(&places, axis.len());
        let dropped = self.dropped.iter().filter_map(|&cell| places.of(cell)).collect();
        let mut grids = self.grids(&places, &calendar, axis.len())?;

        let source = self.source.clone();
        let spans = spans(&grids, &axis);
        let mut record = std::mem::take(&mut self.record);
        record.extend(clear_early(&mut grids, &axis, &calendar, &spans, &dropped, &source));
        let stored = self.store.map(Store::securities).transpose()?.unwrap_or_default();
        let (mut securities, removed) = securities::securities(stored, &axis, &spans, &calendar, &source);
        record.extend(removed);
        if let Some(basic) = self.stock_basic.as_ref().filter(|_| !codes.is_empty()) {
            record.extend(names::apply(&mut securities, &axis, basic, last, &source));
        }
        let bar_rows: Vec<Vec<usize>> = (0..axis.len()).map(|col| grids.bar_rows(col).collect()).collect();
        let around = Around {
            axis: &axis,
            spans: &spans,
            calendar: &calendar,
            bar_rows: &bar_rows,
            own: &HashMap::new(), // no history is of the user's own stocks
        };
        let published = Published {
            own: factors,
            daily: &BTreeMap::new(),
        };
        let stored = self.store.map(|store| stored_factors(store, axis.len())).transpose()?;
        let (factors, found) = factors::merge(&stored.unwrap_or_default(), published, &codes, &around, last, &source)?;
        record.extend(found);
        let (index_bars, found) = self.index_bars(&own)?;
        record.extend(found);
        let members = self.members(&own)?;

        let runs = self.with_rows().filter_map(|at| {
            let runs = self.runs(at).into_iter().filter_map(|run| places.rows_of(run));
            Some((places.cols[at]?, runs.collect()))
        });
        let after = renewed(&mut grids, &bar_rows, runs);
        let wanted = |row, col: usize| ranges[col].contains(&row) || after.contains(&(row, col));
        let listed = vec![Vec::new(); axis.len()];
        preclose::derive(&mut grids, &wanted, &bar_rows, &factors, &listed, &calendar);

        let given = self.given[..self.own].iter().filter(|given| **given).count();
        let reason = self.kind.reason(&own, (&codes, given), self.days());
        let mut about = (reason, self.meta(&own));
        let scope = self.scope(&own);
        let since = self.store.and_then(|store| joining::joining_since(store.doc()));
        if matches!(self.kind, Kind::Filled | Kind::Again) {
            joining::carry(&mut about.1, since);
        }
        if let Some(since) = since
            && let Some(layers) = &self.layers
        {
            let held = joining::Held {
                layers,
                members: &members,
                basic: self.stock_basic.as_ref(),
                axis: &axis,
                bar_rows: &bar_rows,
                calendar: &calendar,
            };
            joining::mark(&mut about.1, since, &held);
        }
        let mut base = self.store.map(Base::of).transpose()?.unwrap_or_else(Base::none);
        base.issues
            .retain(|i| !put_back(i, &grids, &calendar, &column) && !self.gone.contains(i) && !self.is_replaced(i));
        let written = Written {
            rows: &(0..calendar.len()).collect::<Vec<_>>(),
            ranges: Some(&ranges),
            dropped: &dropped,
        };
        drop(column);
        let merged = Merged {
            calendar,
            axis,
            securities,
            grids,
            factors,
            bar_rows,
            index_bars,
            members,
            overrides: self.overrides,
        };
        let mut plan = conclude(base, merged, record, written, Some(&source), about)?;
        plan.scope = scope;
        Ok(plan)
    }

    /// Where the merge's days and stocks are in the version.
    fn places(&self, calendar: &[i32], column: &HashMap<&str, usize>) -> Places {
        let stocks = self.stocks.iter();
        Places {
            rows: self.days.iter().map(|day| calendar.binary_search(day).ok()).collect(),
            cols: stocks.map(|s| column.get(s.code.as_str()).copied()).collect(),
        }
    }

    /// The version's rows each stock's history is about, by column; none for a stock without a row.
    fn ranges(&self, places: &Places, cols: usize) -> Vec<Range<usize>> {
        let mut ranges = vec![0..0; cols];
        for at in self.with_rows() {
            if let (Some(col), Some(rows)) = (places.cols[at], places.rows_of(self.window(at))) {
                ranges[col] = rows;
            }
        }
        ranges
    }

    /// The version's grids with the cells fed.
    fn grids(&mut self, places: &Places, calendar: &[i32], cols: usize) -> Result<Grids> {
        let mut stocks = Vec::new();
        for at in self.with_rows() {
            let (first, start) = (self.window(at).start, self.starts[at]);
            let Some(col) = places.cols[at] else { continue };
            stocks.extend(self.runs(at).into_iter().map(|days| Place {
                col,
                cells: start + days.start - first..start + days.end - first,
                days,
            }));
        }
        let pieces = Pieces {
            places: stocks,
            days: &places.rows,
            cells: std::mem::replace(&mut self.cells, Grids::empty(0, 1)),
        };
        let stored = self.store.map_or(&[][..], Store::calendar).iter();
        let rows: Vec<usize> = stored
            .map(|day| calendar.binary_search(day).expect("a day of both"))
            .collect();
        let onto = Onto {
            rows: &rows,
            calendar,
            cols,
        };
        Ok(Grids::with(self.store, onto, pieces)?)
    }

    /// The version's index bars with those of the days; the issues of the rows dropped.
    fn index_bars(&self, own: &[i32]) -> Result<(indexes::Bars, Vec<Issue>)> {
        let mut bars = self.store.map(indexes::stored).transpose()?.unwrap_or_default();
        let mut issues = Vec::new();
        for (index, table) in &self.index_bars {
            let (found, dropped) = indexes::bars(index, table, own, &self.source);
            bars.extend(found.into_iter().map(|(day, bar)| ((index.clone(), day), bar)));
            issues.extend(dropped);
        }
        Ok((bars, issues))
    }

    /// The version's index members with those the lists of the days give, own the ones with a row.
    fn members(&mut self, own: &[i32]) -> Result<Vec<Span>> {
        let new = std::mem::take(&mut self.members);
        let Some(store) = self.store else {
            return Ok(members::through(new, own[own.len() - 1]));
        };
        let stored = members::stored(store)?;
        if !matches!(self.kind, Kind::Earlier) {
            return Ok(stored);
        }
        let days = (own[own.len() - 1], store.calendar());
        Ok(members::with_earlier(stored, new, days, &store.issues()?))
    }

    /// Where the version's data came from, its days those with a row, of the ones asked for.
    fn meta(&self, own: &[i32]) -> serde_json::Value {
        let days = if own.is_empty() { self.days() } else { own };
        let (first, last) = (iso(days[0]), iso(days[days.len() - 1]));
        let mut meta = json!({ "kind": "baostock", "source": self.source, "first": first, "last": last });
        if let Some(store) = self.store {
            meta["base_version"] = store.id().into();
        }
        meta
    }

    /// The version's data scope, if the merge changes it.
    fn scope(&self, own: &[i32]) -> Option<DataScope> {
        let mut layers = self.layers.clone()?;
        if !matches!(self.kind, Kind::Widened(_)) {
            layers.last_mut()?.since = own[0];
        }
        let layers = layers.iter().map(|layer| layer.scope.layer(layer.since)).collect();
        Some(DataScope { layers })
    }

    /// The merge's days the version gets: from the first with a row to the last, or to the version's first day. One in
    /// between without a row is a trading day all the same, as an update takes it; those at the ends BaoStock may not
    /// have.
    fn delivered(&self) -> &[i32] {
        let given = &self.given[..self.own];
        let Some(first) = given.iter().position(|&given| given) else {
            return &[];
        };
        let last = match self.kind {
            Kind::Earlier => self.own - 1,
            _ => given.iter().rposition(|&given| given).unwrap_or(first),
        };
        &self.days[first..=last]
    }

    /// The stocks with a row, by their place among those to feed.
    fn with_rows(&self) -> impl Iterator<Item = usize> {
        (0..self.fed.len()).filter(|&at| self.fed[at])
    }

    /// Where a stock's cells are, those of the days of its window.
    fn cells_of(&self, at: usize) -> Range<usize> {
        self.starts[at]..self.starts[at] + self.window(at).len()
    }

    /// The version's code axis, then each new stock with a bar, by its first day and code.
    fn axis(&self) -> Vec<String> {
        let stored = self.store.map_or(&[][..], Store::codes);
        let known: HashSet<&str> = stored.iter().map(String::as_str).collect();
        let first_bar = |at| {
            self.window(at)
                .zip(self.cells_of(at))
                .find(|&(_, cell)| self.cells.bar(cell, 0))
        };
        let mut new: Vec<(usize, &str)> = self
            .with_rows()
            .filter(|&at| !known.contains(self.stocks[at].code.as_str()))
            .filter_map(|at| Some((first_bar(at)?.0, self.stocks[at].code.as_str())))
            .collect();
        new.sort_unstable();
        let new = new.into_iter().map(|(_, code)| code.to_string());
        stored.iter().cloned().chain(new).collect()
    }

    /// Record the status rows of the stocks that do not get on the axis: they have no bar at all.
    fn leave_out(&mut self, places: &Places) {
        let mut early = Vec::new();
        for at in self.with_rows().filter(|&at| places.cols[at].is_none()) {
            for (day, cell) in self.window(at).zip(self.cells_of(at)) {
                let dropped = self.dropped.contains(&(day, at));
                if let Some(status) = self.cells.status(cell, 0).filter(|_| !dropped) {
                    let (code, none) = (&self.stocks[at].code, issues::day(None));
                    early.push(before_first_bar(code, self.days[day], none, status, &self.source));
                }
            }
        }
        self.record.extend(early);
    }
}

impl Kind {
    /// Why the version is made, as wequant gives it: own are the merge's days from the first with a row to the last, of
    /// the ones asked for; these stocks have one, on so many days.
    fn reason(&self, own: &[i32], (codes, given): (&[String], usize), asked: &[i32]) -> Reason {
        let stocks = codes.len();
        let years = |days: &[i32]| (year_of(days[0]), year_of(days[days.len() - 1]));
        let (code, params) = match self {
            Kind::First => ("first_build", json!({ "days": own.len() })),
            Kind::Earlier => {
                let (first, last) = years(own);
                let params = json!({ "first_year": first, "last_year": last, "days": own.len() });
                ("history_backfill", params)
            }
            Kind::Joined => ("members_joined", json!({ "count": stocks })),
            Kind::Filled => ("late_rows", json!({ "count": stocks, "days": given })),
            Kind::Again => ("stock_again", json!({ "code": codes[0] })),
            Kind::Widened(name) => {
                let ((first, last), days) = (years(asked), if stocks == 0 { 0 } else { asked.len() });
                let params = json!({ "name": name, "first_year": first, "last_year": last, "days": days });
                ("scope_extend", params)
            }
        };
        Reason {
            code: code.into(),
            params,
        }
    }
}

/// The first bar after each run of merged rows, by column, where its preclose was derived or missing: cleared to be
/// derived again, now that the bar before it is known.
fn renewed(
    grids: &mut Grids,
    bar_rows: &[Vec<usize>],
    runs: impl Iterator<Item = (usize, Vec<Range<usize>>)>,
) -> HashSet<(usize, usize)> {
    let mut after = HashSet::new();
    for (col, run) in runs.flat_map(|(col, runs)| runs.into_iter().map(move |run| (col, run))) {
        let bars = &bar_rows[col];
        let at = bars.partition_point(|&row| row < run.end);
        let Some(&row) = bars.get(at).filter(|_| at > 0) else {
            continue;
        };
        if grids.preclose_source.get(row, col) != PRECLOSE_SOURCED {
            grids.preclose.set(row, col, NA_I32);
            after.insert((row, col));
        }
    }
    after
}

/// Whether issue says a status row went that is there again: its stock now has an earlier first bar.
fn put_back(issue: &Issue, grids: &Grids, calendar: &[i32], column: &HashMap<&str, usize>) -> bool {
    let cell = || {
        let row = calendar.binary_search(&parse_iso(&issue.date)?).ok()?;
        grids.status(row, *column.get(issue.code.as_str())?)
    };
    issue.kind == super::BEFORE_FIRST_BAR && cell().is_some()
}

/// The issues of bars, each on a trading day: a row dropped for its date or its code may be about a day no stock has a
/// row for. It goes to the last trading day before, else to the first; one per stock, day and kind stays, the first.
fn on_trading_days(record: &mut Vec<Issue>, calendar: &[i32]) {
    let calendar: Vec<String> = calendar.iter().map(|&day| iso(day)).collect();
    let mut seen = HashSet::new();
    record.retain_mut(|issue| {
        if issue.table != "bars" {
            return true;
        }
        let after = calendar.partition_point(|day| *day <= issue.date);
        issue.date.clone_from(&calendar[after.saturating_sub(1)]);
        seen.insert((issue.code.clone(), issue.date.clone(), issue.kind.clone()))
    });
}

/// The days in order, each once; a Stop when there is none.
fn sorted(days: &[i32]) -> std::result::Result<Vec<i32>, Stop> {
    super::days::check(&[], days)
}
