//! Flags on the merged bars where the Python merge stops for a decision (wequant.data.merge.conflicts and
//! detect.marks): the App keeps BaoStock's values and records one bars / flagged row.

use std::collections::BTreeMap;

use wq_store::pytext::{Json, dumps};
use wq_store::roles::Issue;

use super::issues::issue;
use super::snapshot::{Bar, Status};

const AVERAGE_RTOL: f64 = 1e-3; // a clean row's amount / volume strays less than 1e-4 beyond [low, high]
const AMOUNT_ATOL: f64 = 1.0; // yuan: some amounts are cut to the whole yuan

/// A merged bar and its status row that day.
pub struct Merged<'a> {
    pub code: &'a str,
    pub day: i32,
    pub bar: &'a Bar,
    pub status: Option<Status>,
}

/// The flags of each merged bar; bars run by code, then day, and previous holds each code's last bar before them.
pub fn flags(bars: &[Merged], previous: &BTreeMap<&str, (i64, f64)>, source: &str) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut before: Option<(&str, i64, f64)> = None;
    for merged in bars {
        let prior = match before {
            Some((code, volume, amount)) if code == merged.code => Some((volume, amount)),
            _ => previous.get(merged.code).copied(),
        };
        before = Some((merged.code, merged.bar.volume, merged.bar.amount));
        issues.extend(flag(merged, prior, source));
    }
    issues
}

/// preclose_odd on a bar whose exchange preclose is not whole fen; then the first of stale_volume (suspended with no
/// amount), amount_carried (prior, the code's bar before, has the same amount to the fen at another volume) and
/// average_price (amount / volume outside [low, high]).
pub fn flag(merged: &Merged, prior: Option<(i64, f64)>, source: &str) -> Vec<Issue> {
    let mut issues = Vec::new();
    let bar = merged.bar;
    let flag =
        |kind: &str, detail: String| issue("bars", merged.code, merged.day, kind, "flagged", Some(detail), source);
    if let Some(preclose) = bar.preclose.filter(|p| p % 10 != 0) {
        issues.push(flag("preclose_odd", dumps(&[("preclose", Json::Int(preclose.into()))])));
    }
    let paid_for = [("volume", Json::Int(bar.volume)), ("amount", Json::Float(bar.amount))];
    let stale = merged.status.is_some_and(|s| s.tradestatus == 0) && bar.amount == 0.0;
    let carried = prior.is_some_and(|(volume, amount)| fen(amount) == fen(bar.amount) && volume != bar.volume);
    if stale {
        issues.push(flag("stale_volume", dumps(&paid_for)));
    } else if carried {
        issues.push(flag("amount_carried", dumps(&paid_for)));
    } else if !paid(bar) {
        let [volume, amount] = paid_for;
        let range = [
            ("low", Json::Int(bar.low.into())),
            ("high", Json::Int(bar.high.into())),
            volume,
            amount,
        ];
        issues.push(flag("average_price", dumps(&range)));
    }
    issues
}

/// The amount in whole fen, half to even (polars' round).
fn fen(amount: f64) -> f64 {
    (amount * 100.0).round_ties_even()
}

/// The amount is positive and amount / volume lies in [low, high] (wequant.data.merge.daily.paid).
pub fn paid(bar: &Bar) -> bool {
    let low = (i64::from(bar.low) * bar.volume) as f64 / 1000.0;
    let high = (i64::from(bar.high) * bar.volume) as f64 / 1000.0;
    bar.amount > 0.0
        && bar.amount >= low * (1.0 - AVERAGE_RTOL) - AMOUNT_ATOL
        && bar.amount <= high * (1.0 + AVERAGE_RTOL) + AMOUNT_ATOL
}
