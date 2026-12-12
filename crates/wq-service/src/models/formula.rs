//! The request and result types of wequant/service/formula.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// A formula's text, its period and, optionally, what it is for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FormulaRequest {
    #[schemars(length(max = 20000))]
    pub text: String,
    #[serde(default = "FormulaRequest::default_period")]
    pub period: Period,
    /// condition, universe, sell and keep need a condition as output; factor and formula a number (a condition
    /// counts 1/0); null: either.
    #[serde(default)]
    pub role: Option<FormulaRole>,
}

impl FormulaRequest {
    pub(crate) fn default_period() -> Period {
        Period::Day
    }
}

/// A checked formula: its tree when it compiles, its lines, and what is wrong or doubtful.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FormulaCheck {
    pub ok: bool,
    /// The compiled tree (under WEEK or MONTH for those periods); null when it does not compile.
    pub tree: JsonValue,
    /// The tree's canonical JSON: what a strategy's hash is made of.
    pub key: Option<String>,
    pub kind: Option<ExprKind>,
    /// The output line's name; null for an unnamed one or when it does not compile.
    pub output: Option<String>,
    pub variables: Vec<FormulaVariable>,
    /// At most one: the first place the text breaks a rule.
    pub errors: Vec<FormulaIssue>,
    /// adjusted_level (a back-adjusted price compared with a constant), formula_shadows (a line named like a built-in
    /// name).
    pub warnings: Vec<FormulaIssue>,
}

/// A line of the formula: a named one, or an unnamed output (NONAME0, NONAME1, ... as TDX names them).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FormulaVariable {
    pub name: String,
    pub line: i64,
    pub kind: VariableKind,
    /// A constant's value; null otherwise.
    pub value: Option<f64>,
    /// An output line (NAME: or unnamed); the last is the formula's output.
    pub output: bool,
    /// Read by a later line, or the formula's output.
    pub used: bool,
}

/// An error or a warning about a formula, at its place in the text (lines and columns from 1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FormulaIssue {
    pub code: String,
    /// English.
    pub message: String,
    /// The rule in one Chinese sentence, naming the words at fault.
    pub hint: Option<String>,
    pub line: Option<i64>,
    pub col: Option<i64>,
    pub end_line: Option<i64>,
    /// Just after the last character at fault.
    pub end_col: Option<i64>,
    pub token: Option<String>,
}

/// A formula computed for one stock, to compare with TDX bar by bar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct TrialRequest {
    /// Store version to read (default: the current one).
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub data_version: Option<i64>,
    #[schemars(length(max = 20000))]
    pub text: String,
    #[serde(default = "TrialRequest::default_period")]
    pub period: Period,
    pub code: Code,
    /// First bar shown (default: as many as max_bars allows).
    #[serde(default)]
    #[schemars(extend("x-check" = "iso_date"))]
    pub start: Option<Date>,
    /// Last bar shown (default: the store's last).
    #[serde(default)]
    #[schemars(extend("x-check" = "iso_date"))]
    pub end: Option<Date>,
    /// The trading day the formula counts from, as a strategy's anchor; null: the store's first day.
    #[serde(default)]
    #[schemars(extend("x-check" = "iso_date"))]
    pub anchor: Option<Date>,
    /// At most this many bars, the latest ones.
    #[serde(default = "TrialRequest::default_max_bars")]
    #[schemars(range(min = 1, max = 1000))]
    pub max_bars: i64,
}

impl TrialRequest {
    pub(crate) fn default_period() -> Period {
        Period::Day
    }
    pub(crate) fn default_max_bars() -> i64 {
        120
    }
}

/// The formula's lines on one stock's bars.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Trial {
    pub data_version: i64,
    pub data_version_name: String,
    pub code: String,
    pub name: Option<String>,
    pub period: Period,
    pub columns: Vec<TrialColumn>,
    pub rows: Vec<TrialRow>,
    /// The store's last day when its week or month has not ended, so its bar is not shown; null otherwise.
    pub open_period: Option<Date>,
}

/// A variable or output shown, in the formula's order; constants are not.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct TrialColumn {
    pub name: String,
    pub kind: ExprKind,
    pub output: bool,
}

/// One bar: a day, or a week or month ending on date.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct TrialRow {
    /// The bar's last trading day.
    pub date: Date,
    /// The bar's first trading day (the period's, for a weekly or monthly bar).
    pub start: Date,
    pub open: Option<f64>,
    pub high: Option<f64>,
    pub low: Option<f64>,
    /// Back-adjusted, as the formula's O, H, L, C read them.
    pub close: Option<f64>,
    /// In lots, as the formula's VOL reads it.
    pub volume: Option<f64>,
    /// Unadjusted close.
    pub raw_close: Option<f64>,
    pub tdx: TdxPrices,
    /// Each column's value; a condition's is 1 or 0; null: none (too few bars, or a division by 0).
    pub values: IndexMap<String, Option<f64>>,
}

/// Forward-adjusted prices to the store's last day (raw × factor ÷ that day's factor): only for comparing price
/// levels with TDX's 前复权 charts; the formula's C is back-adjusted, and ratios such as K, D, J are the same in both.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct TdxPrices {
    pub open: Option<f64>,
    pub high: Option<f64>,
    pub low: Option<f64>,
    pub close: Option<f64>,
}

/// Expression trees to write as formula text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FormatRequest {
    /// Canonical forms, as JSON values (a field name or [operator, arguments...]).
    #[schemars(length(min = 1, max = 500))]
    pub forms: Vec<JsonValue>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Formatted {
    /// One per form, in order.
    pub formulas: Vec<FormattedFormula>,
}

/// One tree as text: parsing it with its period gives the same tree back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FormattedFormula {
    pub text: Option<String>,
    pub period: Option<Period>,
    /// Why the tree has no text: it is not a valid tree, or it holds an empty argument; null otherwise.
    pub error: Option<ErrorDetail>,
}
