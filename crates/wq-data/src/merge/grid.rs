//! The version's raw grids after the merge: the base's cells laid on the new calendar and code axis, then the merged
//! days' bars and status rows written in.

use std::ops::Range;

use wq_store::fields::{NA_I32, NA_I64, PRECLOSE_NONE, PRECLOSE_SOURCED};
use wq_store::{GridElement, Matrix, Store};

use super::snapshot::{Bar, Status};

/// The raw fields of a version (the derived ones come from derive).
pub struct Grids {
    pub open: Matrix<i32>,
    pub high: Matrix<i32>,
    pub low: Matrix<i32>,
    pub close: Matrix<i32>,
    pub preclose: Matrix<i32>,
    pub preclose_source: Matrix<i8>,
    pub volume: Matrix<i64>,
    pub amount: Matrix<f64>,
    pub turn: Matrix<f64>,
    pub tradestatus: Matrix<i8>,
    pub st: Matrix<i8>,
}

/// No daily_status row (tradestatus and st).
pub const NO_ROW: i8 = -1;

impl Grids {
    /// The base's raw grids on a calendar of days rows and cols columns: base row r lands on rows[r], base column c on
    /// column c (the axis only grows at its end).
    pub fn read(store: &Store, rows: &[usize], days: usize, cols: usize) -> wq_store::Result<Grids> {
        Ok(Grids {
            open: laid(store, "open", rows, days, cols)?,
            high: laid(store, "high", rows, days, cols)?,
            low: laid(store, "low", rows, days, cols)?,
            close: laid(store, "close", rows, days, cols)?,
            preclose: laid(store, "preclose", rows, days, cols)?,
            preclose_source: laid(store, "preclose_source", rows, days, cols)?,
            volume: laid(store, "volume", rows, days, cols)?,
            amount: laid(store, "amount", rows, days, cols)?,
            turn: laid(store, "turn", rows, days, cols)?,
            tradestatus: laid(store, "tradestatus", rows, days, cols)?,
            st: laid(store, "st", rows, days, cols)?,
        })
    }

    /// Grids of days rows and cols columns without a cell filled.
    pub fn empty(days: usize, cols: usize) -> Grids {
        Grids {
            open: Matrix::filled(days, cols, NA_I32),
            high: Matrix::filled(days, cols, NA_I32),
            low: Matrix::filled(days, cols, NA_I32),
            close: Matrix::filled(days, cols, NA_I32),
            preclose: Matrix::filled(days, cols, NA_I32),
            preclose_source: Matrix::filled(days, cols, PRECLOSE_NONE),
            volume: Matrix::filled(days, cols, NA_I64),
            amount: Matrix::filled(days, cols, f64::NAN),
            turn: Matrix::filled(days, cols, f64::NAN),
            tradestatus: Matrix::filled(days, cols, NO_ROW),
            st: Matrix::filled(days, cols, NO_ROW),
        }
    }

    /// store's grids (None: empty ones) grown to shape's days and columns, base row r landing on rows[r], with pieces
    /// put on them; each field of the pieces' cells goes as it is put down.
    pub fn with(
        store: Option<&Store>,
        rows: &[usize],
        shape: (usize, usize),
        pieces: Pieces,
    ) -> wq_store::Result<Grids> {
        let (on, Pieces { cells, days, places }) = ((store, rows, shape), pieces);
        let to = (days, &places[..]);
        Ok(Grids {
            open: pieced(on, "open", NA_I32, cells.open, to)?,
            high: pieced(on, "high", NA_I32, cells.high, to)?,
            low: pieced(on, "low", NA_I32, cells.low, to)?,
            close: pieced(on, "close", NA_I32, cells.close, to)?,
            preclose: pieced(on, "preclose", NA_I32, cells.preclose, to)?,
            preclose_source: pieced(on, "preclose_source", PRECLOSE_NONE, cells.preclose_source, to)?,
            volume: pieced(on, "volume", NA_I64, cells.volume, to)?,
            amount: pieced(on, "amount", f64::NAN, cells.amount, to)?,
            turn: pieced(on, "turn", f64::NAN, cells.turn, to)?,
            tradestatus: pieced(on, "tradestatus", NO_ROW, cells.tradestatus, to)?,
            st: pieced(on, "st", NO_ROW, cells.st, to)?,
        })
    }

