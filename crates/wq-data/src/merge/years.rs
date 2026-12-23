//! A field the merge reads few cells of, held as its files are: year by year. A year whose days are all the base's is
//! the base's own file, neither read nor written again, until a cell of it is set.

use std::ops::Range;

use wq_store::{Field, GridElement, Matrix, Store, year_ranges};

use super::grid::{Cells, Onto, laid};

pub struct Years<T> {
    base: Option<Field<T>>,
    years: Vec<Year<T>>,
    cols: usize,
}

struct Year<T> {
    /// The version's rows of its days.
    days: Range<usize>,
    /// The base's row of the first of them; read only where the cells are the base's.
    stored: usize,
    /// None: the base's.
    cells: Option<Matrix<T>>,
}

impl<T: GridElement> Years<T> {
    /// Every cell value, in one part of so many days.
    pub fn filled(days: usize, cols: usize, value: T) -> Years<T> {
        Years {
            base: None,
            years: vec![Year::filled(0..days, cols, value)],
            cols,
        }
    }

    /// Each year's cells for the writer; None: as the base has them.
    pub fn parts(&self) -> Vec<Option<&Matrix<T>>> {
        self.years.iter().map(|year| year.cells.as_ref()).collect()
    }

    /// The part row is in.
    fn at(&self, row: usize) -> usize {
        self.years.partition_point(|year| year.days.end <= row)
    }

    fn base(&self) -> &Field<T> {
        self.base.as_ref().expect("a year of the base")
    }
}

impl<T: GridElement> Year<T> {
    fn filled(days: Range<usize>, cols: usize, value: T) -> Year<T> {
        Year {
            stored: 0,
            cells: Some(Matrix::filled(days.len(), cols, value)),
            days,
        }
    }
}

impl<T: GridElement> Cells<T> for Years<T> {
    fn laid(store: &Store, name: &str, onto: Onto) -> wq_store::Result<Years<T>> {
        let base = store.field(name)?;
        let stored = |row: usize| onto.rows.partition_point(|&to| to < row);
        let years = year_ranges(onto.calendar).into_iter().map(|(_, days)| {
            let stored = stored(days.start)..stored(days.end);
            let to = |at| onto.rows[stored.start + at] - days.start;
            let with_others = stored.len() < days.len();
            let cells = with_others.then(|| laid(&base, stored.clone(), (days.len(), onto.cols), to));
            Ok(Year {
                cells: cells.transpose()?,
                stored: stored.start,
                days,
            })
        });
        Ok(Years {
            years: years.collect::<wq_store::Result<_>>()?,
            base: Some(base),
            cols: onto.cols,
        })
    }

    fn empty(onto: Onto, fill: T) -> Years<T> {
        let years = year_ranges(onto.calendar).into_iter();
        Years {
            base: None,
            years: years.map(|(_, days)| Year::filled(days, onto.cols, fill)).collect(),
            cols: onto.cols,
        }
    }

    fn get(&self, row: usize, col: usize) -> T {
        let year = &self.years[self.at(row)];
        let within = row - year.days.start;
        match &year.cells {
            Some(cells) => cells.get(within, col),
            None => self.base().get(year.stored + within, col),
        }
    }

    fn set(&mut self, row: usize, col: usize, value: T) {
        let at = self.at(row);
        if self.years[at].cells.is_none() {
            let (from, days) = (self.years[at].stored, self.years[at].days.len());
            let cells = laid(self.base(), from..from + days, (days, self.cols), |at| at);
            self.years[at].cells = Some(cells.expect("days of the base"));
        }
        let year = &mut self.years[at];
        let cells = year.cells.as_mut().expect("just put there");
        cells.set(row - year.days.start, col, value);
    }
}
