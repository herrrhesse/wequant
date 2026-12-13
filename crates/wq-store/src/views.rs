//! Values computed cell by cell when read, the way the Python panel computes them: prices in yuan, the adjustment
//! factor in force, index membership, an index's close. Each matches wequant.panel bit for bit (docs/app-format.md).

use std::ops::Range;

use crate::date;
use crate::dtype::{Code, code_str};
use crate::error::{Error, Result};
use crate::fields::{self, FREE, LIMITED, NA_I32, NA_I64, PRICE_SCALE};
use crate::read::{Matrix, Store};

/// 厘 to yuan (index points): v / 1000 as f64, NaN where NA (Panel.raw of a price field).
pub fn yuan(prices: &Matrix<i32>) -> Matrix<f64> {
    prices.map(|v| {
        if v == NA_I32 {
            f64::NAN
        } else {
            f64::from(v) / PRICE_SCALE
        }
    })
}

/// Shares as f64, NaN where NA (Panel.raw("volume")).
pub fn shares(volume: &Matrix<i64>) -> Matrix<f64> {
    volume.map(|v| if v == NA_I64 { f64::NAN } else { v as f64 })
}

/// A limit in yuan: the price where limited, free (±inf) where a rule sets no limit, NaN elsewhere
/// (Panel.limit_up_price with free = +inf, limit_down_price with free = -inf).
pub fn limit_yuan(price: &Matrix<i32>, state: &Matrix<i8>, free: f64) -> Matrix<f64> {
    assert_eq!(
        (price.rows(), price.cols()),
        (state.rows(), state.cols()),
        "limit price and state shapes differ"
    );
    let data = price
        .data()
        .iter()
        .zip(state.data())
        .map(|(&p, &s)| match s {
            LIMITED => f64::from(p) / PRICE_SCALE,
            FREE => free,
            _ => f64::NAN,
        })
        .collect();
    Matrix::new(price.rows(), price.cols(), data)
}

/// The back-adjustment factor in force on each day of rows for every code (Panel.factor): the last event on or before
/// the day, an event on a non-trading day counting from the next trading day and the later of two on the same day
/// winning; 1.0 before a code's first event.
pub fn factor(store: &Store, rows: Range<usize>) -> Result<Matrix<f64>> {
    let calendar = store.calendar();
    check_rows(&rows, calendar.len())?;
    let table = store.table(fields::FACTORS.role)?;
    let (cols, ex_dates, factors) = (
        table.column::<u32>("col")?,
        table.column::<i32>("ex_date")?,
        table.column::<f64>("factor")?,
    );
    let n = rows.len();
    let mut out = Matrix::filled(n, store.codes().len(), 1.0);
    let mut i = 0;
    while i < cols.len() {
        let col = cols[i] as usize;
        let mut j = i;
        while j < cols.len() && cols[j] as usize == col {
            j += 1;
        }
        if col >= out.cols() {
            return Err(Error::Invalid(format!(
                "factor event of column {col}, the axis has {}",
                out.cols()
            )));
        }
        // Events are sorted by ex_date within a column: each holds from its first trading day to the next one's.
        let events: Vec<(usize, f64)> = (i..j)
            .map(|k| (calendar.partition_point(|&d| d < ex_dates[k]), factors[k]))
            .take_while(|&(row, _)| row < calendar.len())
            .collect();
        let column = out.column_mut(col);
        for (e, &(row, value)) in events.iter().enumerate() {
            let end = events.get(e + 1).map_or(calendar.len(), |next| next.0);
            let (a, b) = (row.max(rows.start), end.min(rows.end));
            if a < b {
                column[a - rows.start..b - rows.start].fill(value);
            }
        }
        i = j;
    }
    Ok(out)
}

