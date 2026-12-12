//! The request and result types of wequant/service/indicators.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// Every indicator, with the days the store version has for it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct IndicatorsRequest {
    /// Store version to read (default: the current one).
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub data_version: Option<i64>,
}

/// The indicators: fields first, then the common indicators built from them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Indicators {
    /// The store version the days are read from; null: no data.
    pub data_version: Option<i64>,
    pub data_version_name: Option<String>,
    pub rows: Vec<Indicator>,
}

/// One indicator a condition or a factor can use.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Indicator {
    /// A field name (close, board@main, member@000300.SH) or a common indicator's id (change_20).
    pub id: String,
    /// Its expression form, to write into a condition or a factor; a field's is its name.
    pub form: IndicatorForm,
    /// Chinese name.
    pub label: String,
    /// yuan, shares, fraction (0.05 is 5%), ratio, trading_days or bool.
    pub unit: IndicatorUnit,
    /// labels.indicator_categories gives the Chinese.
    pub category: IndicatorCategory,
    /// One Chinese sentence.
    pub help: String,
    pub kind: ExprKind,
    /// False: a planned field the expressions cannot read yet; see reason.
    pub available: bool,
    /// Why it is not available, one Chinese sentence for the page (F-31); null when it is.
    pub reason: Option<String>,
    /// Empty until the BaoStock merge (S2.4b) fills its table, e.g. ST and the turnover rate.
    pub needs_merge: bool,
    /// An older index's membership: still read, no longer updated.
    pub legacy: bool,
    /// The first day the data has a value for it; null: none (or no data).
    pub first: Option<Date>,
    pub last: Option<Date>,
}
