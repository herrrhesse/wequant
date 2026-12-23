//! The checks every merge runs again over all bars (wequant.data.merge.audit.check_adjustment, detect.close_flags),
//! and the status rows that disagree with the merged days' bars (audit.status_disagreements).

use std::collections::BTreeMap;

use wq_store::fields::{NA_I32, PRECLOSE_SOURCED};
use wq_store::pytext::{Json, dumps, round_places};
use wq_store::roles::Issue;

use super::Written;
use super::codes::{exchange, is_beijing};
use super::factors::Factors;
use super::grid::Grids;
use super::issues::{day, int, issue};

const STEP_RTOL: f64 = 1e-3; // the seed's ratios come from adjclose rounded to 0.01 元
const PRICE_ATOL: f64 = 10.0; // 厘: the exchange rounds preclose to the fen
const CLOSE_OFF: (f64, u32) = (0.05, 20); // share and rows of checked closes the next preclose does not repeat

/// The data_issues kinds every merge recomputes over all bars: the version's rows of them go.
pub const STATE: [&str; 5] = [
    "event_missing",
    "event_unimplied",
    "event_step_off",
    "close_preclose_off",
    "snapshot_truncated",
];

/// What the checks read of the version after the merge.
pub struct Version<'a> {
    pub calendar: &'a [i32],
    pub axis: &'a [String],
    pub grids: &'a Grids,
    pub factors: &'a Factors,
    pub bar_rows: &'a [Vec<usize>],
}

impl Version<'_> {
    /// Whether the bar's preclose is a source value (preclose_source 0): the only kind the checks read. None
    /// without a bar.
    pub fn exchange_preclose(&self, row: usize, col: usize) -> Option<bool> {
        let source = self.grids.preclose_source.get(row, col);
        self.grids.bar(row, col).then_some(source == PRECLOSE_SOURCED)
    }
}

/// One exchange-preclose bar after an earlier bar of its code, with the factor step between them.
struct Checked {
    col: usize,
    prev: usize,
    row: usize,
    prev_close: i32,
    preclose: Option<i32>,
    factor_step: f64,
}

/// event_missing, event_unimplied and event_step_off (adj_factor / flagged) where a bar's exchange preclose and the
/// factors disagree on the step from the bar before; then close_preclose_off and snapshot_truncated (bars / flagged).
pub fn adjustment(version: &Version, source: &str) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut checked = Vec::new();
    for (col, rows) in version.bar_rows.iter().enumerate() {
        if is_beijing(&version.axis[col]) {
            continue;
        }
        for pair in rows.windows(2) {
            let (prev, row) = (pair[0], pair[1]);
            if version.exchange_preclose(row, col) != Some(true) {
                continue;
            }
            let found = check(version, col, prev, row);
            if let Some(issue) = flagged(version, &found, source) {
                issues.push(issue);
            }
            checked.push(found);
        }
    }
    issues.extend(close_flags(version, &checked, source));
    issues
}

fn check(version: &Version, col: usize, prev: usize, row: usize) -> Checked {
    let (factors, calendar) = (&version.factors[col], version.calendar);
    let factor_step = in_force(factors, calendar[row]).0 / in_force(factors, calendar[prev]).0;
    let preclose = version.grids.preclose.get(row, col);
    Checked {
        col,
        prev,
        row,
        prev_close: version.grids.close.get(prev, col),
        preclose: (preclose != NA_I32).then_some(preclose),
        factor_step,
    }
}

/// The checked bar's issue when its preclose implies another step than the factors'.
fn flagged(version: &Version, c: &Checked, source: &str) -> Option<Issue> {
    let preclose = c.preclose?;
    let implied = f64::from(c.prev_close) / f64::from(preclose);
    let by_ratio = (c.factor_step / implied - 1.0).abs() <= STEP_RTOL;
    let by_price =
        ((f64::from(c.prev_close) / c.factor_step).round_ties_even() - f64::from(preclose)).abs() <= PRICE_ATOL;
    if by_ratio || by_price {
        return None;
    }
    let kind = if (c.factor_step - 1.0).abs() <= STEP_RTOL {
        "event_missing"
    } else if preclose == c.prev_close {
        "event_unimplied"
    } else {
        "event_step_off"
    };
    let (calendar, prev_date) = (version.calendar, version.calendar[c.prev]);
    let ex_date = in_force(&version.factors[c.col], calendar[c.row])
        .1
        .filter(|&d| d > prev_date);
    let detail = dumps(&[
        ("prev_date", day(Some(prev_date))),
        ("prev_close", int(Some(c.prev_close))),
        ("preclose", int(Some(preclose))),
        ("implied_step", Json::Float(round_places(implied, 6))),
        ("factor_step", Json::Float(round_places(c.factor_step, 6))),
        ("ex_date", day(ex_date)),
    ]);
    let code = &version.axis[c.col];
    Some(issue(
        "adj_factor",
        code,
        calendar[c.row],
        kind,
        "flagged",
        Some(detail),
        source,
    ))
}

