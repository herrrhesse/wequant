//! The request and result types of wequant/service/bars.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// Panel fields of a few codes over a date range.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-after" = "start_not_after_end"))]
pub struct BarsRequest {
    /// Store version to read (default: the current one).
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub data_version: Option<i64>,
    /// Codes such as 600000.SH, in output order.
    #[schemars(length(min = 1), extend("x-check" = "distinct"))]
    pub codes: Vec<Code>,
    /// First day (default: the first trading day).
    #[serde(default)]
    pub start: Option<Date>,
    /// Last day (default: the last trading day).
    #[serde(default)]
    pub end: Option<Date>,
    /// Panel fields, in column order.
    #[serde(default = "BarsRequest::default_fields")]
    #[schemars(length(min = 1), extend("x-check" = "distinct"))]
    pub fields: Vec<BarField>,
}

impl BarsRequest {
    pub(crate) fn default_fields() -> Vec<BarField> {
        vec![
            BarField::Open,
            BarField::High,
            BarField::Low,
            BarField::Close,
            BarField::Preclose,
            BarField::Volume,
            BarField::Amount,
            BarField::AdjClose,
            BarField::LimitUpPrice,
            BarField::LimitDownPrice,
        ]
    }
}

/// Each cell's values: prices and amount in yuan, volume in shares, adj_* back-adjusted, masks 1.0/0.0.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Bars {
    pub data_version: i64,
    /// The version's display name, YYYYMMDD.N: its last trade date, then which version of that day.
    pub data_version_name: String,
    pub fields: Vec<BarField>,
    /// Each code's stock name today (newest store version); null when no source gave one.
    pub names: IndexMap<String, Option<String>>,
    pub rows: Vec<Row>,
}
