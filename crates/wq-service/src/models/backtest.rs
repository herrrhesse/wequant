//! The request and result types of wequant/service/backtest.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// A strategy (inline or saved) over a date range.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-after" = "strategy_or_saved"))]
pub struct BacktestRequest {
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
    /// Archive the run.
    #[serde(default = "BacktestRequest::default_save")]
    pub save: bool,
    /// Attach a Markdown report.
    #[serde(default)]
    pub report: bool,
    /// What to call the archived run, at most 80 characters in one line, blanks around them dropped; it changes neither
    /// the results nor the id. The same run archived before keeps the name it has. Null or blank: no name.
    #[serde(default)]
    #[schemars(length(max = 80), regex(pattern = r"^[^\x00-\x1f\x7f]*$"))]
    pub name: Option<String>,
}

impl BacktestRequest {
    pub(crate) fn default_cash() -> f64 {
        1000000.0
    }
    pub(crate) fn default_benchmark() -> Option<String> {
        Some("000300.SH".to_string())
    }
    pub(crate) fn default_save() -> bool {
        true
    }
}

impl Default for BacktestRequest {
    fn default() -> Self {
        BacktestRequest {
            data_version: Default::default(),
            strategy: Default::default(),
            saved: Default::default(),
            start: Default::default(),
            end: Default::default(),
            cash: BacktestRequest::default_cash(),
            execution: Default::default(),
            data: Default::default(),
            benchmark: BacktestRequest::default_benchmark(),
            metrics: Default::default(),
            save: BacktestRequest::default_save(),
            report: Default::default(),
            name: Default::default(),
        }
    }
}

/// A finished run's identity, metrics, orders, delisted holdings, anomalies and warnings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct BacktestResult {
    pub run_id: String,
    /// Archived (also when an identical run was already).
    pub saved: bool,
    /// The archived run's name: the one it had before, else the request's; null: none, or not archived.
    pub name: Option<String>,
    pub data_version: i64,
    /// The version's display name, YYYYMMDD.N: its last trade date, then which version of that day.
    pub data_version_name: String,
    #[schemars(regex(pattern = r"^[0-9a-f]{16}$"))]
    pub strategy_hash: String,
    pub saved_as: Vec<SavedRef>,
    pub start: Date,
    pub end: Date,
    /// Trading days after the base day.
    pub run_days: i64,
    /// Decision days in the run.
    pub decisions: i64,
    /// In compute_metrics' order.
    pub metrics: IndexMap<String, MetricOut>,
    pub orders: OrderCounts,
    /// Delisted holdings the run handled, by date.
    pub delisted: Vec<DelistedRow>,
    pub anomalies: Option<DataAnomaly>,
    pub warnings: Vec<Warning>,
    /// Markdown; null unless asked for.
    pub report: Option<String>,
    /// What its market condition said over the run's days; null: it has none.
    pub market: Option<MarketSummary>,
}
