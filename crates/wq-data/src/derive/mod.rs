//! The fields a version stores derived at commit (docs/app-format.md, 存盘与按需计算的分界): status, list_days,
//! delisting and the price limits on the grid, and each code's delisting_days, list_days_bound and delisting kind,
//! bit for bit what the Python exporter (tools/app_export) stores from wequant.panel, wequant.data.delistings and
//! wequant.rules.tables.load_limits.

mod delisting;
pub(crate) mod inputs;
mod kinds;
mod limits;
mod listing;
pub mod overrides;
mod status;

use std::collections::HashSet;

use wq_rules::Board;
use wq_store::{Delisting, Matrix};

use overrides::Override;

/// A cell of the grid: its row (trading day) and column (code).
pub type Cell = (usize, usize);

/// What the derivations read of a security (meta/securities), dates as days since 1970-01-01.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub exchange: String,
    /// None for a board the rule book does not know: its bars get no limit rule.
    pub board: Option<Board>,
    pub first_date: i32,
    pub last_date: i32,
    pub list_date: Option<i32>,
    pub delist_date: Option<i32>,
    pub name: Option<String>,
}

/// The raw parts of a version the derivations read: the calendar, one security per column of the code axis (None for
/// a code the version does not hold), the bars' grids (NA_I32 without a bar), daily_status's grids (-1 without a row)
/// and what data_issues says of some cells and stocks.
#[derive(Debug, Clone)]
pub struct Inputs {
    pub calendar: Vec<i32>,
    pub securities: Vec<Option<Listed>>,
    pub close: Matrix<i32>,
    pub high: Matrix<i32>,
    pub low: Matrix<i32>,
    pub preclose: Matrix<i32>,
    pub tradestatus: Matrix<i8>,
    pub st: Matrix<i8>,
    /// Bars a source delivered and the merge dropped (bars, row_dropped): the day reads as missing, not suspended.
    pub dropped: Vec<Cell>,
    /// Recorded limit breaches (limit_breach, limits_voided): the day's limits read as unknown.
    pub voided: Vec<Cell>,
    /// The columns of the user's own stocks that BaoStock's days did not go on from (own_not_joined): their data end
    /// there, not their listing.
    pub not_joined: HashSet<usize>,
    /// The overrides file's entry for each column's code, if any.
    pub overrides: Vec<Option<Override>>,
}

/// A bar outside its limits, with the limits it broke (before the void its record brings).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Breach {
    pub cell: Cell,
    /// 厘.
    pub up: Option<i64>,
    pub down: Option<i64>,
    /// The rule book's name of the limit rule.
    pub rule: Option<&'static str>,
}

/// The derived fields of a version.
#[derive(Debug, Clone, PartialEq)]
pub struct Derived {
    pub status: Matrix<i8>,
    pub list_days: Matrix<i16>,
    pub delisting: Matrix<i16>,
    pub limit_state: Matrix<i8>,
    pub limit_up: Matrix<i32>,
    pub limit_down: Matrix<i32>,
    pub delisting_days: Vec<i16>,
    pub list_days_bound: Vec<bool>,
    /// How each column's code left the market; None while it has not.
    pub delistings: Vec<Option<Delisting>>,
    /// The bars outside their limits: what the limit check (wequant.rules.tables.check_store) records as limit_breach.
    /// It looks at the limits before any void, so a recorded breach is found again rather than hidden by its own void.
    pub breaches: Vec<Breach>,
}

/// Every derived field of inputs, with the packaged rule book and delisting periods.
pub fn derive(inputs: &Inputs) -> Derived {
    let (delisting, delisting_days) = delisting::delisting(inputs);
    let (list_days, list_days_bound) = listing::list_days(inputs);
    let limits = limits::limits(inputs);
    let status = status::status(inputs);
    Derived {
        delistings: kinds::kinds(inputs, &status),
        status,
        list_days,
        delisting,
        limit_state: limits.state,
        limit_up: limits.up,
        limit_down: limits.down,
        delisting_days,
        list_days_bound,
        breaches: limits.breaches,
    }
}

impl Inputs {
    fn shape(&self) -> (usize, usize) {
        (self.calendar.len(), self.securities.len())
    }

    /// Whether the cell holds a bar.
    fn bar(&self, row: usize, col: usize) -> bool {
        self.close.get(row, col) != wq_store::fields::NA_I32
    }
}

/// First row of the calendar on or after day; len when day is after the last (numpy searchsorted, side left).
fn row_on_or_after(calendar: &[i32], day: i32) -> usize {
    calendar.partition_point(|&d| d < day)
}

/// First row of the calendar after day (numpy searchsorted, side right).
fn row_after(calendar: &[i32], day: i32) -> usize {
    calendar.partition_point(|&d| d <= day)
}

#[cfg(test)]
mod tests;
