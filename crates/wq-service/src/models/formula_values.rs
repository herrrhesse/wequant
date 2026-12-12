//! The request and result types of wequant/service/formula_values.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// One line shown for a formula condition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FormulaLine {
    pub name: String,
    pub kind: ExprKind,
    /// The output line uses it: XG: A AND B gives A and B.
    pub direct: bool,
}

/// One line of a formula condition on the day, for one stock.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FormulaValue {
    pub name: String,
    pub kind: ExprKind,
    /// The output line uses it: XG: A AND B gives A and B.
    pub direct: bool,
    /// A condition's is 1 or 0; null: no value on that bar.
    pub value: Option<f64>,
}
