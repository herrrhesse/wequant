//! The request and result types of wequant/service/scopes.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// The data's scope: its layers, widest first, and what they cover.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ScopeStatus {
    /// One layer for a data root built once; a wider scope added later is a layer of its own until it reaches back
    /// to the next one. Data roots made before S2.11, merged or imported, hold every stock (all) from their first day.
    pub layers: Vec<ScopeLayer>,
    /// The strategy scopes covered (all, the offered indexes, the legacy ones), each from its first day; a scope not
    /// listed is not covered. A list of stocks is checked by itself (stocks_not_in_data).
    pub covers: Vec<ScopeCover>,
    /// Stocks with bars in this version.
    pub stock_count: i64,
    pub first_date: Date,
    /// Set once the history reaches the first member list of an index the oldest layer names: data_backfill adds no
    /// earlier history (labels.job_stages backfill_floor says why); a wider scope would.
    pub backfill_floor: Option<BackfillFloor>,
    /// The first member-list day of each index the oldest layer names (empty for every stock or a list alone): a
    /// backfill stops at the latest of them.
    pub member_floors: Vec<BackfillFloor>,
    /// Given, and true, where data_backfill has no earlier history to add: the data goes back to 2000 or to the first
    /// member list (backfill_floor), or each stock of the list it holds was listed since its first day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub no_earlier: Option<bool>,
}

/// What a data root holds bars for: every SH/SZ stock (all), or the stocks that were members of some offered
/// indexes at any time in its window, and a list of stocks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-after" = "scope_some"))]
pub struct DataScope {
    #[serde(default)]
    pub all: bool,
    /// Some of labels.scopes' offered index codes: 000300.SH, 000905.SH.
    #[serde(default)]
    #[schemars(extend("x-check" = "distinct"))]
    pub indexes: Vec<OfferedIndex>,
    /// Codes such as 600519.SH.
    #[serde(default)]
    #[schemars(extend("x-check" = "distinct"))]
    pub stocks: Vec<Code>,
}

/// Stocks of a scope that have bars from since on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-after" = "scope_some"))]
pub struct ScopeLayer {
    #[serde(default)]
    pub all: bool,
    /// Some of labels.scopes' offered index codes: 000300.SH, 000905.SH.
    #[serde(default)]
    #[schemars(extend("x-check" = "distinct"))]
    pub indexes: Vec<OfferedIndex>,
    /// Codes such as 600519.SH.
    #[serde(default)]
    #[schemars(extend("x-check" = "distinct"))]
    pub stocks: Vec<Code>,
    /// In Chinese, e.g. 沪深300 + 中证500, 沪深全部, 沪深300 + 自定义名单 12 只.
    pub label: String,
    pub since: Date,
}

/// A strategy scope the data covers (labels.scopes' code) and the first day it holds every stock that scope picks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ScopeCover {
    pub code: String,
    pub since: Date,
}

/// Where earlier history stops: the first member list of an index of the oldest layer's scope.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct BackfillFloor {
    pub index: String,
    pub name: String,
    pub date: Date,
}
