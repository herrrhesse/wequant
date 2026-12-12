//! The request and result types of wequant/service/homes.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// A data root moved or copied and in use.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Relocated {
    pub home: String,
    pub previous: String,
    pub mode: RelocateMode,
    pub files: i64,
    pub bytes: i64,
    /// A move on one disk: the folder was renamed, nothing copied.
    pub renamed: bool,
    pub seconds: f64,
    /// After a move, files of the old folder that could not be removed (the data is safe in the new one).
    pub left_behind: Vec<String>,
}
