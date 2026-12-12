//! The request and result types of wequant/service/formula_vocab.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// No parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct VocabRequest {}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Vocab {
    pub functions: Vec<FormulaFunction>,
    pub fields: Vec<FormulaField>,
    pub unsupported: Vec<RefusedName>,
    pub examples: Vec<FormulaExample>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FormulaFunction {
    pub name: String,
    pub aliases: Vec<String>,
    /// The arguments as written, e.g. "X, N".
    pub args: String,
    /// num, bool, or same: the kind of its value argument.
    pub returns: Returns,
    /// labels.formula_categories.
    pub category: FormulaCategory,
    pub description: String,
    pub example: String,
    /// TDX has it under this name.
    pub tdx: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FormulaField {
    pub name: String,
    pub aliases: Vec<String>,
    /// The tree it reads.
    pub form: JsonValue,
    pub unit: FieldUnit,
    pub category: FormulaCategory,
    pub description: String,
}

/// A TDX name a formula cannot use, and the error code it gets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RefusedName {
    pub name: String,
    pub code: RefusedCode,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FormulaExample {
    pub title: String,
    pub description: String,
    pub text: String,
    pub period: Period,
    /// What it is an example of; a role's first example that is not complete is the default text for it.
    pub role: FormulaRole,
    /// A whole formula to show in the help, not a default.
    pub complete: bool,
}
