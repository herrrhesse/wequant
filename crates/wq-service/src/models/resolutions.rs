//! The request and result types of wequant/service/resolutions.py's data_resolve_list, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// Entries, filtered and paged.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ResolveListRequest {
    #[serde(default = "ResolveListRequest::default_limit")]
    #[schemars(range(min = 1, max = 500))]
    pub limit: i64,
    #[serde(default)]
    #[schemars(range(min = 0))]
    pub offset: i64,
    #[serde(default)]
    pub code: Option<Code>,
    #[serde(default)]
    #[schemars(extend("x-check" = "iso_date"))]
    pub date: Option<Date>,
    /// A conflict kind, e.g. price_mismatch.
    #[serde(default)]
    pub kind: Option<String>,
    /// A group, e.g. D11-B.
    #[serde(default)]
    pub category: Option<String>,
    /// First date of a range.
    #[serde(default)]
    #[schemars(extend("x-check" = "iso_date"))]
    pub start: Option<Date>,
    /// Last date of a range.
    #[serde(default)]
    #[schemars(extend("x-check" = "iso_date"))]
    pub end: Option<Date>,
    #[serde(default)]
    pub status: Option<ResolutionStatus>,
}

impl ResolveListRequest {
    pub(crate) fn default_limit() -> i64 {
        100
    }
}

impl Default for ResolveListRequest {
    fn default() -> Self {
        ResolveListRequest {
            limit: ResolveListRequest::default_limit(),
            offset: 0,
            code: None,
            date: None,
            kind: None,
            category: None,
            start: None,
            end: None,
            status: None,
        }
    }
}

/// Entries in file order (date, code, kind), and the counts of all that match.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ResolvePage {
    pub total: i64,
    pub offset: i64,
    pub limit: i64,
    pub counts: Vec<StatusCount>,
    pub rows: Vec<Resolution>,
}

/// Entries of one category in one status.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct StatusCount {
    pub category: String,
    pub status: String,
    pub entries: i64,
}

/// One entry of the resolutions file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Resolution {
    pub code: String,
    pub date: Date,
    pub kind: String,
    pub fields: Vec<String>,
    pub take: String,
    /// take corrected: field -> value in store units (prices in 厘).
    pub values: IndexMap<String, Option<IntOrFloat>>,
    pub category: String,
    pub level: AnomalyLevel,
    pub verifications: Vec<String>,
    pub evidence: String,
    pub status: ResolutionStatus,
    pub approval: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum ResolutionStatus {
    Proposed,
    Approved,
    Rejected,
}
