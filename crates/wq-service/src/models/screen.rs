//! The request and result types of wequant/service/screen.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// One level of the funnel, in order: listed, bar, universe, pool items, filters, scored, targets, backups.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FunnelStep {
    /// The level's name, or the condition or group name.
    pub step: String,
    pub kind: FunnelKind,
    /// False for conditions inside a group, targets and backups.
    pub chain: bool,
    /// Passing alone: pool items within the universe, filters within the pool; else equal to left.
    pub passed: i64,
    /// Left along the chain; on chain levels, rejects at level k = left[k-1] - left[k]; null off the chain.
    pub left: Option<i64>,
    /// Groups only.
    pub mode: Option<GroupMode>,
    /// Groups only: member condition names.
    pub members: Option<Vec<String>>,
}

/// A strategy (inline or saved) on one decision day.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-after" = "strategy_or_saved"))]
pub struct ScreenRequest {
    /// Store version to read (default: the current one).
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub data_version: Option<i64>,
    #[serde(default)]
    pub strategy: Option<StrategySpec>,
    #[serde(default)]
    pub saved: Option<StrategyRef>,
    /// The decision day t; null: the store's last trading day.
    #[serde(default)]
    #[schemars(extend("x-check" = "iso_date"))]
    pub date: Option<Date>,
    #[serde(default)]
    pub data: DataSpec,
    /// Screen with the holdings of the strategy's backtest played to the day (S4.2): targets and backups then count
    /// them, and holdings says what each rule makes of them; null: without holdings, as a backtest's first day.
    #[serde(default)]
    pub simulate: Option<SimulateSpec>,
}

/// One day's funnel, scored stocks and rejects; every listed stock appears once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ScreenResult {
    pub data_version: i64,
    /// The version's display name, YYYYMMDD.N: its last trade date, then which version of that day.
    pub data_version_name: String,
    pub date: Date,
    /// The fill day t+1; null: t is the store's last day.
    pub next_day: Option<Date>,
    #[schemars(regex(pattern = r"^[0-9a-f]{16}$"))]
    pub strategy_hash: String,
    pub saved_as: Vec<SavedRef>,
    /// N, the percentiles' denominator.
    pub scored_count: i64,
    /// Share of equity left in cash by max_weight; 0: none.
    pub cap_cash: f64,
    pub funnel: Vec<FunnelStep>,
    pub rows: Vec<ScreenRow>,
    pub rejects: Vec<Reject>,
    /// Anomalous data the scored stocks' signals read; null: none.
    pub anomalies: Option<DataAnomaly>,
    pub warnings: Vec<Warning>,
    /// By condition name, for a condition written as a formula that turned stocks away, or whose group did: the lines
    /// each such reject's formula_values give, the variables its output line uses first, then its numbers (S4.1).
    #[serde(default)]
    pub formula_lines: IndexMap<String, Vec<FormulaLine>>,
    /// The simulated holdings at the day's close and what the rules make of them, when simulate was given (S4.2).
    #[serde(default)]
    pub holdings: Option<Holdings>,
    /// By condition, factor or formula name: the week or month its weekly or monthly parts read on the day (labels.periods
    /// has the page's words); only the ones that read any.
    #[serde(default)]
    pub periods: IndexMap<String, Vec<PeriodValue>>,
    /// What the strategy's market condition said at the day's close; null: it has none. While that is not met or has no
    /// value, no stock that is not held is a target or a backup.
    pub market: Option<MarketReading>,
}

/// A scored stock, by rank.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ScreenRow {
    pub code: String,
    /// The stock's name today (newest store version); null when no source gave one.
    pub name: Option<String>,
    pub rank: i64,
    /// In (0, 1].
    pub score: f64,
    pub role: Role,
    /// Target weight after the cap; null: not a target.
    pub weight: Option<f64>,
    /// Target weight before the cap; null: not a target.
    pub raw_weight: Option<f64>,
    pub capped: bool,
    pub factors: Vec<FactorCell>,
    /// The weight formula's value; null: not formula weighting.
    pub formula: Option<f64>,
    /// Each simple comparison's expression side at t, by condition name; null: no value.
    pub values: IndexMap<String, Option<f64>>,
}

/// One enabled factor of a scored stock.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FactorCell {
    pub name: String,
    pub value: f64,
    /// Percentile of value among the scored stocks, in (0, 1].
    pub pct: f64,
    /// The percentile of value, of -value for a factor preferring low values: what the score uses.
    pub adjusted_pct: f64,
    pub weight_share: f64,
    /// weight_share x adjusted_pct; the contributions add up to score.
    pub contribution: f64,
}

/// A listed stock without a score, at the first chain level it fails.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Reject {
    pub code: String,
    /// The stock's name today (newest store version); null when no source gave one.
    pub name: Option<String>,
    pub step: String,
    pub kind: FunnelKind,
    /// False: failed; null: no value, which fails too.
    pub passed: Option<FalseOnly>,
    /// A simple comparison's expression side; null otherwise or without a value.
    pub value: Option<f64>,
    /// The comparison, the constant moved to the right; null: not a simple comparison.
    pub op: Option<Op>,
    pub threshold: Option<f64>,
    /// between only.
    pub threshold_hi: Option<f64>,
    /// Groups only.
    pub members: Option<Vec<MemberResult>>,
    /// The page's sentence for a pool level, as the decision chain gives it: 处于退市整理期（第 k/N 天）, list days counted
    /// by a lower bound; null otherwise (S2.10a).
    #[serde(default)]
    pub note: Option<String>,
    /// At a condition written as a formula: the values of its lines (ScreenResult.formula_lines of the step, in that
    /// order) on the bar it read (S4.1); empty otherwise (a group's members have their own).
    #[serde(default)]
    pub formula_values: Vec<Option<f64>>,
    /// At scored: the first factor without a value, or formula.
    pub missing: Option<String>,
}

/// One condition of a group.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct MemberResult {
    pub name: String,
    /// null: no value, which fails too.
    pub passed: Option<bool>,
    /// A simple comparison's expression side; null otherwise or without a value.
    #[serde(default)]
    pub value: Option<f64>,
    /// The comparison, the constant moved to the right; null: not a simple comparison.
    #[serde(default)]
    pub op: Option<Op>,
    #[serde(default)]
    pub threshold: Option<f64>,
    /// between only.
    #[serde(default)]
    pub threshold_hi: Option<f64>,
    /// At a condition written as a formula, in a screen's rejects: the values of its lines, as Reject.formula_values;
    /// empty in an explanation, whose steps have them.
    #[serde(default)]
    pub formula_values: Vec<Option<f64>>,
}
