//! Values computed cell by cell when read, the way the Python panel computes them: prices in yuan, the adjustment
//! factor in force, index membership, an index's close. Each matches wequant.panel bit for bit (docs/app-format.md).

use std::ops::Range;

use crate::date;
use crate::dtype::{Code, GridElement, code_str};
use crate::error::{Error, Result};
use crate::fields::{self, FREE, LIMITED, NA_I32, NA_I64, PRICE_SCALE};
use crate::read::{Matrix, Store};

/// 厘 to yuan (index points): v / 1000 as f64, NaN where NA (Panel.raw of a price field).
pub fn yuan(prices: &Matrix<i32>) -> Matrix<f64> {
    prices.map(to_yuan)
}

/// One price of [`yuan`].
pub fn to_yuan(price: i32) -> f64 {
    if price == NA_I32 {
        f64::NAN
    } else {
        f64::from(price) / PRICE_SCALE
    }
}

/// Shares as f64, NaN where NA (Panel.raw("volume")).
pub fn shares(volume: &Matrix<i64>) -> Matrix<f64> {
    volume.map(|v| if v == NA_I64 { f64::NAN } else { v as f64 })
}

/// A limit in yuan: the price where limited, free (±inf) where a rule sets no limit, NaN elsewhere
/// (Panel.limit_up_price with free = +inf, limit_down_price with free = -inf).
pub fn limit_yuan(price: &Matrix<i32>, state: &Matrix<i8>, free: f64) -> Matrix<f64> {
    price.zip(state, |p, s| to_limit(p, s, free))
}

/// One limit of [`limit_yuan`].
pub fn to_limit(price: i32, state: i8, free: f64) -> f64 {
    match state {
        LIMITED => f64::from(price) / PRICE_SCALE,
        FREE => free,
        _ => f64::NAN,
    }
}

/// The back-adjustment factor in force on each day of rows for every code (Panel.factor): the last event on or before
/// the day, an event on a non-trading day counting from the next trading day and the later of two on the same day
/// winning; 1.0 before a code's first event.
pub fn factor(store: &Store, rows: Range<usize>) -> Result<Matrix<f64>> {
    factor_of(store, rows, &every_column(store))
}

/// [`factor`] for the given columns of the axis, in that order.
pub fn factor_of(store: &Store, rows: Range<usize>, of: &[usize]) -> Result<Matrix<f64>> {
    let days = store.calendar().len();
    check_rows(&rows, days)?;
    let events = factor_events(store, of)?;
    Ok(Matrix::from_columns(rows.len(), of.len(), |at, column| {
        column.fill(1.0);
        // Each event holds from its first trading day to the next one's.
        let events = &events[at];
        for (e, &(row, value)) in events.iter().enumerate() {
            let end = events.get(e + 1).map_or(days, |next| next.0);
            let (a, b) = (row.max(rows.start), end.min(rows.end));
            if a < b {
                column[a - rows.start..b - rows.start].fill(value);
            }
        }
    }))
}

/// The factor events of the given columns of the axis: for each the calendar's row from which it counts, and the
/// factor, in time order.
pub fn factor_events(store: &Store, of: &[usize]) -> Result<Vec<Vec<(usize, f64)>>> {
    let calendar = store.calendar();
    check_columns(of, store.codes().len())?;
    let table = store.table(fields::FACTORS.role)?;
    let (cols, ex_dates, factors) = (
        table.column::<u32>("col")?,
        table.column::<i32>("ex_date")?,
        table.column::<f64>("factor")?,
    );
    // The table is sorted by (col, ex_date): its last row holds the highest column.
    if let Some(&last) = cols.last().filter(|&&c| c as usize >= store.codes().len()) {
        return Err(Error::Invalid(format!(
            "factor event of column {last}, the axis has {}",
            store.codes().len()
        )));
    }
    let of = of.iter().map(|&col| {
        let lo = cols.partition_point(|&c| (c as usize) < col);
        let hi = cols.partition_point(|&c| (c as usize) <= col);
        let events = (lo..hi).map(|k| (calendar.partition_point(|&d| d < ex_dates[k]), factors[k]));
        events.take_while(|&(row, _)| row < calendar.len()).collect()
    });
    Ok(of.collect())
}

/// Membership of an index on each day of rows for every code (Panel.member): 1 from a member's start to its end
/// (both included), 0 on the other days of the index's stored span, -1 outside it.
pub fn member(store: &Store, index: &str, rows: Range<usize>) -> Result<Matrix<i8>> {
    member_of(store, index, rows, &every_column(store))
}

