//! data bars (wequant/service/bars.py): panel fields of a few codes over a date range, as an expression reads them.

use wq_core::expr;
use wq_core::panel::{Load, Panel, PanelError};

use super::data::{epoch_days, names_of, open};
use super::homes::home;
use super::panel::{cells, of_panel};
use crate::Context;
use crate::models::{Bars, BarsRequest};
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
    let rows = of_panel(&home, &store, [Some("codes"), None], |store| {
        let panel = Panel::load(store, load)?;
        let grids = request
            .fields
            .iter()
            .map(|field| Ok((field.as_str(), expr::field(&panel, field.as_str())?)));
        let grids: Vec<_> = grids.collect::<Result<_, PanelError>>()?;
        Ok(cells(&panel, &grids, 0)?)
    })?;
    Ok(Bars {
        data_version: store.id() as i64,
        data_version_name: store.doc().name.clone(),
        fields: request.fields,
        names: names_of(&home, &store, &codes)?,
        rows,
    })
}
