//! limit_state, limit_up and limit_down on every bar, and the limit check's breaches (wequant.rules.tables:
//! limit_inputs, price_limits, check_store's limit_issues, then void).

use std::collections::HashMap;

use wq_rules::RuleBook;
use wq_rules::check::breaches;
use wq_rules::limits::{Bar, Limit, UNKNOWN, price_limit};
use wq_store::Matrix;
use wq_store::fields::{NA_I32, NO_BAR};

use super::{Breach, Inputs, row_on_or_after};

pub struct Limits {
    pub state: Matrix<i8>,
    pub up: Matrix<i32>,
    pub down: Matrix<i32>,
    pub breaches: Vec<Breach>,
}

/// Each bar's limits by the packaged rule book. In Python's order: the check finds the bars outside their limits
/// first, then the recorded breaches void their days' limits (UNKNOWN, no prices). Cells without a bar: NO_BAR, NA.
pub fn limits(inputs: &Inputs) -> Limits {
    let (rows, cols) = inputs.shape();
    let book = RuleBook::packaged();
    let mut voided = Matrix::filled(rows, cols, false);
    for &(row, col) in &inputs.voided {
        voided.set(row, col, true);
    }
    let list_dates = list_dates(inputs);
    let mut out = Limits {
        state: Matrix::filled(rows, cols, NO_BAR),
        up: Matrix::filled(rows, cols, NA_I32),
        down: Matrix::filled(rows, cols, NA_I32),
        breaches: Vec::new(),
    };
    for (col, listed) in inputs.securities.iter().enumerate() {
        let Some(listed) = listed else { continue };
        let list_date = list_dates[col];
        let list_row = list_date.map(|d| row_on_or_after(&inputs.calendar, d) as i32);
        for row in (0..rows).filter(|&row| inputs.bar(row, col)) {
            let bar = Bar {
                board: listed.board,
                date: inputs.calendar[row],
                preclose: known(inputs.preclose.get(row, col)),
                is_st: st(inputs.st.get(row, col)),
                list_date,
                listing_day: list_row.map(|first| row as i32 - first + 1),
            };
            let limit = price_limit(book, &bar);
            if breaches(
                &limit,
                known(inputs.high.get(row, col)).map(i64::from),
                known(inputs.low.get(row, col)).map(i64::from),
            ) {
                out.breaches.push(Breach {
                    cell: (row, col),
                    up: limit.up,
                    down: limit.down,
                    rule: limit.rule,
                });
            }
            let limit = if voided.get(row, col) { void(limit) } else { limit };
            out.state.set(row, col, limit.state);
            out.up.set(row, col, limit.up.map_or(NA_I32, |p| p as i32));
            out.down.set(row, col, limit.down.map_or(NA_I32, |p| p as i32));
        }
    }
    out
}

/// The limits a recorded breach leaves: unknown, without prices (wequant.rules.check.void).
fn void(limit: Limit<'_>) -> Limit<'_> {
    Limit {
        up: None,
        down: None,
        state: UNKNOWN,
        ..limit
    }
}

/// The listing date the limits count new-listing days from (wequant.rules.phase.list_dates): first_date, or none when
/// it is its exchange's earliest first_date (listed before the data starts). Not the list_date of list_days.
fn list_dates(inputs: &Inputs) -> Vec<Option<i32>> {
    let mut earliest: HashMap<&str, i32> = HashMap::new();
    for listed in inputs.securities.iter().flatten() {
        let first = earliest.entry(listed.exchange.as_str()).or_insert(listed.first_date);
        *first = (*first).min(listed.first_date);
    }
    let later = |l: &super::Listed| (l.first_date > earliest[l.exchange.as_str()]).then_some(l.first_date);
    inputs
        .securities
        .iter()
        .map(|listed| listed.as_ref().and_then(later))
        .collect()
}

/// A price cell's value; None for NA.
fn known(value: i32) -> Option<i32> {
    (value != NA_I32).then_some(value)
}

/// A daily_status is_st cell: 1 ST, 0 not, -1 no row (unknown).
fn st(value: i8) -> Option<bool> {
    match value {
        1 => Some(true),
        0 => Some(false),
        _ => None,
    }
}
