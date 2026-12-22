//! What an expression reads (wequant/expr/lookback.py): the fields it names, the periods it reads bars of, and how
//! many of a stock's bars back it reaches.
//!
//! The lookback counts bars, as the time-series operators do; they skip cells without a finite input, so the true reach
//! can be longer. A WEEK or MONTH counts its bars as 5 and 23 trading days, the most a week or a month has, plus the
//! ended period that a day inside the next one reads (S4.8).

use std::collections::BTreeSet;

use super::tree::{Arg, Expr, Node};
use super::vocab::{PERIODS, period_of};

/// The window operators: they read their count's bars.
const WINDOWS: &[&str] = &[
    "MA", "WMA", "STD", "STDP", "AVEDEV", "SLOPE", "TS_RANK", "CORR", "SUM", "HHV", "LLV", "HHVBARS", "LLVBARS",
    "COUNT", "EVERY", "EXIST",
];
/// The operators that read every bar from the panel's first row.
const WHOLE: &[&str] = &["EMA", "SMA", "BARSLAST", "BARSCOUNT", "VALUEWHEN"];

/// The most trading days a week, a month has.
fn period_days(op: &str) -> Option<u128> {
    match op {
        "WEEK" => Some(5),
        "MONTH" => Some(23),
        _ => None,
    }
}

/// Bars before the last one that expr reads at most; None when it reads a stock's whole history.
pub fn lookback(expr: &Expr) -> Option<u128> {
    let Node::Op { name, args, .. } = expr.node() else {
        return Some(0);
    };
    let mut reach = Vec::new();
    for arg in args {
        if let Arg::Expr(child) = arg {
            reach.push(lookback(child)?);
        }
    }
    if WHOLE.contains(name) {
        return None;
    }
    let deepest = reach.into_iter().max().unwrap_or(0);
    let n = args
        .iter()
        .find_map(|arg| match arg {
            Arg::Int(n) => u128::try_from(*n).ok(),
            _ => None,
        })
        .unwrap_or(0);
    if let Some(days) = period_days(name) {
        // deepest bars back from the period read, which a day inside the next one reads
        return Some((deepest + 2) * days - 1);
    }
    if *name == "REF" {
        return Some(n + deepest);
    }
    if WINDOWS.contains(name) {
        return if n == 0 { None } else { Some(n - 1 + deepest) };
    }
    Some(deepest + u128::from(*name == "CROSS"))
}

/// The periods ("week", "month") expr reads bars of, in that order.
pub fn periods(expr: &Expr) -> Vec<&'static str> {
    let mut found = BTreeSet::new();
    let mut todo = vec![expr];
    while let Some(node) = todo.pop() {
        if let Some(period) = node.op_name().and_then(period_of) {
            found.insert(period);
        }
        todo.extend(node.args().iter().filter_map(|arg| match arg {
            Arg::Expr(child) => Some(child),
            _ => None,
        }));
    }
    PERIODS
        .iter()
        .map(|&(_, period)| period)
        .filter(|period| found.contains(period))
        .collect()
}

/// The names of the fields expr reads.
pub fn fields(expr: &Expr) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut todo = vec![expr];
    while let Some(node) = todo.pop() {
        match node.node() {
            Node::Field { name, .. } => {
                found.insert(name.clone());
            }
            Node::Codes(_) => {}
            Node::Op { args, .. } => todo.extend(args.iter().filter_map(|arg| match arg {
                Arg::Expr(child) => Some(child),
                _ => None,
            })),
        }
    }
    found
}
