//! What an operation reads of a panel (wequant/service/base.py's open_panel, rows.py): its cells as result rows, and
//! the refusal where it has no such stock or day.

use std::path::Path;

use wq_core::expr::{EvalError, Grid};
use wq_core::panel::{Panel, PanelError};
use wq_store::Store;
use wq_store::fields::{NOT_LISTED, SUSPENDED, TRADED};

use super::data::{day_of, not_found, reading};
use crate::models::{Row, RowStatus};
use crate::operations::Answer;
use crate::types::Loc;

/// What read gives of a panel of store; NOT_FOUND where the version has no such stock (at code in the request) or the
/// range no trading day (at day).
pub(super) fn of_panel<T>(
    home: &Path,
    store: &Store,
    [code_at, day_at]: [Option<&str>; 2],
    read: impl Fn(&Store) -> Result<T, EvalError>,
) -> Answer<T> {
    let found = reading(home, store, |store| match read(store) {
        Err(EvalError::Panel(PanelError::Store(error))) => Err(error),
        done => Ok(done),
    })?;
    found.map_err(|error| {
        let EvalError::Panel(PanelError::NotInPanel { code, message }) = error else {
            unreachable!("a checked request and a checked tree: {error}");
        };
        let at = if code == "unknown_code" { code_at } else { day_at };
        not_found(code, message, at.map(Loc::from).into_iter().collect())
    })
}

/// One row per cell from the panel's row first on, code by code in the panel's order, each by date.
pub(super) fn cells(panel: &Panel, grids: &[(&str, Grid)], first: usize) -> Result<Vec<Row>, PanelError> {
    let status = panel.status()?;
    let days = panel.dates().len();
    let mut rows = Vec::with_capacity(panel.codes().len() * (days - first));
    for (col, code) in panel.codes().iter().enumerate() {
        for t in first..days {
            rows.push(Row {
                date: day_of(panel.dates()[t]),
                code: code.clone(),
                status: status_of(status.get(t, col)),
                values: grids
                    .iter()
                    .map(|(name, grid)| (name.to_string(), finite(grid.view()[[t, col]])))
                    .collect(),
            });
        }
    }
    Ok(rows)
}

/// A value as an answer gives it: null for NaN and the infinities.
pub(super) fn finite(value: f64) -> Option<f64> {
    Some(value).filter(|value| value.is_finite())
}

fn status_of(status: i8) -> RowStatus {
    match status {
        NOT_LISTED => RowStatus::NotListed,
        TRADED => RowStatus::Traded,
        SUSPENDED => RowStatus::Suspended,
        _ => RowStatus::Missing,
    }
}
