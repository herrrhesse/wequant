//! The request and result types of wequant/service/rows.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// One (date, code) cell; a value is null where the panel holds NaN or infinity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Row {
    pub date: Date,
    pub code: String,
    /// The descriptive day status: a later bar can change it.
    pub status: RowStatus,
    pub values: IndexMap<String, Option<f64>>,
}
