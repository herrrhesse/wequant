//! The request and result types of wequant/service/code_read.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// One issue, placed in the text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct CodeIssue {
    /// An error keeps the code from being saved; a warning does not.
    pub level: IssueLevel,
    pub layer: CodeIssueLayer,
    /// labels.code_issues, else labels.error_codes or labels.formula_warnings.
    pub code: String,
    /// Chinese: what is wrong and how to fix it, names and numbers filled in.
    pub text: String,
    /// One Chinese line of the change replacement makes; null: no simple change.
    pub fix: Option<String>,
    /// JSON text, escaped as needed, to put in place of the text at position; null: no automatic fix.
    pub replacement: Option<String>,
    /// The JSON path, pydantic style; empty for the syntax and the strategy as a whole.
    pub loc: Vec<Loc>,
    /// Inside an expression written as a JSON list, as ErrorDetail.path.
    pub path: Vec<i64>,
    /// Where in the text, columns in UTF-16 code units; null: the strategy as a whole.
    pub position: Option<TextPosition>,
    /// For a formula's issue: where inside the formula's text, as formula check gives it.
    pub formula_position: Option<TextPosition>,
    /// The names and numbers of text.
    pub params: IndexMap<String, Option<Param>>,
}

/// How one layer went.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct LayerState {
    pub layer: CodeLayer,
    /// skipped: not checked, for an error before it (or trial false, or no data for the trial).
    pub state: LayerOutcome,
}