/// Membership of an index on each day of rows for every code (Panel.member): 1 from a member's start to its end
/// (both included), 0 on the other days of the index's stored span, -1 outside it.
pub fn member(store: &Store, index: &str, rows: Range<usize>) -> Result<Matrix<i8>> {
    let calendar = store.calendar();
    check_rows(&rows, calendar.len())?;
    let table = store.table(fields::MEMBERS.role)?;
    let (indexes, codes) = (table.column::<Code>("index")?, table.column::<Code>("code")?);
    let (starts, ends) = (table.column::<i32>("start")?, table.column::<i32>("end")?);
    let securities = store.securities()?;
    let n = rows.len();
    let mut out = Matrix::filled(n, store.codes().len(), -1i8);
    let spans: Vec<usize> = (0..table.rows()).filter(|&k| code_str(&indexes[k]) == index).collect();
    if spans.is_empty() {
        return Ok(out);
    }
    let first = |k: usize| calendar.partition_point(|&d| d < starts[k]);
    let last = |k: usize| calendar.partition_point(|&d| d <= ends[k]);
    let span =
        spans.iter().map(|&k| first(k)).min().expect("spans")..spans.iter().map(|&k| last(k)).max().expect("spans");
    let mut known: Vec<(usize, usize, usize)> = spans
        .iter()
        .filter_map(|&k| {
            let col = store.column_of(code_str(&codes[k]))?;
            securities[col].is_some().then(|| (col, first(k), last(k)))
        })
        .collect();
    known.sort_unstable();
    let mut change = vec![0i32; calendar.len() + 1];
    let mut at = 0;
    while at < known.len() {
        let col = known[at].0;
        change.fill(0);
        while at < known.len() && known[at].0 == col {
            change[known[at].1] += 1;
            change[known[at].2] -= 1;
            at += 1;
        }
        let mut running = 0i32;
        let column = out.column_mut(col);
        for (row, step) in change.iter().enumerate().take(rows.end) {
            running += step;
            if row >= rows.start && span.contains(&row) {
                column[row - rows.start] = i8::from(running > 0);
            }
        }
    }
    // Codes without a span read 0 inside the index's span.
    let held: std::collections::HashSet<usize> = known.iter().map(|k| k.0).collect();
    for col in (0..out.cols()).filter(|c| !held.contains(c)) {
        let column = out.column_mut(col);
        for row in span.start.max(rows.start)..span.end.min(rows.end) {
            column[row - rows.start] = 0;
        }
    }
    Ok(out)
}

/// An index's close in points on each day of rows, NaN where it has no bar (Panel.index_close).
pub fn index_close(store: &Store, code: &str, rows: Range<usize>) -> Result<Vec<f64>> {
    let calendar = store.calendar();
    check_rows(&rows, calendar.len())?;
    let table = store.table(fields::INDEX_BARS.role)?;
    let (codes, dates, closes) = (
        table.column::<Code>("code")?,
        table.column::<i32>("date")?,
        table.column::<i32>("close")?,
    );
    let mut out = vec![f64::NAN; rows.len()];
    let (lo, hi) = (
        calendar[rows.start..].first().copied(),
        calendar[..rows.end].last().copied(),
    );
    let (Some(lo), Some(hi)) = (lo, hi) else { return Ok(out) };
    for k in 0..table.rows() {
        if code_str(&codes[k]) != code || dates[k] < lo || dates[k] > hi {
            continue;
        }
        let row = calendar.binary_search(&dates[k]).map_err(|_| {
            Error::Invalid(format!(
                "{code} has a bar on {}, which is not a trading day",
                date::iso(dates[k])
            ))
        })?;
        out[row - rows.start] = f64::from(closes[k]) / PRICE_SCALE;
    }
    Ok(out)
}

fn check_rows(rows: &Range<usize>, days: usize) -> Result<()> {
    if rows.start > rows.end || rows.end > days {
        return Err(Error::Invalid(format!(
            "rows {rows:?} outside the calendar's {days} days"
        )));
    }
    Ok(())
}
