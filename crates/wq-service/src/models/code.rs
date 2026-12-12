//! The request and result types of wequant/service/code.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// A strategy's JSON text to check.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct CodeCheckRequest {
    /// The whole text, as written.
    pub code: String,
    /// False: the static layers only, syntax to sanity, for checking while typing.
    #[serde(default = "CodeCheckRequest::default_trial")]
    pub trial: bool,
}

impl CodeCheckRequest {
    pub(crate) fn default_trial() -> bool {
        true
    }
}

/// The text's issues layer by layer; ok when none is an error.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct CodeCheck {
    /// True when the check found nothing to act on.
    pub ok: bool,
    /// null unless ok.
    #[schemars(regex(pattern = r"^[0-9a-f]{16}$"))]
    pub strategy_hash: Option<String>,
    /// ok: the strategy as the core reads it, every default filled in.
    pub form: Option<StrategySpec>,
    pub summary: Option<String>,
    pub saved_as: Vec<SavedRef>,
    /// Errors, then warnings, each in the text's order; those without a position last.
    pub issues: Vec<CodeIssue>,
    /// Every layer, in order.
    pub layers: Vec<LayerState>,
    pub trial: Option<CodeTrial>,
}

/// The strategy screened on the data's last day.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct CodeTrial {
    pub data_version: i64,
    pub date: Date,
    pub funnel: Vec<FunnelStep>,
    pub scored: i64,
    /// Targets.
    pub chosen: i64,
    pub backups: i64,
}
