//! The request and result types of wequant/service/explain.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// A stock and a day, for a strategy (inline or saved) or an archived run: exactly one of the three.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-after" = "strategy_saved_or_run"))]
pub struct ExplainRequest {
    #[serde(default)]
    pub strategy: Option<StrategySpec>,
    #[serde(default)]
    pub saved: Option<StrategyRef>,
    #[serde(default)]
    #[schemars(length(min = 1))]
    pub run: Option<String>,
    pub code: Code,
    /// The decision day; with a run also a fill day.
    #[schemars(extend("x-check" = "iso_date"))]
    pub date: Date,
    /// null: flag without a run, the run's options with one (then it must be null).
    #[serde(default)]
    pub data: Option<DataSpec>,
    /// null: the current version, or the run's (then it must be null).
    #[serde(default)]
    pub data_version: Option<i64>,
}

/// Why a stock was or was not chosen on a day, and with a run what happened to it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Explain {
    pub data_version: i64,
    /// The version's display name, YYYYMMDD.N: its last trade date, then which version of that day.
    pub data_version_name: String,
    pub date: Date,
    pub next_day: Option<Date>,
    pub code: String,
    /// The stock's name today (newest store version); null when no source gave one.
    pub name: Option<String>,
    #[schemars(regex(pattern = r"^[0-9a-f]{16}$"))]
    pub strategy_hash: String,
    pub run_id: Option<String>,
    pub pool: Vec<PoolCheck>,
    pub steps: Vec<StepCheck>,
    /// null: not scored.
    pub score: Option<ScoreCheck>,
    /// Not scored for want of this factor (or formula); null otherwise.
    pub missing: Option<String>,
    pub role: Role,
    pub weight: Option<f64>,
    pub raw_weight: Option<f64>,
    /// null without a run.
    pub held: Option<bool>,
    pub action: Option<Action>,
    pub sell_reason: Option<SellReason>,
    /// t+1's orders of this stock, forced exits included; null without a run.
    pub execution: Option<Vec<OrderRow>>,
    pub anomalies: Vec<AnomalyUse>,
    pub warnings: Vec<Warning>,
    /// With a run of a strategy with sell rules, the stock held at the day's close: each rule's state then (S4.2);
    /// null otherwise.
    #[serde(default)]
    pub rules: Option<Vec<RuleCheck>>,
    /// What the strategy's market condition said at the decision day's close; null: it has none.
    pub market: Option<MarketReading>,
}

/// One pool step: bar, universe, then the set pool items.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct PoolCheck {
    pub name: String,
    /// null: no value, which fails too.
    pub passed: Option<bool>,
    /// bar: t's close; index: membership; boards: the stock's board; exclude_st: its ST flag; exclude_delisting: "k/N"
    /// in its delisting period, null outside; min_list_days: list days.
    /// universe passes on the strategy's fixed list only, when it has one.
    pub value: Option<PoolCheckValue>,
    /// A Chinese sentence for the page: list days counted by a lower bound, the day of a delisting period; null:
    /// none.
    pub note: Option<String>,
}

/// One filter step, in funnel order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct StepCheck {
    pub name: String,
    pub kind: StepKind,
    pub chain: bool,
    pub passed: Option<bool>,
    pub value: Option<f64>,
    pub op: Option<Op>,
    pub threshold: Option<f64>,
    pub threshold_hi: Option<f64>,
    /// The expression's canonical form as written.
    pub text: String,
    pub mode: Option<GroupMode>,
    pub members: Option<Vec<MemberResult>>,
    /// The week or month each weekly or monthly part of the condition read for this stock (labels.periods has the
    /// page's words); empty for a daily condition and a group.
    #[serde(default)]
    pub periods: Vec<PeriodValue>,
    /// A condition written as a formula: the variables its output line uses, then its numbers, on the bar it read
    /// (S4.1); empty for a condition written as a tree and a group.
    #[serde(default)]
    pub formula_values: Vec<FormulaValue>,
}

/// The stock's score among the scored stocks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ScoreCheck {
    pub scored_count: i64,
    pub score: f64,
    pub rank: i64,
    pub factors: Vec<FactorScore>,
}

/// A factor with its definition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FactorScore {
    pub name: String,
    pub value: f64,
    /// Percentile of value among the scored stocks, in (0, 1].
    pub pct: f64,
    /// The percentile of value, of -value for a factor preferring low values: what the score uses.
    pub adjusted_pct: f64,
    pub weight_share: f64,
    /// weight_share x adjusted_pct; the contributions add up to score.
    pub contribution: f64,
    pub prefer: Prefer,
    pub weight: f64,
}
