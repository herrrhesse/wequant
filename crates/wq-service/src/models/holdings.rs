//! The request and result types of wequant/service/holdings.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// Play the strategy's backtest up to the screen's day and screen with what it holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-strict" = true))]
pub struct SimulateSpec {
    /// The backtest's first day; null: about a year (242 trading days) before the screen's day.
    #[serde(default)]
    #[schemars(extend("x-check" = "iso_date"))]
    pub start: Option<Date>,
    #[serde(default = "SimulateSpec::default_cash")]
    pub cash: f64,
    #[serde(default)]
    pub execution: ExecutionSpec,
}

impl SimulateSpec {
    pub(crate) fn default_cash() -> f64 {
        1000000.0
    }
}

impl Default for SimulateSpec {
    fn default() -> Self {
        SimulateSpec {
            start: Default::default(),
            cash: SimulateSpec::default_cash(),
            execution: Default::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Holdings {
    pub simulated_from: Date,
    /// The page's sentence: these holdings are simulated, from when.
    pub note: String,
    /// The day is a rebalance day: its close decides what the next trading day buys and sells. On any other only the
    /// rules sell.
    pub rebalance_day: bool,
    /// The first rebalance day after it; null where the days known here hold none.
    pub next_rebalance: Option<ScheduledDay>,
    pub rows: Vec<HoldingRow>,
}

/// A simulated holding at the screen day's close.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct HoldingRow {
    pub code: String,
    pub name: Option<String>,
    pub shares: f64,
    /// Its value's share of equity at the close.
    pub weight: f64,
    /// Its average fill price, in that day's unadjusted yuan.
    pub cost: f64,
    pub close: Option<f64>,
    /// Back-adjusted close over cost, less 1.
    pub change: Option<f64>,
    pub hold_days: i64,
    /// Highest close since bought, in that day's unadjusted yuan.
    pub peak_close: Option<f64>,
    /// sell: a rule or the market condition marked it at this close, or the day is a rebalance day and leaves it out.
    pub action: HoldingAction,
    /// A rule (labels.sell_rules), market or rebalance; null when kept.
    pub cause: Option<String>,
    pub rules: Vec<RuleCheck>,
}

/// One sell rule on a holding at a close.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RuleCheck {
    pub rule: SellRule,
    /// Sells at this close (keep_formula and min_hold: holds a sale back); null: no value that day.
    pub triggered: Option<bool>,
    /// stop_loss and trailing_stop: the drop; take_profit: the gain; max_hold and min_hold: days held; a formula: 1/0.
    pub value: Option<f64>,
    /// The rule's setting; null for a formula.
    pub threshold: Option<f64>,
    /// The keep formula holds this rule back today.
    pub blocked_by: Option<Keep>,
}
