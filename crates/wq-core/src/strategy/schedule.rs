//! Decision rows (wequant/strategy/schedule.py): the days whose close decides the next day's targets.

use std::iter::once;

use crate::panel::{Period, period_ends};
use crate::strategy::form::Int;

/// base, then every k-th trading day, week end or month end after it, all before last; a week or month ends as WEEK and
/// MONTH bars end, the next trading date being published in advance.
pub fn decision_rows(dates: &[i32], base: usize, last: usize, period: &str, every: &Int) -> Vec<usize> {
    let ends = match period {
        "week" => Some(period_ends(dates, Period::Week, None)),
        "month" => Some(period_ends(dates, Period::Month, None)),
        _ => None,
    };
    let rows = (base + 1..last).filter(|&row| ends.as_ref().is_none_or(|ends| ends[row]));
    let every = every.count();
    once(base).chain(rows.skip(every - 1).step_by(every)).collect()
}

/// The first count decision rows on or after row first, counted from the first of dates; the last date, whose next is
/// unknown, decides only as the first. None without a date.
pub fn upcoming(dates: &[i32], period: &str, every: &Int, first: usize, count: usize) -> Vec<usize> {
    let Some(last) = dates.len().checked_sub(1) else {
        return Vec::new();
    };
    let rows = decision_rows(dates, 0, last, period, every).into_iter();
    rows.filter(|&row| row >= first).take(count).collect()
}
