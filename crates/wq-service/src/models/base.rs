//! The request and result types of wequant/service/base.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// One located reason an operation failed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ErrorDetail {
    /// A stable code, only ever added to: e.g. unknown_field, out_of_range, version_not_kept.
    pub code: String,
    /// English; names the item when names repeat.
    pub message: String,
    /// Where in the request, pydantic style: e.g. ["strategy", "filters", 2, "expr"]; empty for the whole request.
    #[serde(default)]
    pub loc: Vec<Loc>,
    /// Where inside an expression form ([name, arg0, arg1, ...]: argument i at index i + 1); empty for all of it.
    #[serde(default)]
    pub path: Vec<i64>,
    /// Where inside a formula's text, when loc names a formula (S4.1); null otherwise.
    #[serde(default)]
    pub position: Option<TextPosition>,
    /// The broken rule in one Chinese sentence: what is missing and how to fix it; null: the general sentence of the
    /// code in labels.error_codes says it.
    #[serde(default)]
    #[schemars(extend("x-optional" = true))]
    pub hint: Option<String>,
}

/// Where in a formula's text (S4.1) or a strategy's JSON text (S4.9): lines and columns from 1, end_col just after
/// the last character; columns count UTF-16 code units, a JS string's index + 1 (an emoji counts 2).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct TextPosition {
    pub line: i64,
    pub col: i64,
    pub end_line: i64,
    pub end_col: i64,
    /// The word at fault, as the formula has it (names upper-cased); null at the end of the text.
    pub token: Option<String>,
}

/// A failed operation: its exit code, why, and the located details; the error body of the HTTP API.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ErrorBody {
    pub exit: Exit,
    /// The Exit member's name, e.g. USAGE.
    pub name: String,
    pub message: String,
    #[serde(default)]
    pub detail: Vec<ErrorDetail>,
    /// False: rules that relate fields to each other (requires, duplicate_name, ...) did not run because a field
    /// failed; fixing the listed errors may reveal more.
    #[serde(default = "ErrorBody::default_complete")]
    pub complete: bool,
}

impl ErrorBody {
    pub(crate) fn default_complete() -> bool {
        true
    }
}
