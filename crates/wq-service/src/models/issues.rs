//! The request and result types of wequant/service/issues.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// data_issues rows to list, by exact match on each given filter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct IssuesRequest {
    /// Store version to read (default: the current one).
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub data_version: Option<i64>,
    /// Affected table, e.g. bars.
    #[serde(default)]
    pub table: Option<String>,
    /// Issue kind, e.g. limit_breach.
    #[serde(default)]
    pub kind: Option<String>,
    /// Affected codes; data_issues keeps a malformed code as found.
    #[serde(default)]
    pub codes: Option<Vec<String>>,
    /// First day.
    #[serde(default)]
    pub start: Option<Date>,
    /// Last day.
    #[serde(default)]
    pub end: Option<Date>,
    /// Rows to return at most; total and counts cover every match.
    #[serde(default = "IssuesRequest::default_limit")]
    #[schemars(range(min = 0))]
    pub limit: i64,
}

impl IssuesRequest {
    pub(crate) fn default_limit() -> i64 {
        100
    }
}

impl Default for IssuesRequest {
    fn default() -> Self {
        IssuesRequest {
            data_version: Default::default(),
            table: Default::default(),
            kind: Default::default(),
            codes: Default::default(),
            start: Default::default(),
            end: Default::default(),
            limit: IssuesRequest::default_limit(),
        }
    }
}

/// The matching rows: their total, their counts and the first limit of them by (table, code, date, kind).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Issues {
    pub data_version: i64,
    /// The version's display name, YYYYMMDD.N: its last trade date, then which version of that day.
    pub data_version_name: String,
    pub total: i64,
    pub counts: Vec<IssueCount>,
    pub rows: Vec<IssueRow>,
}

/// Matching rows of one (table, kind, action).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct IssueCount {
    pub table: String,
    pub kind: String,
    pub action: String,
    pub rows: i64,
}

/// One data_issues row; detail is its JSON text as stored.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct IssueRow {
    pub table: String,
    pub code: String,
    pub date: Date,
    pub kind: String,
    pub action: String,
    pub detail: Option<String>,
    pub source: String,
}