/// [`member`] for the given columns of the axis, in that order.
pub fn member_of(store: &Store, index: &str, rows: Range<usize>, of: &[usize]) -> Result<Matrix<i8>> {
    let calendar = store.calendar();
    check_rows(&rows, calendar.len())?;
    check_columns(of, store.codes().len())?;
    let table = store.table(fields::MEMBERS.role)?;
    let (indexes, codes) = (table.column::<Code>("index")?, table.column::<Code>("code")?);
    let (starts, ends) = (table.column::<i32>("start")?, table.column::<i32>("end")?);
    let securities = store.securities()?;
    let mut out = Matrix::filled(rows.len(), of.len(), -1i8);
    let spans: Vec<usize> = (0..table.rows()).filter(|&k| code_str(&indexes[k]) == index).collect();
    if spans.is_empty() {
        return Ok(out);
    }
    let first = |k: usize| calendar.partition_point(|&d| d < starts[k]);
    let last = |k: usize| calendar.partition_point(|&d| d <= ends[k]);
    let span =
        spans.iter().map(|&k| first(k)).min().expect("spans")..spans.iter().map(|&k| last(k)).max().expect("spans");
    // (column, first row, row after the last) of each span of a code the version holds, by column.
    let mut known: Vec<(usize, usize, usize)> = spans
        .iter()
        .filter_map(|&k| {
            let col = store.column_of(code_str(&codes[k]))?;
            securities[col].is_some().then(|| (col, first(k), last(k)))
        })
        .collect();
    known.sort_unstable();
    let inside = span.start.max(rows.start)..span.end.min(rows.end);
    let mut change = vec![0i32; calendar.len() + 1];
    for (at, &col) in of.iter().enumerate() {
        let column = out.column_mut(at);
        for row in inside.clone() {
            column[row - rows.start] = 0;
        }
        let held = &known[known.partition_point(|k| k.0 < col)..known.partition_point(|k| k.0 <= col)];
        if held.is_empty() {
            continue;
        }
        change.fill(0);
        for &(_, from, until) in held {
            change[from] += 1;
            change[until] -= 1;
        }
        let mut running = 0i32;
        for (row, step) in change.iter().enumerate().take(rows.end) {
            running += step;
            if row >= rows.start && span.contains(&row) {
                column[row - rows.start] = i8::from(running > 0);
            }
        }
    }
    Ok(out)
}

/// The first start and the last end of an index's member spans, None without one (Panel.index_span): every span of
/// the index counts, a code the version does not hold too.
pub fn index_span(store: &Store, index: &str) -> Result<Option<(i32, i32)>> {
    let table = store.table(fields::MEMBERS.role)?;
    let (indexes, starts, ends) = (
        table.column::<Code>("index")?,
        table.column::<i32>("start")?,
        table.column::<i32>("end")?,
    );
    let spans = (0..table.rows()).filter(|&k| code_str(&indexes[k]) == index);
    Ok(spans.fold(None, |found, k| match found {
        None => Some((starts[k], ends[k])),
        Some((first, last)) => Some((first.min(starts[k]), last.max(ends[k]))),
    }))
}

/// The first and the last day a grid field has a value of any code, None without one.
pub fn field_span<T: GridElement>(store: &Store, name: &str) -> Result<Option<(i32, i32)>> {
    let field = store.field::<T>(name)?;
    let fill = field.spec().fill;
    let has_value = |cell: &T| !cell.is_fill(fill);
    let first = field.blocks().iter().find_map(|block| {
        let columns = (0..block.cols).map(|col| block.column(col));
        let row = columns.filter_map(|cells| cells.iter().position(has_value)).min()?;
        Some(block.start + row)
    });
    let last = field.blocks().iter().rev().find_map(|block| {
        let columns = (0..block.cols).map(|col| block.column(col));
        let row = columns.filter_map(|cells| cells.iter().rposition(has_value)).max()?;
        Some(block.start + row)
    });
    let day = |row: usize| store.calendar()[row];
    Ok(first.zip(last).map(|(first, last)| (day(first), day(last))))
}

/// An index's close in points on each day of rows, NaN where it has no bar (Panel.index_close).
pub fn index_close(store: &Store, code: &str, rows: Range<usize>) -> Result<Vec<f64>> {
    index_field(store, code, rows, "close")
}

/// A field of an index's bars on each day of rows, NaN where it has no bar: a price in points, the volume and the
/// amount as they are stored.
pub fn index_field(store: &Store, code: &str, rows: Range<usize>, field: &str) -> Result<Vec<f64>> {
    let calendar = store.calendar();
    check_rows(&rows, calendar.len())?;
    let table = store.table(fields::INDEX_BARS.role)?;
    let (codes, dates) = (table.column::<Code>("code")?, table.column::<i32>("date")?);
    let values: Vec<f64> = match field {
        "volume" => table
            .column::<i64>(field)?
            .iter()
            .map(|&shares| shares as f64)
            .collect(),
        "amount" => table.column::<f64>(field)?.to_vec(),
        _ => table
            .column::<i32>(field)?
            .iter()
            .map(|&price| f64::from(price) / PRICE_SCALE)
            .collect(),
    };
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
        out[row - rows.start] = values[k];
    }
    Ok(out)
}

fn every_column(store: &Store) -> Vec<usize> {
    (0..store.codes().len()).collect()
}

fn check_columns(of: &[usize], codes: usize) -> Result<()> {
    match of.iter().find(|&&c| c >= codes) {
        Some(bad) => Err(Error::Invalid(format!("column {bad} outside the axis' {codes} codes"))),
        None => Ok(()),
    }
}

fn check_rows(rows: &Range<usize>, days: usize) -> Result<()> {
    if rows.start > rows.end || rows.end > days {
        return Err(Error::Invalid(format!(
            "rows {rows:?} outside the calendar's {days} days"
        )));
    }
    Ok(())
}
