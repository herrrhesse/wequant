//! data index-bars (wequant/service/index_bars.py): the daily bars of a few indexes, with each day's change.

use wq_store::fields::{INDEX_BARS, PRICE_SCALE};
use wq_store::{Code, Store, code_str};

use super::data::{day_of, open, reading, within};
use super::homes::home;
use crate::Context;
use crate::models::{IndexBar, IndexBars, IndexBarsRequest};
use crate::operations::Answer;

/// Each index's bars in the range, by code then date; the first of them changes from the stored day before it.
pub fn data_index_bars(request: IndexBarsRequest, context: &Context) -> Answer<IndexBars> {
    let (home, _) = home(context)?;
    let store = open(&home, request.data_version)?;
    let rows = reading(&home, &store, |store| bars(store, &request))?;
    let without = |code: &String| rows.iter().all(|row| row.code != *code);
    let missing = request
        .codes
        .iter()
        .map(|code| code.0.clone())
        .filter(without)
        .collect();
    Ok(IndexBars {
        data_version: store.id() as i64,
        data_version_name: store.doc().name.clone(),
        rows,
        missing,
    })
}

/// The requested rows of meta/index_bars, which holds them by code then date.
fn bars(store: &Store, request: &IndexBarsRequest) -> wq_store::Result<Vec<IndexBar>> {
    let table = store.table(INDEX_BARS.role)?;
    let (codes, dates) = (table.column::<Code>("code")?, table.column::<i32>("date")?);
    let (open, high) = (table.column::<i32>("open")?, table.column::<i32>("high")?);
    let (low, close) = (table.column::<i32>("low")?, table.column::<i32>("close")?);
    let (volume, amount) = (table.column::<i64>("volume")?, table.column::<f64>("amount")?);
    let points = |stored: i32| f64::from(stored) / PRICE_SCALE;
    let mut rows = Vec::new();
    for k in 0..table.rows() {
        let code = code_str(&codes[k]);
        if !request.codes.iter().any(|asked| asked.as_str() == code) {
            continue;
        }
        let date = day_of(dates[k]);
        if !within(date, request.start, request.end) {
            continue;
        }
        let before = (k > 0 && codes[k - 1] == codes[k]).then(|| f64::from(close[k - 1]));
        rows.push(IndexBar {
            code: code.to_string(),
            date,
            open: points(open[k]),
            high: points(high[k]),
            low: points(low[k]),
            close: points(close[k]),
            volume: volume[k],
            amount: amount[k],
            change: before.map(|before| f64::from(close[k]) / before - 1.0),
        });
    }
    Ok(rows)
}
