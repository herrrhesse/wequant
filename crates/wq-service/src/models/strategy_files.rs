//! The request and result types of wequant/service/strategy_files.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// Saved strategies as one file: one written as code as its text, one made in the form as a wrapper {name, mode, note,
/// strategy}, several (or with history) as an array of wrappers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ExportStrategyRequest {
    /// Saved strategy ids; one written twice is written once.
    #[schemars(length(min = 1, max = 500))]
    pub ids: Vec<String>,
    /// Every saved version, not only the current one.
    #[serde(default)]
    pub history: bool,
    /// Where to write it; null: <home>/exports/<name>.json for one strategy, 策略-<date>.json for several.
    #[serde(default)]
    pub path: Option<String>,
}

/// A strategy file's text, as the file has it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct StrategyFileText {
    pub text: String,
    /// Its name: a strategy the file leaves unnamed is named after it.
    pub file_name: String,
}

/// The strategies a file holds, each checked; ok when the file reads and every one can be imported.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ImportPreview {
    /// True when the check found nothing to act on.
    pub ok: bool,
    /// strategy (one), list (an array) or legacy (a round 2 .wqstrategy); null when the file has none.
    pub kind: Option<FileKind>,
    /// The file's own: its syntax, or nothing to import.
    pub issues: Vec<CodeIssue>,
    pub items: Vec<ImportItem>,
}

/// One strategy the file holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ImportItem {
    /// From 1, in the file's order; what an import picks.
    pub n: i64,
    /// The name it would be saved under: wanted_name, with " (2)" when a saved strategy or one before it has it.
    pub name: String,
    /// The name the file gives it, or the one its file name gives.
    pub wanted_name: String,
    pub mode: StrategyMode,
    /// Its versions, history included.
    pub versions: i64,
    /// No error in any version: it can be imported.
    pub ok: bool,
    pub errors: i64,
    pub warnings: i64,
    /// The first few, errors first, placed in the file's text.
    pub issues: Vec<CodeIssue>,
    /// Of its current version; null when that has an error.
    #[schemars(regex(pattern = r"^[0-9a-f]{16}$"))]
    pub strategy_hash: Option<String>,
    pub summary: Option<String>,
    /// Saved versions with the same content.
    pub saved_as: Vec<SavedRef>,
    /// The text of its current strategy object (the whole file for a file of one strategy); null when it is none.
    pub source: Option<String>,
}

/// The file's strategies to save: all of them or none.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct StrategyImportRequest {
    pub text: String,
    /// Its name: a strategy the file leaves unnamed is named after it.
    pub file_name: String,
    /// null: every strategy, under its suggested name and mode.
    #[serde(default)]
    #[schemars(length(min = 1))]
    pub picks: Option<Vec<ImportPick>>,
}

/// A strategy of the file to import.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ImportPick {
    pub n: i64,
    /// null: its suggested name.
    #[serde(default)]
    #[schemars(length(min = 1))]
    pub name: Option<String>,
    /// null: the mode the file gives it.
    #[serde(default)]
    pub mode: Option<StrategyMode>,
}

/// The strategies saved, in the picks' order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct StrategiesImported {
    pub strategies: Vec<ImportedStrategy>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ImportedStrategy {
    pub n: i64,
    pub id: String,
    pub name: String,
    pub mode: StrategyMode,
    pub versions: i64,
}
