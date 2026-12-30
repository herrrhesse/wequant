//! One stock asked for again: the rows BaoStock gives now take the place of the version's. A day it gives none of keeps
//! its row, and the stock its factors where today's table lacks an event that the stock's bars show.

use std::collections::BTreeSet;

use wq_source::Table;
use wq_store::date::parse_iso;
use wq_store::fields::{NA_I32, PRECLOSE_SOURCED};
use wq_store::roles::Issue;
use wq_store::{GridElement, Store};

use super::super::factors::{Loss, Traded, loss};
use super::super::grid::Cells;
use super::super::{Plan, days_with_rows, stored_factors};
use super::{Histories, Kind, Result, Wanted};

impl<'a> Histories<'a> {
    /// All days of one of the version's stocks: each row fed goes in, whatever the version has there.
    pub fn again(store: &'a Store, stock: Wanted, basic: (Table, &str)) -> Result<Histories<'a>> {
        let mut days = store.calendar().to_vec();
        days.retain(|day| (stock.first..=stock.last).contains(day));
        Histories::putting((Kind::Again, store), vec![(stock.code, days)], basic)
    }

    /// The stock's days that keep the version's row: what was fed has none of use.
    pub fn kept(&self) -> Result<Vec<i32>> {
        let is_put = |day: &i32| self.days.binary_search(day).is_ok_and(|at| self.put.contains(&(at, 0)));
        let mut days = days_with_rows(self.version(), &self.stocks[0].code)?;
        days.retain(|day| !is_put(day));
        Ok(days)
    }

    /// What a factor table of today lacks of the version's events, by the stock's bars as they will be.
    pub fn loss(&self, table: &Table) -> Result<Loss> {
        let (store, code) = (self.version(), &self.stocks[0].code);
        let col = store.codes().iter().position(|c| c == code);
        let col = col.expect("a stock of the version");
        let old = stored_factors(store, store.codes().len())?.swap_remove(col);
        Ok(loss(code, &old, table, &self.traded(col)?))
    }

    /// The stock's bars, those fed and the version's own, col being its column there.
    fn traded(&self, col: usize) -> Result<Vec<Traded>> {
        let store = self.version();
        let (close, preclose) = (store.field::<i32>("close")?, store.field::<i32>("preclose")?);
        let source = store.field::<i8>("preclose_source")?;
        let first = self.window(0).start;
        let bar = |day: usize| {
            let (close, preclose, source) = if self.put.contains(&(day, 0)) {
                let (at, cells) = (self.starts[0] + day - first, &self.cells);
                (
                    cells.close.get(at, 0),
                    cells.preclose.get(at, 0),
                    cells.preclose_source.get(at, 0),
                )
            } else {
                (close.get(day, col), preclose.get(day, col), source.get(day, col))
            };
            (close != NA_I32).then(|| Traded {
                day: self.days[day],
                close,
                preclose: (source == PRECLOSE_SOURCED).then_some(preclose),
            })
        };
        Ok((0..self.days.len()).filter_map(bar).collect())
    }

    /// Whether an issue is about a row of the version that another takes the place of.
    pub(super) fn is_replaced(&self, issue: &Issue) -> bool {
        let is_put = |day| {
            self.days
                .binary_search(&day)
                .is_ok_and(|at| self.put.contains(&(at, 0)))
        };
        matches!(self.kind, Kind::Again)
            && matches!(issue.table.as_str(), "bars" | "daily_status")
            && issue.code == self.stocks[0].code
            && parse_iso(&issue.date).is_some_and(is_put)
    }

    fn version(&self) -> &'a Store {
        self.store.expect("a merge into a version")
    }
}

/// The days on which a plan's values of a stock are others than the version's it is merged into.
#[derive(Debug, Default, PartialEq)]
pub struct Changes {
    pub price: Vec<i32>,
    pub volume: Vec<i32>,
    /// Suspended or not, ST or not.
    pub status: Vec<i32>,
    /// Its factors are others.
    pub factors: bool,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self == &Changes::default()
    }

    /// The first and the last of the days.
    pub fn range(&self) -> Option<(i32, i32)> {
        let days = || [&self.price, &self.volume, &self.status].into_iter().flatten().copied();
        days().min().zip(days().max())
    }
}

impl Plan {
    /// What it changes of a stock of store, the version it is merged into; it adds no day.
    pub fn changes(&self, store: &Store, code: &str) -> Result<Changes> {
        let col = self.axis.iter().position(|c| c == code);
        let (col, grids) = (col.expect("a stock of the version"), &self.grids);
        let is_same = |a: f64, b: f64| a == b || a.is_nan() && b.is_nan();
        let price = [
            others(store, "open", (&grids.open, col), |a: i32, b| a == b)?,
            others(store, "high", (&grids.high, col), |a: i32, b| a == b)?,
            others(store, "low", (&grids.low, col), |a: i32, b| a == b)?,
            others(store, "close", (&grids.close, col), |a: i32, b| a == b)?,
            others(store, "preclose", (&grids.preclose, col), |a: i32, b| a == b)?,
        ];
        let volume = [
            others(store, "volume", (&grids.volume, col), |a: i64, b| a == b)?,
            others(store, "amount", (&grids.amount, col), is_same)?,
            others(store, "turn", (&grids.turn, col), is_same)?,
        ];
        let status = [
            others(store, "tradestatus", (&grids.tradestatus, col), |a: i8, b| a == b)?,
            others(store, "st", (&grids.st, col), |a: i8, b| a == b)?,
        ];
        Ok(Changes {
            price: self.days_of(&price),
            volume: self.days_of(&volume),
            status: self.days_of(&status),
            factors: self.factors[col] != stored_factors(store, self.axis.len())?[col],
        })
    }

    /// The days of some rows, each once.
    fn days_of(&self, rows: &[Vec<usize>]) -> Vec<i32> {
        let rows: BTreeSet<usize> = rows.iter().flatten().copied().collect();
        rows.into_iter().map(|row| self.calendar[row]).collect()
    }
}

/// The rows on which a column of a field is not as in store.
fn others<T: GridElement, C: Cells<T>>(
    store: &Store,
    name: &str,
    (cells, col): (&C, usize),
    is_same: impl Fn(T, T) -> bool,
) -> Result<Vec<usize>> {
    let before = store.field::<T>(name)?;
    let rows = 0..store.calendar().len();
    Ok(rows
        .filter(|&row| !is_same(before.get(row, col), cells.get(row, col)))
        .collect())
}
