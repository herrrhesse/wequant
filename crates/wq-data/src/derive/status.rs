//! status: a cell's day status by the first rule that matches (wequant.panel.status.classify).

use wq_store::Matrix;
use wq_store::fields::{MISSING, NOT_LISTED, SUSPENDED, TRADED};

use super::{Inputs, row_after, row_on_or_after};

/// A bar: traded; else daily_status suspended: suspended; else daily_status traded or a dropped bar: missing; else
/// inside the code's data span (first_date to last_date): suspended; else not listed.
pub fn status(inputs: &Inputs) -> Matrix<i8> {
    let (rows, cols) = inputs.shape();
    let mut dropped = Matrix::filled(rows, cols, false);
    for &(row, col) in &inputs.dropped {
        dropped.set(row, col, true);
    }
    let mut status = Matrix::filled(rows, cols, NOT_LISTED);
    for (col, listed) in inputs.securities.iter().enumerate() {
        let Some(listed) = listed else { continue };
        let span = row_on_or_after(&inputs.calendar, listed.first_date)..row_after(&inputs.calendar, listed.last_date);
        for row in 0..rows {
            let reported = inputs.tradestatus.get(row, col);
            let value = if inputs.bar(row, col) {
                TRADED
            } else if reported == 0 {
                SUSPENDED
            } else if reported == 1 || dropped.get(row, col) {
                MISSING
            } else if span.contains(&row) {
                SUSPENDED
            } else {
                NOT_LISTED
            };
            status.set(row, col, value);
        }
    }
    status
}