    /// Whether the cell has a bar.
    pub fn bar(&self, row: usize, col: usize) -> bool {
        self.close.get(row, col) != NA_I32
    }

    /// The cell's tradestatus; None without a daily_status row.
    pub fn status(&self, row: usize, col: usize) -> Option<i8> {
        let value = self.tradestatus.get(row, col);
        (value != NO_ROW).then_some(value)
    }

    pub fn put_bar(&mut self, row: usize, col: usize, bar: &Bar) {
        self.open.set(row, col, bar.open);
        self.high.set(row, col, bar.high);
        self.low.set(row, col, bar.low);
        self.close.set(row, col, bar.close);
        self.preclose.set(row, col, bar.preclose.unwrap_or(NA_I32));
        let source = if bar.preclose.is_some() {
            PRECLOSE_SOURCED
        } else {
            PRECLOSE_NONE
        };
        self.preclose_source.set(row, col, source);
        self.volume.set(row, col, bar.volume);
        self.amount.set(row, col, bar.amount);
        self.turn.set(row, col, bar.turn);
    }

    pub fn put_status(&mut self, row: usize, col: usize, status: Status) {
        self.tradestatus.set(row, col, status.tradestatus);
        self.st.set(row, col, i8::from(status.st));
    }

    pub fn clear_status(&mut self, row: usize, col: usize) {
        self.tradestatus.set(row, col, NO_ROW);
        self.st.set(row, col, NO_ROW);
    }

    /// The rows of column col that hold a bar, in order.
    pub fn bar_rows(&self, col: usize) -> impl Iterator<Item = usize> + '_ {
        let close = self.close.column(col);
        (0..close.len()).filter(move |&row| close[row] != NA_I32)
    }

    /// The volume of a cell with a bar.
    pub fn volume_at(&self, row: usize, col: usize) -> i64 {
        let volume = self.volume.get(row, col);
        debug_assert_ne!(volume, NA_I64);
        volume
    }
}

/// Cells to put on a version's grids: in one column, stock by stock, each one's where its place says.
pub struct Pieces<'a> {
    pub cells: Grids,
    /// The version's row of each day a place can name; None: the version does not have the day.
    pub days: &'a [Option<usize>],
    pub places: Vec<Place>,
}

/// One stock's place: its column in the version, the days its cells are of and where these are.
pub struct Place {
    pub col: usize,
    pub days: Range<usize>,
    pub cells: Range<usize>,
}

/// One field of the version with the pieces' cells.
fn pieced<T: GridElement>(
    (store, rows, (days, cols)): (Option<&Store>, &[usize], (usize, usize)),
    name: &str,
    fill: T,
    cells: Matrix<T>,
    (to, places): (&[Option<usize>], &[Place]),
) -> wq_store::Result<Matrix<T>> {
    let mut out = match store {
        Some(store) => laid(store, name, rows, days, cols)?,
        None => Matrix::filled(days, cols, fill),
    };
    for place in places {
        let (from, column) = (&cells.column(0)[place.cells.clone()], out.column_mut(place.col));
        for (&value, row) in from.iter().zip(&to[place.days.clone()]) {
            if let Some(row) = *row {
                column[row] = value;
            }
        }
    }
    Ok(out)
}

/// One base field on the new grid: the fill everywhere, the base's cells where they land.
fn laid<T: GridElement>(
    store: &Store,
    name: &str,
    rows: &[usize],
    days: usize,
    cols: usize,
) -> wq_store::Result<Matrix<T>> {
    let field = store.field::<T>(name)?;
    let base = field.matrix(0..rows.len())?;
    let mut out = Matrix::filled(days, cols, field.fill());
    for col in 0..base.cols() {
        let (from, to) = (base.column(col), out.column_mut(col));
        for (row, &value) in from.iter().enumerate() {
            to[rows[row]] = value;
        }
    }
    Ok(out)
}
