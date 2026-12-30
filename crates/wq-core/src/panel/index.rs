//! An index as a panel of its own, so that a formula reads the index's bars as it reads a stock's.

use wq_store::fields::{MISSING, TRADED};
use wq_store::{Matrix, views};

use super::{Grids, Panel, RAW_FIELDS, Result};

impl<'s> Panel<'s> {
    /// The panel of an index on this one's days: one column, in points, with a factor of 1. It has the fields of its
    /// bars and no other, and is read whole. None when the data has no bar of it on these days.
    pub fn of_index(&self, code: &str) -> Result<Option<Panel<'s>>> {
        let field = |name| views::index_field(self.store, code, self.rows.clone(), name);
        let close = field("close")?;
        if close.iter().all(|close| close.is_nan()) {
            return Ok(None);
        }
        let days = close.len();
        let column = |values: Vec<f64>| Matrix::from_columns(days, 1, |_, cells| cells.copy_from_slice(&values));
        let grids = Grids::default();
        for (name, grid) in RAW_FIELDS.iter().zip(&grids.raw) {
            let values = match *name {
                "preclose" => closes_before(&close),
                "turn" => vec![f64::NAN; days],
                _ => field(name)?,
            };
            let _ = grid.set(column(values));
        }
        let _ = grids.factor.set(column(vec![1.0; days]));
        let traded = |row: usize| if close[row].is_nan() { MISSING } else { TRADED };
        let _ = grids.status.set(Matrix::from_columns(days, 1, |_, cells| {
            (0..days).for_each(|row| cells[row] = traded(row));
        }));
        Ok(Some(Panel {
            store: self.store,
            rows: self.rows.clone(),
            cols: Vec::new(),
            codes: vec![code.to_string()],
            held: Vec::new(),
            excluded: Vec::new(),
            following: self.following,
            grids,
        }))
    }
}

/// The close of the bar before each one; NaN for the first, and on a day without a bar.
fn closes_before(close: &[f64]) -> Vec<f64> {
    let mut last = f64::NAN;
    let before = close.iter().map(|&close| match close.is_nan() {
        true => f64::NAN,
        false => std::mem::replace(&mut last, close),
    });
    before.collect()
}
