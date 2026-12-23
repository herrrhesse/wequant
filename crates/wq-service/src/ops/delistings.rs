//! data delistings (wequant/service/delistings.py): every delisted code, how it is classified and on what basis, and
//! how a holding of it is treated.
//!
//! The kinds are the version's own, as a backtest uses them. Python classifies with the overrides file as it is now,
//! whichever version is asked for; the App says where that
//! file is not the one the current version was made with (overrides_pending).

use std::path::Path;

use indexmap::IndexMap;
use serde::de::DeserializeOwned;
use wq_core::account::{Execution, Treatment, treatment};
use wq_core::panel::{Delisted, Load, Panel, PanelError};
use wq_data::derive::overrides;
use wq_store::delistings::{self, BY, KINDS, OVERRIDES};
use wq_store::fields::PRICE_SCALE;
use wq_store::{Security, Store};

use super::data::{day_of, open, reading};
use super::homes::home;
use super::strategies::refused;
use crate::Context;
use crate::error::{Closed, closed};
use crate::json::{JsonValue, form_of};
use crate::models::{
    DelistingCounts, DelistingRow, DelistingTreatment, Delistings, DelistingsRequest, OverridesPending,
};
use crate::operations::Answer;
use crate::types::Date;

/// Every delisted code of the version by code, with the basis of its kind and the treatment under the execution.
pub fn data_delistings(request: DelistingsRequest, context: &Context) -> Answer<Delistings> {
    let (home, _) = home(context)?;
    let store = open(&home, request.data_version)?;
    let form = form_of(&JsonValue::of(&request.execution));
    let execution = Execution::from_form(&form).map_err(|error| refused(error, &["execution"]))?;
    let rows = reading(&home, &store, |store| match rows(store, &execution) {
        Err(PanelError::Store(error)) => Err(error),
        done => Ok(done.expect("a panel of every code and day")),
    })?;
    Ok(Delistings {
        data_version: store.id() as i64,
        data_version_name: store.doc().name.clone(),
        overrides: delistings::recorded(store.doc()).is_some(),
        overrides_pending: pending(&store),
        counts: counts(&rows),
        rows,
    })
}

fn rows(store: &Store, execution: &Execution) -> Result<Vec<DelistingRow>, PanelError> {
    let securities = store.securities()?;
    let panel = Panel::load(store, Load::default())?;
    let close = store.field::<i32>("close")?;
    let row = |delisted: Delisted| {
        let col = store
            .column_of(&panel.codes()[delisted.col])
            .expect("a code of the panel");
        let security = securities[col].as_ref().expect("a code of the panel");
        let li = delisted.last_bar.map(|bar| close.get(bar, col));
        row(store, security, &delisted, li, execution)
    };
    Ok(panel
        .delistings()?
        .into_iter()
        .map(row)
        .collect::<wq_store::Result<_>>()?)
}

/// li: the close of the last bar in 0.001 yuan.
fn row(
    store: &Store,
    security: &Security,
    delisted: &Delisted,
    li: Option<i32>,
    execution: &Execution,
) -> wq_store::Result<DelistingRow> {
    let invalid = |what: &str| wq_store::Error::Invalid(format!("{}: {what}", security.code));
    let basis = security.delisting.as_ref().expect("a delisted code");
    let delist_date = security.delist_date.as_deref();
    let (treatment, recovery) = treatment(delisted, execution);
    Ok(DelistingRow {
        code: security.code.clone(),
        name: security.name.clone(),
        delist_date: delist_date
            .map(|day| Date::parse(day).ok_or_else(|| invalid("its delisting date is no date")))
            .transpose()?,
        day: delisted.day.map(day_of),
        approximate: delisted.approximate,
        last_bar: delisted.last_bar.map(|bar| day_of(store.calendar()[bar])),
        last_close: li.map(|li| f64::from(li) / PRICE_SCALE),
        kind: choice(&basis.kind).ok_or_else(|| invalid("an unknown kind of delisting"))?,
        classified_by: choice(&basis.by).ok_or_else(|| invalid("an unknown basis of its delisting"))?,
        evidence: basis.evidence.clone(),
        source: basis.source.clone(),
        treatment: match treatment {
            Treatment::WriteDown => DelistingTreatment::WriteDown,
            Treatment::Exit => DelistingTreatment::Exit,
            Treatment::Hold => DelistingTreatment::Hold,
        },
        recovery,
    })
}

/// The choice a text names.
fn choice<T: DeserializeOwned>(text: &str) -> Option<T> {
    serde_json::from_value(text.into()).ok()
}

/// The rows by kind, treatment and basis, over every possible value, and the approximate ones.
fn counts(rows: &[DelistingRow]) -> DelistingCounts {
    fn by(values: &[&str], of: impl Iterator<Item = &'static str> + Clone) -> IndexMap<String, i64> {
        let count = |value: &str| of.clone().filter(|found| *found == value).count() as i64;
        values.iter().map(|value| (value.to_string(), count(value))).collect()
    }
    DelistingCounts {
        total: rows.len() as i64,
        kind: by(&KINDS, rows.iter().map(|row| row.kind.as_str())),
        treatment: by(
            &Treatment::ALL.map(Treatment::name),
            rows.iter().map(|row| row.treatment.as_str()),
        ),
        classified_by: by(&BY, rows.iter().map(|row| row.classified_by.as_str())),
        approximate: rows.iter().filter(|row| row.approximate).count() as i64,
    }
}

/// What the overrides file has that the current version was not made with. An older version's kinds never change, so
/// nothing is said of it.
fn pending(store: &Store) -> Option<OverridesPending> {
    if store.id() != store.manifest().current {
        return None;
    }
    let used = |bytes: Option<Vec<u8>>| delistings::digest(bytes.as_deref()) == delistings::recorded(store.doc());
    if delistings::overrides_bytes(store.root()).is_ok_and(used) {
        return None;
    }
    let (code, hint) = unusable_overrides(store.root()).unwrap_or_else(|| {
        let hint = format!("退市类型的覆盖文件 {OVERRIDES} 改过，这里还没有用上：下次更新数据时生效");
        ("changed".to_string(), hint)
    });
    Some(OverridesPending { code, hint })
}

/// Why no update can use the overrides file, a code and a hint; None where one can.
pub(super) fn unusable_overrides(root: &Path) -> Option<(String, String)> {
    match delistings::overrides_bytes(root).map(|bytes| overrides::parse(bytes.as_deref())) {
        Ok(Ok(_)) => None,
        Ok(Err(mistake)) => Some(("bad_file".to_string(), mistake.to_string())),
        Err(error) => Some(unread(error)),
    }
}

/// The code and hint of a file the system does not let be read, as every such file has them.
fn unread(error: wq_store::Error) -> (String, String) {
    let wq_store::Error::Io { path, source } = error else {
        unreachable!("only the system keeps the file from being read: {error}");
    };
    let refusal = closed(Closed::file(&path, source), vec![]);
    let detail = refusal
        .detail
        .into_iter()
        .next()
        .expect("a closed file's refusal has a detail");
    (detail.code, detail.hint.expect("and a hint"))
}
