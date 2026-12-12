//! The request and result types of wequant/service/securities.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// Codes matching query, in code order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct SecuritiesRequest {
    /// Store version to read (default: the current one).
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub data_version: Option<i64>,
    /// A code prefix (600, 600000, 600000.SH; any case) or part of a name; empty: every code.
    #[serde(default)]
    pub query: String,
    #[serde(default = "SecuritiesRequest::default_limit")]
    #[schemars(range(min = 1, max = 100))]
    pub limit: i64,
}

impl SecuritiesRequest {
    pub(crate) fn default_limit() -> i64 {
        20
    }
}

impl Default for SecuritiesRequest {
    fn default() -> Self {
        SecuritiesRequest {
            data_version: Default::default(),
            query: Default::default(),
            limit: SecuritiesRequest::default_limit(),
        }
    }
}

/// The first limit matches and how many there are.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Securities {
    pub data_version: i64,
    /// The version's display name, YYYYMMDD.N: its last trade date, then which version of that day.
    pub data_version_name: String,
    pub total: i64,
    pub rows: Vec<SecurityRow>,
}

/// One listed or delisted code.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct SecurityRow {
    pub code: String,
    /// null until a source provides names.
    pub name: Option<String>,
    pub exchange: String,
    pub board: String,
    pub first_date: Date,
    pub last_date: Date,
}
