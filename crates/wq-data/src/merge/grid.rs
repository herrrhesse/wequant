//! The version's raw grids after the merge: the base's cells laid on the new calendar and code axis, then the merged
//! days' bars and status rows written in.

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

    /// The cells of these rows and columns, in the order given; each old grid goes as its new one is made.
    pub fn picked(self, rows: &[usize], cols: &[usize]) -> Grids {
        Grids {
            open: picked(self.open, rows, cols),
            high: picked(self.high, rows, cols),
            low: picked(self.low, rows, cols),
            close: picked(self.close, rows, cols),
            preclose: picked(self.preclose, rows, cols),
            preclose_source: picked(self.preclose_source, rows, cols),
            volume: picked(self.volume, rows, cols),
            amount: picked(self.amount, rows, cols),
            turn: picked(self.turn, rows, cols),
            tradestatus: picked(self.tradestatus, rows, cols),
            st: picked(self.st, rows, cols),
        }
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

fn picked<T: GridElement>(from: Matrix<T>, rows: &[usize], cols: &[usize]) -> Matrix<T> {
    let mut data = Vec::with_capacity(rows.len() * cols.len());
    for &col in cols {
        let column = from.column(col);
        data.extend(rows.iter().map(|&row| column[row]));
    }
    Matrix::new(rows.len(), cols.len(), data)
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
