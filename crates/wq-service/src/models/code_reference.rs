//! The request and result types of wequant/service/code_reference.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// No options.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct CodeReferenceRequest {}

/// A strategy's JSON in Chinese: its fields in the order a strategy has them, the ways to write an expression,
/// complete examples, and how strategies are written to a file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct CodeReference {
    pub fields: Vec<CodeField>,
    /// How an expression is written, in Chinese.
    pub expressions: String,
    pub examples: Vec<CodeExample>,
    /// How a strategy file holds one strategy or several (S4.10), in Chinese.
    pub files: String,
    /// A file of one strategy and a file of several, each its whole text.
    pub file_examples: Vec<CodeExample>,
}

/// One field of a strategy's JSON.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct CodeField {
    /// Where it is: filters[].expr is the expr of any filter, <formula>.text the text of any formula object.
    pub path: String,
    pub key: String,
    pub label: String,
    pub r#type: FieldType,
    pub required: bool,
    pub nullable: bool,
    /// null for a required field and for one whose default is null.
    pub default: JsonValue,
    /// The allowed values in words, e.g. 大于 0、小于 1; null: any of its type.
    pub range: Option<String>,
    /// The values it may take, with their labels; null: not one of a few.
    pub choices: Option<Vec<CodeChoice>>,
    /// What it is, in Chinese.
    pub text: String,
    /// A small piece of JSON showing it, e.g. "stop_loss": 0.08.
    pub example: String,
    /// formula_vocab for an expression: its functions and fields are there; null otherwise.
    pub see: Option<String>,
}

/// One value a field may take.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct CodeChoice {
    pub value: String,
    pub label: String,
}

/// A complete strategy as code.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct CodeExample {
    pub id: String,
    pub title: String,
    /// What it does, in Chinese.
    pub text: String,
    /// The JSON text, ready to paste.
    pub code: String,
}
