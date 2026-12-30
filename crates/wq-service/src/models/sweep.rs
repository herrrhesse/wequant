//! The request and result types of backtest_sweep: one backtest played several times, each with other numbers in it.

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::*;
use crate::types::{Date, Loc};

/// A backtest (the fields of a BacktestRequest) with one or two of its numbers varied: played once with each value, or
/// with each pair of values of two, at most 30 times. No run is archived.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-after" = "strategy_or_saved"))]
pub struct SweepRequest {
    /// Store version to read (default: the current one).
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub data_version: Option<i64>,
    #[serde(default)]
    pub strategy: Option<StrategySpec>,
    #[serde(default)]
    pub saved: Option<StrategyRef>,
    /// Base day: the first trading day on or after it; null: the panel's first day.
    #[serde(default)]
    #[schemars(extend("x-check" = "iso_date"))]
    pub start: Option<Date>,
    /// Last day: the last trading day on or before it; null: the panel's last day.
    #[serde(default)]
    #[schemars(extend("x-check" = "iso_date"))]
    pub end: Option<Date>,
    /// Yuan, a whole number of fen.
    #[serde(default = "BacktestRequest::default_cash")]
    #[schemars(extend("exclusiveMinimum" = 0))]
    pub cash: f64,
    #[serde(default)]
    pub execution: ExecutionSpec,
    #[serde(default)]
    pub data: DataSpec,
    /// An index_bars code; null: no benchmark.
    #[serde(default = "BacktestRequest::default_benchmark")]
    pub benchmark: Option<String>,
    #[serde(default)]
    pub metrics: MetricSpecModel,
    /// The second changes fastest from row to row.
    #[schemars(length(min = 1, max = 2))]
    pub vary: Vec<Varied>,
}

/// A number of the strategy or its execution, and the values to play the backtest with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Varied {
    /// Where the request has it, as ErrorDetail.loc says it: from "strategy" on, of a saved strategy too, or from
    /// "execution". It may be left out there.
    /// Or a number of an expression, as strategy_numbers says it.
    pub at: Vec<Loc>,
    /// Each once, in the request's units; null: not set, for a number that may be left out.
    #[schemars(length(min = 1))]
    pub values: Vec<Option<f64>>,
    /// What strategy_numbers said it is now: the request is refused when another number is there. A number of a
    /// formula's text needs it; for one that is of no expression it is not read.
    #[serde(default)]
    pub now: Option<f64>,
}

/// The numbers in a strategy's expressions in use: of its filters, factors, sell and keep conditions, weighting formula
/// and market condition. The same strategy has the same ones in the same order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct StrategyNumbers {
    pub numbers: Vec<StrategyNumber>,
}

/// A number that backtest_sweep can vary, with the text around it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct StrategyNumber {
    /// Its place for backtest_sweep: in a formula "text", then which of its numbers it is, from 0.
    pub at: Vec<Loc>,
    pub value: f64,
    /// Its line of the formula up to it, on one line and cut where it is long; the number as written; and what follows.
    pub before: String,
    pub written: String,
    pub after: String,
    /// Only a whole number can stand there, such as a count of days.
    pub whole: bool,
    /// Part of what a condition of the page's form means, such as the 1 of a gain: not for the user to try.
    pub fixed: bool,
}

/// What a backtest came to with each of some values.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct SweepResult {
    pub data_version: i64,
    /// The version's display name, YYYYMMDD.N: its last trade date, then which version of that day.
    pub data_version_name: String,
    pub start: Date,
    pub end: Date,
    /// Trading days after the base day.
    pub run_days: i64,
    /// As asked.
    pub vary: Vec<Varied>,
    pub rows: Vec<SweepRow>,
}

/// The backtest with some values: what a backtest of request alone comes to, or error.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct SweepRow {
    /// One of each varied number, in vary's order.
    pub values: Vec<Option<f64>>,
    /// In compute_metrics' order; null: it has no result.
    pub metrics: Option<IndexMap<String, MetricOut>>,
    /// Of the trades that have ended, as runs_trades has them; null: it has no result.
    pub trades: Option<TradeStats>,
    pub yearly: Vec<PeriodRow>,
    pub warnings: Vec<Warning>,
    /// The backtest that comes to this row, on the data version read here; null: its values are not valid.
    pub request: Option<BacktestRequest>,
    /// Why it has no result, located in request.
    pub error: Option<ErrorBody>,
}
