//! The request and result types of wequant/service/strategies.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// A strategy to check or summarise.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-after" = "strategy_or_saved"))]
pub struct StrategyRequest {
    #[serde(default)]
    pub strategy: Option<StrategySpec>,
    #[serde(default)]
    pub saved: Option<StrategyRef>,
}

/// A valid strategy: its hash, canonical form and saved versions with the same content.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct StrategyCheck {
    #[schemars(regex(pattern = r"^[0-9a-f]{16}$"))]
    pub strategy_hash: String,
    /// The strategy as the core reads it, every default filled in; its canonical form leaves defaults out.
    pub form: StrategySpec,
    /// Saved versions with this content; empty: an unsaved variant.
    pub saved_as: Vec<SavedRef>,
    /// Each enabled factor's share of the total weight, in factor order; empty: no enabled factor.
    pub weight_shares: IndexMap<String, f64>,
    /// e.g. legacy_index, stocks_not_in_data, and those of reading a saved version.
    pub warnings: Vec<Warning>,
    /// How the copied stock list differs from its stock pool now; null: no pool, or no difference.
    #[serde(default)]
    pub pool_drift: Option<PoolDrift>,
}

/// The Chinese summary sentence and its fragments.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct StrategySummary {
    #[schemars(regex(pattern = r"^[0-9a-f]{16}$"))]
    pub strategy_hash: String,
    pub text: String,
    pub parts: Vec<SummaryPart>,
}

/// One fragment of the summary sentence, pointing at the strategy fields it describes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct SummaryPart {
    /// The fields it describes, e.g. [["pool", "index"], ["universe"]].
    pub loc: Vec<Vec<Loc>>,
    /// Chinese.
    pub text: String,
    /// Its numbers, e.g. {"top_n": 20} or each factor's weight share; empty: none.
    pub params: IndexMap<String, Option<Param>>,
}

/// No fields.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct StrategySchemaRequest {}

/// JSON Schema 2020-12 documents of the strategy and of the execution block.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct StrategySchema {
    pub strategy: IndexMap<String, JsonValue>,
    pub execution: IndexMap<String, JsonValue>,
}

/// Save a strategy as a new version of a strategy id (or a new strategy): exactly one of strategy and code.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-after" = "strategy_or_code"))]
pub struct SaveRequest {
    #[serde(default)]
    pub strategy: Option<StrategySpec>,
    /// The strategy as JSON text (S4.9), kept as written; refused (code_has_errors) unless strategy code-check finds no
    /// error. A strategy's versions are all code or all form (mode_mismatch).
    #[serde(default)]
    pub code: Option<String>,
    /// null: a new strategy with a generated id.
    #[serde(default)]
    #[schemars(length(min = 1))]
    pub id: Option<String>,
    /// Display name; null: the id for a new strategy, unchanged for an existing one.
    #[serde(default)]
    #[schemars(length(min = 1))]
    pub name: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}

/// The version a save produced, or the current one when the content was unchanged.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct SavedVersion {
    pub id: String,
    pub n: i64,
    #[schemars(regex(pattern = r"^[0-9a-f]{16}$"))]
    pub strategy_hash: String,
    /// False: same content as the current version, no new version.
    pub created: bool,
    pub name: String,
    /// ISO 8601 with offset.
    pub saved_at: String,
}

/// List saved strategies.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct StrategyListRequest {
    /// Also list archived strategies.
    #[serde(default)]
    pub archived: bool,
}

/// Saved strategies by id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct StrategyList {
    pub rows: Vec<StrategyInfo>,
    /// Saved strategies the App cannot open, by id, archived ones too; left out when there is none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(extend("x-optional" = true))]
    pub unreadable: Vec<UnreadableStrategy>,
}

/// A saved strategy the App cannot open (the App's own model).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct UnreadableStrategy {
    pub id: String,
    /// null: its meta.json gives no name.
    pub name: Option<String>,
    /// hash_mismatch: none of its version files reads; saved_by_newer: it is sound, and reads once WeQuant is updated;
    /// no_access and file_in_use: the system does not let its folder be read now.
    pub code: String,
    /// Why, in one Chinese sentence for the user.
    pub hint: String,
}

/// One saved strategy.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct StrategyInfo {
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub archived: bool,
    pub versions: i64,
    pub current_n: i64,
    #[schemars(regex(pattern = r"^[0-9a-f]{16}$"))]
    pub current_hash: String,
    pub current_saved_at: String,
    pub mode: StrategyMode,
    /// The warning that its meta.json cannot be read now (meta_unreadable): name is then its id, and archived is
    /// not known; left out when it reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub meta_unreadable: Option<Warning>,
}

/// The versions of one strategy.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct VersionsRequest {
    #[schemars(length(min = 1))]
    pub id: String,
}

/// A strategy's versions, oldest first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct StrategyVersions {
    pub id: String,
    pub name: String,
    pub archived: bool,
    pub rows: Vec<StrategyVersionInfo>,
    /// Versions whose file does not read, oldest first, whether rows lists them or not: strategy_show refuses them; left
    /// out when there is none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(extend("x-optional" = true))]
    pub unreadable: Vec<UnreadableVersion>,
    /// The warning that its meta.json cannot be read now (meta_unreadable): name is then its id, archived and the
    /// notes are not known; left out when it reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub meta_unreadable: Option<Warning>,
}

/// A saved version that does not open: damaged, or a newer WeQuant's (the App's own model).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct UnreadableVersion {
    pub n: i64,
    /// Why, in one Chinese sentence for the user.
    pub hint: String,
}

/// One saved version.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(rename = "wequant__service__strategies__VersionInfo", title = "VersionInfo")]
pub struct StrategyVersionInfo {
    pub n: i64,
    #[schemars(regex(pattern = r"^[0-9a-f]{16}$"))]
    pub strategy_hash: String,
    pub saved_at: String,
    /// The number of what the strategy uses when saved; null: unknown (a version rebuilt from its file).
    pub strategy_version: Option<i64>,
    pub note: Option<String>,
    pub current: bool,
    pub mode: StrategyMode,
}

/// One saved version (n null: the current one).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-strict" = true))]
pub struct ShowRequest {
    #[schemars(length(min = 1))]
    pub id: String,
    /// The version; null: the current one.
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub n: Option<i64>,
}

/// A saved version with its content and summary.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct SavedStrategy {
    pub id: String,
    pub n: i64,
    pub name: String,
    #[schemars(regex(pattern = r"^[0-9a-f]{16}$"))]
    pub strategy_hash: String,
    pub saved_at: String,
    /// null: unknown (rebuilt from its file).
    pub strategy_version: Option<i64>,
    pub note: Option<String>,
    pub strategy: StrategySpec,
    pub mode: StrategyMode,
    /// The JSON text this version was saved as, byte for byte; null for a version saved from the form.
    pub code: Option<String>,
    pub summary: String,
    /// e.g. strategy_version_changed, meta_rebuilt, legacy_index, stocks_not_in_data.
    pub warnings: Vec<Warning>,
    /// How the copied stock list differs from its stock pool now; null: no pool, or no difference.
    #[serde(default)]
    pub pool_drift: Option<PoolDrift>,
}

/// Archive a strategy (hidden from the list, files kept), or restore it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ArchiveRequest {
    #[schemars(length(min = 1))]
    pub id: String,
    #[serde(default)]
    pub restore: bool,
}
