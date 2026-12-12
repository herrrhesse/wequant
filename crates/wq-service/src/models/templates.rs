//! The request and result types of wequant/service/templates.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// Every strategy template.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct TemplatesRequest {}

/// The strategy templates, in the order to show.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Templates {
    pub rows: Vec<Template>,
}

/// A starting point for a new strategy.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Template {
    pub id: String,
    /// Chinese, plain.
    pub name: String,
    /// Two or three Chinese sentences: what it does, when it may work, when it may not.
    pub description: String,
    /// The whole strategy, to open in the editor; its scope is one labels.scopes offers.
    pub strategy: StrategySpec,
    /// The strategy's Chinese summary sentence.
    pub summary: String,
}
