//! The request and result types of wequant/service/own.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// The version made from the user's files.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct OwnImported {
    pub version: i64,
    pub version_name: String,
    pub days: i64,
    pub codes: i64,
    /// data_issues rows: rows not imported and bars flagged.
    pub issues: i64,
}
