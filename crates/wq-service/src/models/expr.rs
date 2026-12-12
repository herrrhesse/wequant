//! The request and result types of wequant/service/expr.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// A signal expression in canonical form.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ExprRequest {
    /// Canonical form as JSON text, e.g. '["MA","adj_close",20]' or '"close"'.
    pub form: String,
}

/// A valid expression's canonical key and kind.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ExprCheck {
    /// Canonical compact JSON: what results are cached and archived by.
    pub key: String,
    /// num for a number, bool for a condition (1.0/0.0).
    pub kind: ExprKind,
}

/// A form evaluated for a few codes over a date range.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-after" = "start_not_after_end"))]
pub struct EvalRequest {
    /// Canonical form as JSON text, e.g. '["MA","adj_close",20]' or '"close"'.
    pub form: String,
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
}

/// The form's value in each cell, as values.value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct EvalResult {
    pub data_version: i64,
    /// The version's display name, YYYYMMDD.N: its last trade date, then which version of that day.
    pub data_version_name: String,
    pub key: String,
    pub kind: ExprKind,
    pub rows: Vec<Row>,
}
