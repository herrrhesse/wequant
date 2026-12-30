//! The files' rows put in their places, and the version made of them.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::json;
use wq_store::Matrix;
use wq_store::pytext::{Json, dumps};
use wq_store::roles::Issue;

use super::check::{Check, check, is_disordered, prices};
use super::files::{self, On};
use super::row::{Broken, Row, Stock};
use super::{Failure, Refused};
use crate::merge::own::{About, Own, SOURCE, plan};
use crate::merge::{Factors, Grids, issue};
use crate::update::pace::Pace;
use crate::update::{self, Watch, commit, go_on, today};

/// The files are read three times: for the encoding, for the check and for the bars.
const PASSES: u64 = 3;
/// Of a gigabyte of files: the passes, and writing the version (a made-up market's ten years, 2026-12-30).
const READ_SECONDS: f64 = 17.0;
const COMMIT_SECONDS: f64 = 8.0;
/// A factor nearer to the one before is the same: it went through a 32-bit number.
const SAME_FACTOR: f64 = 1e-6;

/// A version made from the user's files.
#[derive(Debug)]
pub struct Imported {
    pub version: u64,
    pub check: Check,
    /// Its data_issues rows.
    pub issues: usize,
}

/// Import the files the paths name into root, which has no data, as its first version. Stopped before the version is
/// written, or refused, it leaves none.
pub fn import(root: &Path, paths: &[PathBuf], now: i64, watch: Arc<dyn Watch>) -> Result<Imported, Failure> {
    let size = files::size(&files::named(paths)?)?;
    let mut pace = Pace::new(Arc::clone(&watch));
    pace.plan(&[("own_read", READ_SECONDS), ("own_commit", COMMIT_SECONDS)]);
    pace.at("own_read", 0.0, json!({}));
    let mut read = 0;
    let mut on = |more: u64| {
        go_on(&*watch)?;
        read += more;
        pace.at("own_read", read as f64 / (PASSES * size).max(1) as f64, json!({}));
        Ok(())
    };
    let mut check = check(paths, today(now), &mut on)?;
    if let Some(unfit) = check.unfit {
        return Err(Failure::Unfit(unfit));
    }
    let own = fill(&mut check, today(now), &mut on)?;
    go_on(&*watch)?;
    let plan = plan(root, own)?;
    let issues = plan.issues();
    fs::create_dir_all(root).map_err(|error| {
        let path = root.to_path_buf();
        Refused::Io { path, error }
    })?;
    let version = commit(root, plan, (&mut pace, "own_commit"), &watch)?;
    let _ = update::check(root, now, &*watch); // the data is there whatever comes of it: the next update checks it then
    Ok(Imported { version, check, issues })
}

/// Where the rows go.
struct Places {
    first: i32,
    /// The row of each day since the first; none for one without a bar.
    rows: Vec<Option<usize>>,
    cols: HashMap<Stock, usize>,
}

impl Places {
    fn of(check: &Check) -> Places {
        let (first, last) = (check.calendar[0], check.calendar[check.calendar.len() - 1]);
        let mut rows = vec![None; (last - first + 1) as usize];
        for (row, day) in check.calendar.iter().enumerate() {
            rows[(day - first) as usize] = Some(row);
        }
        let cols = check
            .stocks
            .iter()
            .enumerate()
            .map(|(col, stock)| (*stock, col))
            .collect();
        Places { first, rows, cols }
    }

    fn cell(&self, stock: Stock, day: i32) -> Option<(usize, usize)> {
        let since = usize::try_from(day - self.first).ok()?;
        Some(((*self.rows.get(since)?)?, *self.cols.get(&stock)?))
    }
}

