//! A panel's numbers read one at a time, straight from the files: for who looks at a few stocks a day, as an account
//! does. A matrix of every stock's whole history takes 8 bytes a cell.

use std::collections::HashSet;

use wq_store::{Field, Matrix, views};

use super::Panel;
use super::error::Result;

/// The numbers of one of a panel's matrices, by the panel's row and column.
pub struct Reader<'p>(Numbers<'p>);

enum Numbers<'p> {
    Matrix(&'p Matrix<f64>),
    Stored(Stored<'p>),
}

struct Stored<'p> {
    of: Of,
    /// The calendar's row of the panel's first day, and the axis column of each of its stocks.
    first: usize,
    cols: &'p [usize],
    /// The cells that read as NaN.
    excluded: HashSet<(usize, usize)>,
}

enum Of {
    Price(Field<i32>),
    Amount(Field<f64>),
    /// The price, its state, and what stands for no limit.
    Limit(Field<i32>, Field<i8>, f64),
    /// By the panel's column: see [`views::factor_events`].
    Factor(Vec<Vec<(usize, f64)>>),
}

impl Reader<'_> {
    pub fn get(&self, row: usize, col: usize) -> f64 {
        match &self.0 {
            Numbers::Matrix(matrix) => matrix.get(row, col),
            Numbers::Stored(stored) => stored.get(row, col),
        }
    }
}

impl Stored<'_> {
    fn get(&self, row: usize, col: usize) -> f64 {
        if !self.excluded.is_empty() && self.excluded.contains(&(row, col)) {
            return f64::NAN;
        }
        let (day, stock) = (self.first + row, self.cols[col]);
        match &self.of {
            Of::Price(price) => views::to_yuan(price.get(day, stock)),
            Of::Amount(amount) => amount.get(day, stock),
            Of::Limit(price, state, free) => views::to_limit(price.get(day, stock), state.get(day, stock), *free),
            Of::Factor(events) => {
                let passed = events[col].partition_point(|&(from, _)| from <= day);
                passed.checked_sub(1).map_or(1.0, |last| events[col][last].1)
            }
        }
    }
}

impl<'p> From<&'p Matrix<f64>> for Reader<'p> {
    fn from(matrix: &'p Matrix<f64>) -> Reader<'p> {
        Reader(Numbers::Matrix(matrix))
    }
}

impl Panel<'_> {
    /// [`Panel::raw`] of a price field.
    pub fn read_price(&self, field: &str) -> Result<Reader<'_>> {
        self.reader(Of::Price(self.store.field(field)?))
    }

    /// [`Panel::raw`] of "amount".
    pub fn read_amount(&self) -> Result<Reader<'_>> {
        self.reader(Of::Amount(self.store.field("amount")?))
    }

    /// [`Panel::limit_up_price`].
    pub fn read_limit_up(&self) -> Result<Reader<'_>> {
        self.read_limit("limit_up", f64::INFINITY)
    }

    /// [`Panel::limit_down_price`].
    pub fn read_limit_down(&self) -> Result<Reader<'_>> {
        self.read_limit("limit_down", f64::NEG_INFINITY)
    }

    fn read_limit(&self, name: &str, free: f64) -> Result<Reader<'_>> {
        self.reader(Of::Limit(
            self.store.field(name)?,
            self.store.field("limit_state")?,
            free,
        ))
    }

    /// [`Panel::factor`].
    pub fn read_factor(&self) -> Result<Reader<'_>> {
        self.reader(Of::Factor(views::factor_events(self.store, &self.cols)?))
    }

    fn reader(&self, of: Of) -> Result<Reader<'_>> {
        // A day left out keeps its factor, and without one the notes need not be read.
        let cells = match of {
            Of::Factor(_) => &[],
            _ if self.excluded.is_empty() => &[],
            _ => self.anomalies()?,
        };
        let excluded = cells.iter().filter(|cell| cell.excluded);
        Ok(Reader(Numbers::Stored(Stored {
            of,
            first: self.rows.start,
            cols: &self.cols,
            excluded: excluded.map(|cell| (cell.row, cell.col)).collect(),
        })))
    }
}
