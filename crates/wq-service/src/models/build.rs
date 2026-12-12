//! The request and result types of wequant/service/build.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// What a build or one backfill segment did.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct BuildResult {
    /// built: a new version; exists: the data root has data already (no new version); complete: no older history
    /// left; not_published: BaoStock has no day of the window yet.
    pub status: BuildStatus,
    pub version: Option<i64>,
    pub version_name: Option<String>,
    pub first: Option<Date>,
    pub last: Option<Date>,
    pub days: i64,
    pub requests: i64,
    pub seconds: f64,
    /// Stocks with bars in the version made; 0 without one.
    #[serde(default)]
    pub stocks: i64,
    /// The stock pool a build saved its scope's stocks as; null otherwise.
    #[serde(default)]
    pub pool_id: Option<String>,
}

/// The segments added, newest first, until no history was left.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct BackfillResult {
    pub segments: Vec<BuildResult>,
    pub status: Complete,
    /// Set when the history stops at the first member list of an index of the oldest layer (S2.11).
    #[serde(default)]
    pub floor: Option<BackfillFloor>,
}

/// The segments added, newest first, and the layers after them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ExtendResult {
    /// built: at least one segment; covered: nothing to add (no version).
    pub status: ExtendStatus,
    pub segments: Vec<BuildResult>,
    pub layers: Vec<ScopeLayer>,
    /// Stocks with bars now that had none before.
    pub added: i64,
    pub pool_id: Option<String>,
}
