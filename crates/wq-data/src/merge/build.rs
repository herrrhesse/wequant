//! The first build: the first version of an empty data directory, from the history of each stock its scope picks
//! (wequant.data.build._segment with first=True). The histories are fed one at a time, so that no more than one is
//! held as text; the calendar is the days one of them has a row for.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use serde_json::json;
use wq_source::Table;
use wq_store::date::iso;
use wq_store::roles::Issue;
use wq_store::scope::{DataScope, Scope};
use wq_store::version::Reason;

use crate::derive::overrides::Loaded;

use super::error::{Result, Stop};
use super::factors::{Around, Published};
use super::grid::Grids;
use super::members::Span;
use super::scope::needed;
use super::{Base, Merged, Plan, check_fields, clear_early, conclude, detect, factors, history, indexes};
use super::{members, names, preclose, securities, spans};

/// The raw answers a first build reads besides its stocks' histories and factors, as wq-source gives them.
#[derive(Debug, Clone, Default)]
pub struct BuildInput {
    /// The BaoStock client version: the build's rows carry baostock@client.
    pub client: String,
    /// query_stock_basic: which stocks there are, their names, listing and delisting dates.
    pub stock_basic: Table,
    /// query_history_k_data_plus of each index over the days, by its code (000300.SH).
    pub index_bars: BTreeMap<String, Table>,
    /// Each index's member lists, by its code and the day each list was asked for.
    pub members: BTreeMap<String, BTreeMap<i32, Table>>,
}

/// The stocks a build of scope over days reads the history of, in the order of BaoStock's codes; a Stop when there is
/// no day or a table's fields are not its query's.
pub fn stocks(scope: &Scope, days: &[i32], input: &BuildInput) -> Result<Vec<String>> {
    let days = sorted(days)?;
    check(input)?;
    let (spans, _) = members::from_lists(&input.members, &days, "");
    Ok(needed(scope, window(&days), &input.stock_basic, &spans))
}

/// A first build under way: feed it the history of each of its stocks, then finish it into a plan.
pub struct Build {
    source: String,
    overrides: Loaded,
    scope: Scope,
    days: Vec<i32>,
    stocks: Vec<String>,
    column: HashMap<String, usize>,
    input: BuildInput,
    members: Vec<Span>,
    /// One row per day and one column per stock, whether the version will have them or not.
    grids: Grids,
    /// The days and the stocks BaoStock gave a row for.
    days_given: Vec<bool>,
    stocks_given: Vec<bool>,
    /// Cells whose bar a rule dropped: their status row is no conflict.
    dropped: HashSet<(usize, usize)>,
    record: Vec<Issue>,
}

impl Build {
    /// A build in root of the stocks scope picks over days, the trading days to look at; a Stop when there is none, a
    /// table's fields are not its query's or root's overrides file cannot be used.
    pub fn begin(root: &Path, scope: &Scope, days: &[i32], input: BuildInput) -> Result<Build> {
        let overrides = Loaded::read(root).map_err(|e| Stop::Overrides { problem: e.0 })?;
        let days = sorted(days)?;
        check(&input)?;
        let source = format!("baostock@{}", input.client);
        let (members, record) = members::from_lists(&input.members, &days, &source);
        let stocks = needed(scope, window(&days), &input.stock_basic, &members);
        Ok(Build {
            source,
            overrides,
            scope: scope.clone(),
            column: stocks.iter().enumerate().map(|(c, code)| (code.clone(), c)).collect(),
            grids: Grids::empty(days.len(), stocks.len()),
            days_given: vec![false; days.len()],
            stocks_given: vec![false; stocks.len()],
            days,
            stocks,
            input,
            members,
            dropped: HashSet::new(),
            record,
        })
    }

    /// The stocks to feed, in the order of BaoStock's codes.
    pub fn stocks(&self) -> &[String] {
        &self.stocks
    }

    /// One stock's history over the days; one left out counts as empty. A Stop when its fields are not the query's.
    pub fn stock(&mut self, code: &str, table: &Table) -> Result<()> {
        let col = *self.column.get(code).expect("a stock of the build");
        let found = history::read(code, &self.days, table, &self.source)?;
        self.record.extend(found.issues);
        let mut prior = None;
        for (row, r) in found.days {
            (self.days_given[row], self.stocks_given[col]) = (true, true);
            let Some(r) = r else { continue };
            if r.dropped {
                self.dropped.insert((row, col));
            }
            if let Some(status) = r.status {
                self.grids.put_status(row, col, status);
            }
            let Some(bar) = &r.bar else { continue };
            self.grids.put_bar(row, col, bar);
            let merged = detect::Merged {
                code,
                day: self.days[row],
                bar,
                status: r.status,
            };
            self.record.extend(detect::flag(&merged, prior, &self.source));
            prior = Some((bar.volume, bar.amount));
        }
        Ok(())
    }