/// Every row's bar, status and factor in its cell; of the rows of one, the first counts.
fn fill(check: &mut Check, today: i32, on: On) -> Result<Own, Failure> {
    let places = Places::of(check);
    let (days, cols) = (check.calendar.len(), check.stocks.len());
    let mut grids = Grids::blank(&check.calendar, cols);
    let mut factors = Matrix::filled(days, cols, f64::NAN);
    let mut issues: Vec<Issue> = Vec::new();
    let mut lost: BTreeMap<(usize, usize), Issue> = BTreeMap::new();
    for source in &check.sources {
        let name = source.name();
        let record = |stock: Stock, day: i32, (kind, action): (&str, &str), line: usize, text: &str| {
            let detail = dumps(&[
                ("file", Json::Str(name.clone())),
                ("line", Json::Int(line as i64)),
                ("text", Json::Str(text.into())),
            ]);
            issue("bars", &stock.to_string(), day, kind, action, Some(detail), SOURCE)
        };
        source.bars(today, on, &mut |line, row| match row {
            Ok(row) => {
                let Some((at, col)) = places.cell(row.stock, row.day) else {
                    return; // a stock that never traded, or a day no stock traded on
                };
                if !put(&mut grids, (at, col), &row) {
                    return;
                }
                if let Some(factor) = row.factor {
                    factors.set(at, col, factor);
                }
                if let Some(bar) = row.bar.filter(is_disordered) {
                    let kind = ("own_price_order", "flagged");
                    issues.push(record(row.stock, row.day, kind, line, &prices(&bar)));
                }
            }
            Err(Broken::Unreadable(text, Some((stock, day)))) => {
                if let Some(cell) = places.cell(stock, day) {
                    let row = || record(stock, day, ("own_row_dropped", "row_dropped"), line, &text);
                    lost.entry(cell).or_insert_with(row);
                }
            }
            Err(_) => {}
        })?;
    }
    lost.retain(|&(row, col), _| grids.status(row, col).is_none()); // another row of the day reads
    let factors: Factors = (0..cols)
        .map(|col| {
            let first = grids.bar_rows(col).next().expect("a stock with a bar");
            changes(factors.column(col), first, &check.calendar)
        })
        .collect();
    let about = check.stocks.iter().map(|stock| {
        let listed = check.listed.remove(stock).unwrap_or_default();
        About {
            name: listed.name,
            list_date: listed.list_date,
            delist_date: listed.delist_date,
        }
    });
    Ok(Own {
        about: about.collect(),
        axis: check.stocks.iter().map(Stock::to_string).collect(),
        calendar: check.calendar.clone(),
        grids,
        factors,
        dropped: lost.keys().copied().collect(),
        issues: issues.into_iter().chain(lost.into_values()).collect(),
    })
}

/// Whether the cell was free.
fn put(grids: &mut Grids, (at, col): (usize, usize), row: &Row) -> bool {
    if grids.status(at, col).is_some() {
        return false;
    }
    if let Some(bar) = &row.bar {
        grids.put_bar(at, col, bar);
    }
    grids.tradestatus.set(at, col, row.tradestatus);
    grids.st.set(at, col, row.st);
    true
}

/// The days a stock's factor changes on, from its first bar on; one that is not there is the one before it, and before
/// the first of all, that one. None for a stock without any.
fn changes(factors: &[f64], first: usize, calendar: &[i32]) -> Vec<(i32, f64)> {
    let known = |row: &usize| !factors[*row].is_nan();
    let before = (0..=first).rev().find(known);
    let Some(start) = before.or_else(|| (first..factors.len()).find(known)) else {
        return Vec::new();
    };
    let mut found = vec![(calendar[first], factors[start])];
    for row in (first + 1..factors.len()).filter(known) {
        let (_, last) = found[found.len() - 1];
        if (factors[row] / last - 1.0).abs() > SAME_FACTOR {
            found.push((calendar[row], factors[row]));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_factor_holds_until_the_next_one_and_the_first_one_before_it_too() {
        let none = f64::NAN;
        let of = |factors: &[f64], first: usize| changes(factors, first, &[10, 11, 12, 13]);
        assert_eq!(of(&[none, 2.0, none, 3.0], 0), [(10, 2.0), (13, 3.0)]);
        assert_eq!(of(&[2.0, 2.000_000_1, 2.0, 2.0], 0), [(10, 2.0)]);
        assert_eq!(of(&[2.0, 4.0, 4.0, 4.0], 1), [(11, 4.0)], "the first bar's own");
        assert_eq!(
            of(&[2.0, none, none, 4.0], 2),
            [(12, 2.0), (13, 4.0)],
            "the last one before the first bar"
        );
        assert!(of(&[none; 4], 0).is_empty());
    }
}
