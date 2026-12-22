//! data bars (wequant/service/bars.py, rows.py): panel fields of a few codes over a date range, as an expression reads
//! them.

use wq_core::expr;
use wq_core::panel::{Load, Panel, PanelError};
use wq_store::Store;
use wq_store::fields::{NOT_LISTED, SUSPENDED, TRADED};

use super::data::{day_of, epoch_days, names_of, not_found, open, reading};
use super::homes::home;
use crate::Context;
use crate::models::{BarField, Bars, BarsRequest, Row, RowStatus};
use crate::operations::Answer;

/// The panel's values for the request's codes and days, and the stocks' names today.
pub fn data_bars(request: BarsRequest, context: &Context) -> Answer<Bars> {
    let (home, _) = home(context)?;
    let store = open(&home, request.data_version)?;
    let codes: Vec<String> = request.codes.iter().map(|code| code.0.clone()).collect();
    let load = Load {
        start: request.start.map(epoch_days),
        end: request.end.map(epoch_days),
        codes: Some(&codes),
        ..Load::default()
    };
    let rows = reading(&home, &store, |store| match rows(store, load, &request.fields) {
        Err(PanelError::Store(error)) => Err(error),
        done => Ok(done),
    })?;
    let rows = rows.map_err(|error| {
        let PanelError::NotInPanel { code, message } = error else {
            unreachable!("a request's codes are distinct and its fields the panel's: {error}");
        };
        let loc = if code == "unknown_code" {
            vec!["codes".into()]
        } else {
            vec![]
        };
        not_found(code, message, loc)
    })?;
    Ok(Bars {
        data_version: store.id() as i64,
        data_version_name: store.doc().name.clone(),
        fields: request.fields,
        names: names_of(&home, &store, &codes)?,
        rows,
    })
}

/// One row per cell, code by code in the request's order, each by date.
fn rows(store: &Store, load: Load<'_>, fields: &[BarField]) -> Result<Vec<Row>, PanelError> {
    let panel = Panel::load(store, load)?;
    let grids = fields
        .iter()
        .map(|field| Ok((field.as_str(), expr::field(&panel, field.as_str())?)));
    let grids: Vec<_> = grids.collect::<Result<_, PanelError>>()?;
    let status = panel.status()?;
    let mut rows = Vec::with_capacity(panel.codes().len() * panel.dates().len());
    for (col, code) in panel.codes().iter().enumerate() {
        for (t, &day) in panel.dates().iter().enumerate() {
            let value = |grid: &expr::Grid<'_>| Some(grid.view()[[t, col]]).filter(|value| value.is_finite());
            rows.push(Row {
                date: day_of(day),
                code: code.clone(),
                status: status_of(status.get(t, col)),
                values: grids
                    .iter()
                    .map(|(name, grid)| (name.to_string(), value(grid)))
                    .collect(),
            });
        }
    }
    Ok(rows)
}

fn status_of(status: i8) -> RowStatus {
    match status {
        NOT_LISTED => RowStatus::NotListed,
        TRADED => RowStatus::Traded,
        SUSPENDED => RowStatus::Suspended,
        _ => RowStatus::Missing,
    }
}
