//! The request and result types of wequant/service/calendar.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// Trading days within [start, end].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct CalendarRequest {
    /// Store version to read (default: the current one).
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub data_version: Option<i64>,
    /// First day (default: the first trading day).
    #[serde(default)]
    #[schemars(extend("x-check" = "iso_date"))]
    pub start: Option<Date>,
    /// Last day (default: the last trading day).
    #[serde(default)]
    #[schemars(extend("x-check" = "iso_date"))]
    pub end: Option<Date>,
}

/// A store version's trading days.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Calendar {
    pub data_version: i64,
    /// The version's display name, YYYYMMDD.N: its last trade date, then which version of that day.
    pub data_version_name: String,
    /// The version's first trading day, whatever the range; null: an empty calendar.
    pub first: Option<Date>,
    /// Its last trading day.
    pub last: Option<Date>,
    /// The trading days in the range, ascending.
    pub dates: Vec<Date>,
}