/// The factor in force on day and its ex_date; 1.0 and none before a code's first row.
pub fn in_force(factors: &[(i32, f64)], day: i32) -> (f64, Option<i32>) {
    let at = factors.partition_point(|r| r.0 <= day);
    at.checked_sub(1)
        .map_or((1.0, None), |i| (factors[i].1, Some(factors[i].0)))
}

/// close_preclose_off on each bar whose close the next bar's exchange preclose does not repeat with no factor step
/// between; snapshot_truncated on every bar of an exchange-day where such closes reach CLOSE_OFF.
fn close_flags(version: &Version, checked: &[Checked], source: &str) -> Vec<Issue> {
    let (calendar, axis) = (version.calendar, version.axis);
    let mut issues = Vec::new();
    let mut days: BTreeMap<(usize, &str), (u32, u32)> = BTreeMap::new(); // (row, exchange): checked, off
    for c in checked.iter().filter(|c| c.factor_step == 1.0) {
        let code = &axis[c.col];
        let off = c.preclose.is_some_and(|p| p != c.prev_close);
        let day_count = days.entry((c.prev, exchange(code))).or_default();
        *day_count = (day_count.0 + 1, day_count.1 + u32::from(off));
        if off {
            let detail = dumps(&[
                ("close", int(Some(c.prev_close))),
                ("next_date", day(Some(calendar[c.row]))),
                ("next_preclose", int(c.preclose)),
            ]);
            issues.push(issue(
                "bars",
                code,
                calendar[c.prev],
                "close_preclose_off",
                "flagged",
                Some(detail),
                source,
            ));
        }
    }
    for ((row, exch), (count, off)) in days {
        if f64::from(off) / f64::from(count) < CLOSE_OFF.0 || off < CLOSE_OFF.1 {
            continue;
        }
        let detail = dumps(&[
            ("exchange", Json::Str(exch.into())),
            ("checked", Json::Int(count.into())),
            ("off", Json::Int(off.into())),
        ]);
        for (col, code) in axis.iter().enumerate() {
            if exchange(code) == exch && version.grids.bar(row, col) {
                issues.push(issue(
                    "bars",
                    code,
                    calendar[row],
                    "snapshot_truncated",
                    "flagged",
                    Some(detail.clone()),
                    source,
                ));
            }
        }
    }
    issues
}

/// The kind of a status row and a bar that disagree.
pub const CONFLICT: &str = "tradestatus_conflict";

/// tradestatus_conflict (daily_status) of the cells written: bar_kept where a bar has a suspended status row, no_bar
/// where a traded status row has no bar, unless a merge rule dropped that bar (one cause, one issue).
pub fn status_conflicts(version: &Version, written: &Written, source: &str) -> Vec<Issue> {
    let mut issues = Vec::new();
    for &row in written.rows {
        for (col, code) in version
            .axis
            .iter()
            .enumerate()
            .filter(|(col, _)| written.has(row, *col))
        {
            let bar = version.grids.bar(row, col);
            let action = match version.grids.status(row, col) {
                Some(0) if bar => "bar_kept",
                Some(1) if !bar && !written.dropped.contains(&(row, col)) => "no_bar",
                _ => continue,
            };
            let tradestatus = i64::from(version.grids.status(row, col).unwrap_or_default());
            let volume = if bar {
                Json::Int(version.grids.volume_at(row, col))
            } else {
                Json::Null
            };
            let detail = dumps(&[("tradestatus", Json::Int(tradestatus)), ("volume", volume)]);
            let day = version.calendar[row];
            issues.push(issue("daily_status", code, day, CONFLICT, action, Some(detail), source));
        }
    }
    issues
}