    /// The plan of the first version, with the factor table of each stock that has a row (one missing is recorded, the
    /// stock's factors then 1.0); a Stop when no stock has a bar.
    pub fn finish(mut self, factors: &BTreeMap<String, Table>) -> Result<Plan> {
        let found = spans(&self.grids, &self.stocks);
        if found.iter().all(Option::is_none) {
            return Err(Stop::NoBars.into());
        }
        let source = self.source;
        let early = clear_early(
            &mut self.grids,
            &self.stocks,
            &self.days,
            &found,
            &self.dropped,
            &source,
        );
        self.record.extend(early);
        let rows: Vec<usize> = (0..self.days.len()).filter(|&row| self.days_given[row]).collect();
        let calendar: Vec<i32> = rows.iter().map(|&row| self.days[row]).collect();
        on_trading_days(&mut self.record, &calendar);
        // The axis as every merge makes it: the stocks with a bar, by their first day and code.
        let mut cols: Vec<usize> = (0..self.stocks.len()).filter(|&col| found[col].is_some()).collect();
        let first = |col: usize| found[col].map(|(first, _)| first);
        cols.sort_by(|&a, &b| (first(a), &self.stocks[a]).cmp(&(first(b), &self.stocks[b])));
        let axis: Vec<String> = cols.iter().map(|&col| self.stocks[col].clone()).collect();
        let mut grids = self.grids.picked(&rows, &cols);
        let place: HashMap<usize, usize> = cols.iter().enumerate().map(|(at, &col)| (col, at)).collect();
        let dropped = self
            .dropped
            .iter()
            .filter_map(|(row, col)| Some((rows.binary_search(row).ok()?, *place.get(col)?)))
            .collect();

        let last_day = *calendar.last().expect("a day with a bar");
        let spans = spans(&grids, &axis);
        let (mut securities, _) = securities::securities(&[], &axis, &spans, &calendar, &source);
        let bar_rows: Vec<Vec<usize>> = (0..axis.len()).map(|col| grids.bar_rows(col).collect()).collect();
        let around = Around {
            axis: &axis,
            spans: &spans,
            calendar: &calendar,
            bar_rows: &bar_rows,
        };
        let published = Published {
            own: factors,
            daily: &BTreeMap::new(),
        };
        let given = self.stocks.iter().zip(&self.stocks_given);
        let factor_codes: Vec<String> = given
            .filter(|(_, given)| **given)
            .map(|(code, _)| code.clone())
            .collect();
        let (factors, issues) = factors::merge(&Vec::new(), published, &factor_codes, &around, last_day, &source)?;
        self.record.extend(issues);
        self.record.extend(names::apply(
            &mut securities,
            &axis,
            &self.input.stock_basic,
            last_day,
            &source,
        ));
        let mut index_bars = indexes::Bars::new();
        for (index, table) in &self.input.index_bars {
            let (bars, issues) = indexes::bars(index, table, &calendar, &source);
            index_bars.extend(bars.into_iter().map(|(day, bar)| ((index.clone(), day), bar)));
            self.record.extend(issues);
        }
        let listed = vec![Vec::new(); axis.len()];
        preclose::derive(&mut grids, &|_, _| true, &bar_rows, &factors, &listed, &calendar);

        let every: Vec<usize> = (0..calendar.len()).collect();
        let first_day = calendar[0];
        let reason = Reason {
            code: "first_build".into(),
            params: json!({ "days": calendar.len() }),
        };
        let meta = json!({ "kind": "baostock", "source": source, "first": iso(first_day), "last": iso(last_day) });
        let merged = Merged {
            calendar,
            axis,
            securities,
            grids,
            factors,
            bar_rows,
            index_bars,
            members: members::through(self.members, last_day),
            overrides: self.overrides,
        };
        let mut plan = conclude(
            Base::none(),
            merged,
            self.record,
            (&every, &dropped),
            Some(&source),
            (reason, meta),
        )?;
        plan.scope = Some(DataScope {
            layers: vec![self.scope.layer(first_day)],
        });
        Ok(plan)
    }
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

fn check(input: &BuildInput) -> std::result::Result<(), Stop> {
    let lists = input.members.iter();
    let lists = lists.flat_map(|(index, asked)| asked.values().map(|list| (index.as_str(), list)));
    check_fields(Some(&input.stock_basic), &input.index_bars, lists)
}

/// The days in order, each once.
fn sorted(days: &[i32]) -> std::result::Result<Vec<i32>, Stop> {
    let mut days = days.to_vec();
    days.sort_unstable();
    days.dedup();
    if days.is_empty() { Err(Stop::NoDays) } else { Ok(days) }
}

fn window(days: &[i32]) -> (i32, i32) {
    (days[0], days[days.len() - 1])
}
