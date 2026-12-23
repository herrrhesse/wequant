//! The request and result types of wequant/service/delistings.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// The delisted codes of a store version, treated under an execution block.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct DelistingsRequest {
    /// Store version to read (default: the current one).
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub data_version: Option<i64>,
    #[serde(default)]
    pub execution: ExecutionSpec,
}

/// Every delisted code of the store version, with its basis and treatment, and the counts a page leads with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Delistings {
    pub data_version: i64,
    /// The version's display name, YYYYMMDD.N: its last trade date, then which version of that day.
    pub data_version_name: String,
    /// An overrides file exists in the data root.
    pub overrides: bool,
    /// What the overrides file has that the version was not made with; left out when it is the same file, and for a
    /// version that is not the current one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub overrides_pending: Option<OverridesPending>,
    pub counts: DelistingCounts,
    pub rows: Vec<DelistingRow>,
}

/// An overrides file that is not the one the version was made with (the App's own model).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct OverridesPending {
    /// changed: the next update takes it; bad_file: it has a mistake, which stops the next update; no_access and
    /// file_in_use: the system does not let it be read now; hash_mismatch: its disk fails to give it.
    pub code: String,
    /// What it means, in one Chinese sentence for the user.
    pub hint: String,
}

/// The rows in total and by kind, treatment and classifier (every key, zeros included), and how many are
/// approximate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct DelistingCounts {
    pub total: i64,
    pub kind: IndexMap<String, i64>,
    pub treatment: IndexMap<String, i64>,
    pub classified_by: IndexMap<String, i64>,
    pub approximate: i64,
}

/// One delisted code.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct DelistingRow {
    pub code: String,
    pub name: Option<String>,
    /// The official delisting date; null until S2.3 provides it.
    pub delist_date: Option<Date>,
    /// The trading day at whose open a holding is handled; null: not yet in the calendar.
    pub day: Option<Date>,
    /// day comes from the data's last date, not the official one.
    pub approximate: bool,
    pub last_bar: Option<Date>,
    /// Yuan, unadjusted.
    pub last_close: Option<f64>,
    /// forced, merger, suspension or unknown.
    pub kind: DelistingKind,
    /// rule, or an override entry of the data root's overrides/delisting.toml.
    pub classified_by: ClassifiedBy,
    /// The override's evidence; null for the rule.
    pub evidence: Option<String>,
    /// Where the override's evidence comes from; null for the rule.
    pub source: Option<String>,
    pub treatment: DelistingTreatment,
    /// Share of the last close returned as cash; null when held.
    pub recovery: Option<f64>,
}
