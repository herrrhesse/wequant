//! The request and result types of wequant/service/index_bars.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// Daily bars of a few indices over a date range.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct IndexBarsRequest {
    /// Store version to read (default: the current one).
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub data_version: Option<i64>,
    /// Index codes such as 000300.SH.
    #[schemars(length(min = 1), extend("x-check" = "distinct"))]
    pub codes: Vec<Code>,
    #[serde(default)]
    pub start: Option<Date>,
    #[serde(default)]
    pub end: Option<Date>,
}

/// The days of each index in the range, by code then date; codes without rows are listed apart.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct IndexBars {
    pub data_version: i64,
    pub data_version_name: String,
    pub rows: Vec<IndexBar>,
    /// Codes the version has no bar of in the range.
    pub missing: Vec<String>,
}

/// One index day: prices in index points, volume in shares, amount in yuan.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct IndexBar {
    pub code: String,
    pub date: Date,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: i64,
    pub amount: f64,
    /// close over the index's previous stored close, minus 1; null on its first stored day.
    pub change: Option<f64>,
}
