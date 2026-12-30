//! The version's raw grids after the merge: the base's cells laid on the new calendar and code axis, then the merged
//! days' bars and status rows written in. The checks and derived fields read the whole of most fields; the others
//! ([`Years`]) stay in the base's files but for the years written to.

use std::ops::Range;

use wq_store::fields::{NA_I32, NA_I64, PRECLOSE_NONE, PRECLOSE_SOURCED};
use wq_store::{Field, GridElement, Matrix, Store};

use super::snapshot::{Bar, Status};
use super::years::Years;

/// The raw fields of a version (the derived ones come from derive).
pub struct Grids {
    pub open: Years<i32>,
    pub high: Matrix<i32>,
    pub low: Matrix<i32>,
    pub close: Matrix<i32>,
    pub preclose: Matrix<i32>,
    pub preclose_source: Matrix<i8>,
    pub volume: Years<i64>,
    pub amount: Years<f64>,
    pub turn: Years<f64>,
    pub tradestatus: Matrix<i8>,
    pub st: Matrix<i8>,
}

/// No daily_status row (tradestatus and st).
pub const NO_ROW: i8 = -1;

/// The version's calendar and number of columns, and its row of each of the base's days. A base column keeps its place
/// (the axis only grows at its end).
#[derive(Clone, Copy)]
pub struct Onto<'a> {
    pub rows: &'a [usize],
    pub calendar: &'a [i32],
    pub cols: usize,
}

/// One field's cells.
pub trait Cells<T>: Sized {
    /// The base's cells where they land, the fill everywhere else.
    fn laid(store: &Store, name: &str, onto: Onto) -> wq_store::Result<Self>;
    /// The fill everywhere.
    fn empty(onto: Onto, fill: T) -> Self;
    fn get(&self, row: usize, col: usize) -> T;
    fn set(&mut self, row: usize, col: usize, value: T);
}

impl<T: GridElement> Cells<T> for Matrix<T> {
    fn laid(store: &Store, name: &str, onto: Onto) -> wq_store::Result<Matrix<T>> {
        let shape = (onto.calendar.len(), onto.cols);
        laid(&store.field(name)?, 0..onto.rows.len(), shape, |at| onto.rows[at])
    }

    fn empty(onto: Onto, fill: T) -> Matrix<T> {
        Matrix::filled(onto.calendar.len(), onto.cols, fill)
    }

    fn get(&self, row: usize, col: usize) -> T {
        self.get(row, col)
    }

    fn set(&mut self, row: usize, col: usize, value: T) {
        self.set(row, col, value);
    }
}

impl Grids {
    /// The base's raw grids on the version's.
    pub fn read(store: &Store, onto: Onto) -> wq_store::Result<Grids> {
        Ok(Grids {
            open: Cells::laid(store, "open", onto)?,
            high: Cells::laid(store, "high", onto)?,
            low: Cells::laid(store, "low", onto)?,
            close: Cells::laid(store, "close", onto)?,
            preclose: Cells::laid(store, "preclose", onto)?,
            preclose_source: Cells::laid(store, "preclose_source", onto)?,
            volume: Cells::laid(store, "volume", onto)?,
            amount: Cells::laid(store, "amount", onto)?,
            turn: Cells::laid(store, "turn", onto)?,
            tradestatus: Cells::laid(store, "tradestatus", onto)?,
            st: Cells::laid(store, "st", onto)?,
        })
    }

    /// Grids of days rows and cols columns without a cell filled.
    pub fn empty(days: usize, cols: usize) -> Grids {
        Grids {
            open: Years::filled(days, cols, NA_I32),
            high: Matrix::filled(days, cols, NA_I32),
            low: Matrix::filled(days, cols, NA_I32),
            close: Matrix::filled(days, cols, NA_I32),
            preclose: Matrix::filled(days, cols, NA_I32),
            preclose_source: Matrix::filled(days, cols, PRECLOSE_NONE),
            volume: Years::filled(days, cols, NA_I64),
            amount: Years::filled(days, cols, f64::NAN),
            turn: Years::filled(days, cols, f64::NAN),
            tradestatus: Matrix::filled(days, cols, NO_ROW),
            st: Matrix::filled(days, cols, NO_ROW),
        }
    }

    /// Grids of a calendar's days and cols columns without a cell filled, for a version.
    pub fn blank(calendar: &[i32], cols: usize) -> Grids {
        let rows = &[];
        let onto = Onto { rows, calendar, cols };
        let pieces = Pieces {
            cells: Grids::empty(0, 1),
            days: &[],
            places: Vec::new(),
        };
        Grids::with(None, onto, pieces).expect("no version to read")
    }

    /// store's grids (None: empty ones) on the version's, with pieces put on them; each field of the pieces' cells goes
    /// as it is put down.
    pub fn with(store: Option<&Store>, onto: Onto, pieces: Pieces) -> wq_store::Result<Grids> {
        let (on, Pieces { cells, days, places }) = ((store, onto), pieces);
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
fn pieced<T: GridElement, C: Cells<T>>(
    (store, onto): (Option<&Store>, Onto),
    name: &str,
    fill: T,
    cells: C,
    (to, places): (&[Option<usize>], &[Place]),
) -> wq_store::Result<C> {
    let mut out = match store {
        Some(store) => C::laid(store, name, onto)?,
        None => C::empty(onto, fill),
    };
    for place in places {
        for (cell, row) in place.cells.clone().zip(&to[place.days.clone()]) {
            if let Some(row) = *row {
                out.set(row, place.col, cells.get(cell, 0));
            }
        }
    }
    Ok(out)
}

/// The base's rows stored of a field on shape's days and columns, the n-th of them on row to(n), the fill everywhere
/// else.
pub fn laid<T: GridElement>(
    base: &Field<T>,
    stored: Range<usize>,
    (days, cols): (usize, usize),
    to: impl Fn(usize) -> usize,
) -> wq_store::Result<Matrix<T>> {
    let cells = base.matrix(stored)?;
    let mut out = Matrix::filled(days, cols, base.fill());
    for col in 0..cells.cols() {
        let column = out.column_mut(col);
        for (at, &value) in cells.column(col).iter().enumerate() {
            column[to(at)] = value;
        }
    }
    Ok(out)
}
