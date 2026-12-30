//! The request and result types of wequant/service/runs.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// Archived runs, newest first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RunsListRequest {
    #[serde(default = "RunsListRequest::default_limit")]
    #[schemars(range(min = 1, max = 500))]
    pub limit: i64,
    #[serde(default)]
    #[schemars(range(min = 0))]
    pub offset: i64,
    /// Only runs of this strategy content; null: all.
    #[serde(default)]
    #[schemars(regex(pattern = r"^[0-9a-f]{16}$"))]
    pub strategy_hash: Option<String>,
}

impl RunsListRequest {
    pub(crate) fn default_limit() -> i64 {
        100
    }
}

impl Default for RunsListRequest {
    fn default() -> Self {
        RunsListRequest {
            limit: RunsListRequest::default_limit(),
            offset: Default::default(),
            strategy_hash: Default::default(),
        }
    }
}

/// Archived runs, newest first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RunsPage {
    pub total: i64,
    pub offset: i64,
    pub limit: i64,
    pub rows: Vec<RunRow>,
    /// Files of the runs folder the App cannot open as a run, by name, whatever page or strategy is asked for; total
    /// does not count them. A run listed before that only cannot be opened now stays in rows, and opening it says why.
    /// Left out when there is none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(extend("x-optional" = true))]
    pub unreadable: Vec<UnreadableRun>,
}

/// A run's file the App cannot open (the App's own model).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct UnreadableRun {
    /// Its name in the runs folder, such as 0123456789abcdef.wqrun.
    pub file: String,
    /// The run it would be; null: its name is none of a run.
    pub id: Option<String>,
    /// bad_file: it is damaged; saved_by_newer: it is sound, and reads once WeQuant is updated; bad_name: it holds
    /// another run than its name says, as a copy does; no_access, file_in_use and hash_mismatch: the system does not
    /// let it be read now, or the disk does not give it. Only one with bad_file and an id is to be deleted from a page.
    pub code: String,
    /// Its size.
    pub bytes: i64,
    /// When the file was written, UTC; null: the system does not say.
    pub modified_at: Option<String>,
    /// Why, in one Chinese sentence for the user.
    pub hint: String,
}

/// One archived run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RunRow {
    pub id: String,
    /// What the user calls it; null: it has no name of its own.
    pub name: Option<String>,
    pub engine: String,
    pub created_at: String,
    pub code_version: String,
    pub store_version: i64,
    /// The store version's display name, YYYYMMDD.N, as kept or as noted when the run was archived; null only for a
    /// run archived before names were noted whose version is gone.
    pub data_version_name: Option<String>,
    pub anchor: Date,
    pub start: Date,
    pub end: Date,
    #[schemars(regex(pattern = r"^[0-9a-f]{16}$"))]
    pub strategy_hash: String,
    pub saved_as: Vec<SavedRef>,
    /// What it began with, in yuan.
    pub cash: f64,
    pub total_return: Option<f64>,
    pub annual_return: Option<f64>,
    pub sharpe: Option<f64>,
    pub max_drawdown: Option<f64>,
    /// Its store version is still kept.
    pub rerunnable: bool,
    /// Kept by the archive's size limit, and so is its store version by version cleanup.
    pub pinned: bool,
    /// Converted from the Python version, whose data the App does not have. It is the first reason why rerunnable is
    /// false, outdated the second; without either, the run's store version is not kept any more. Left out when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(extend("x-optional" = true))]
    pub from_python: bool,
    /// Computed by rules that have changed since: run again, it would come out otherwise. Left out when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(extend("x-optional" = true))]
    pub outdated: bool,
}

/// One archived run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RunRequest {
    #[schemars(length(min = 1))]
    pub id: String,
}

/// An archived run with its inputs, results and derived daily and period views.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RunDetail {
    pub id: String,
    /// What the user calls it; null: it has no name of its own.
    pub name: Option<String>,
    pub engine: String,
    pub created_at: String,
    pub code_version: String,
    pub store_version: i64,
    /// The store version's display name, YYYYMMDD.N, as kept or as noted when the run was archived; null only for a
    /// run archived before names were noted whose version is gone.
    pub data_version_name: Option<String>,
    pub anchor: Date,
    pub start: Date,
    pub end: Date,
    #[schemars(regex(pattern = r"^[0-9a-f]{16}$"))]
    pub strategy_hash: String,
    pub saved_as: Vec<SavedRef>,
    pub total_return: Option<f64>,
    pub annual_return: Option<f64>,
    pub sharpe: Option<f64>,
    pub max_drawdown: Option<f64>,
    /// Its store version is still kept.
    pub rerunnable: bool,
    /// Kept by the archive's size limit, and so is its store version by version cleanup.
    pub pinned: bool,
    /// Converted from the Python version, whose data the App does not have. It is the first reason why rerunnable is
    /// false, outdated the second; without either, the run's store version is not kept any more. Left out when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(extend("x-optional" = true))]
    pub from_python: bool,
    /// Computed by rules that have changed since: run again, it would come out otherwise. Left out when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(extend("x-optional" = true))]
    pub outdated: bool,
    pub strategy: StrategySpec,
    pub execution: ExecutionSpec,
    pub data: DataSpec,
    pub cash: f64,
    pub benchmark: Option<String>,
    pub metrics_spec: MetricSpecModel,
    pub versions: IndexMap<String, i64>,
    pub metrics: IndexMap<String, MetricOut>,
    pub orders: OrderCounts,
    pub delisted: Vec<DelistedRow>,
    pub anomalies: Option<DataAnomaly>,
    pub warnings: Vec<Warning>,
    pub fees: Vec<FeeRule>,
    pub daily: Vec<DailyRow>,
    pub periods: Periods,
    /// What its market condition said over its days; null: it has none.
    pub market: Option<MarketSummary>,
}

/// A stamp-tax or transfer-fee rule in force during the run, for display.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FeeRule {
    pub table: FeeTable,
    pub id: String,
    pub since: Date,
    /// The day before the next rule of its table; null: in force to the run's end.
    pub until: Option<Date>,
    /// null: both exchanges.
    pub exchanges: Option<Vec<String>>,
    pub buy_rate: f64,
    pub sell_rate: f64,
    /// Transfer fee on the trade value or on par value; null: stamp tax.
    pub basis: Option<FeeBasis>,
    /// The rule's confirm note; null: primary source known.
    pub note: Option<String>,
}

/// One day of a run, the base day first; the derived columns use wequant.analytics' definitions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct DailyRow {
    pub date: Date,
    pub equity: f64,
    pub cash: f64,
    pub bought: f64,
    /// Yuan, delisting cash included.
    pub sold: f64,
    /// Index close; null: no benchmark or no close that day.
    pub benchmark: Option<f64>,
    pub positions: i64,
    /// Yuan of holdings at the close.
    pub invested: f64,
    /// equity / initial cash, 1 on the base day.
    pub nav: f64,
    /// The benchmark scaled to nav on its first day with a close (nav that day, so 1 when that is the base day); null:
    /// no benchmark, no close that day, or a day before its first close.
    pub benchmark_nav: Option<f64>,
    /// nav / benchmark_nav - 1; null with benchmark_nav.
    pub excess: Option<f64>,
    /// 1 - nav / its running maximum.
    pub drawdown: f64,
    /// invested / equity.
    pub exposure: f64,
}

/// Returns by year and by month.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Periods {
    pub year: Vec<PeriodRow>,
    pub month: Vec<PeriodRow>,
}

/// One year or month of a run, not annualised.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct PeriodRow {
    /// "2024" or "2024-03".
    pub period: String,
    #[serde(rename = "return")]
    pub return_: f64,
    /// null: no benchmark, or a missing close in the period.
    pub benchmark_return: Option<f64>,
    /// (1 + return) / (1 + benchmark_return) - 1.
    pub excess: Option<f64>,
    /// Within the period, from the previous period's last nav.
    pub max_drawdown: f64,
}

/// An archived run's Markdown report.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RunReport {
    pub id: String,
    /// The text backtest attaches with report true, from the archive.
    pub report: String,
}

/// A re-run compared byte for byte with the archive.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RunComparison {
    pub id: String,
    pub identical: bool,
    /// By file: what differs.
    pub differences: IndexMap<String, String>,
    /// e.g. a different code version.
    pub notes: Vec<String>,
}

/// Two archived runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RunDiffRequest {
    #[schemars(length(min = 1))]
    pub a: String,
    #[schemars(length(min = 1))]
    pub b: String,
}

/// How two runs' inputs and metrics differ.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RunDiff {
    pub a: String,
    pub b: String,
    /// One line per differing input: "path: old -> new".
    pub inputs: Vec<String>,
    pub metrics: Vec<MetricDiff>,
}

/// A metric that differs between two runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct MetricDiff {
    pub name: String,
    pub unit: String,
    pub a: Option<MetricValue>,
    pub b: Option<MetricValue>,
}

/// A run's orders, filtered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct OrdersRequest {
    #[serde(default = "OrdersRequest::default_limit")]
    #[schemars(range(min = 1, max = 500))]
    pub limit: i64,
    #[serde(default)]
    #[schemars(range(min = 0))]
    pub offset: i64,
    #[schemars(length(min = 1))]
    pub id: String,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub status: Option<OrderStatus>,
    #[serde(default)]
    pub side: Option<Side>,
    #[serde(default)]
    #[schemars(extend("x-check" = "iso_date"))]
    pub start: Option<Date>,
    #[serde(default)]
    #[schemars(extend("x-check" = "iso_date"))]
    pub end: Option<Date>,
}

impl OrdersRequest {
    pub(crate) fn default_limit() -> i64 {
        100
    }
}

/// Orders in archive order: date, batch, submission.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct OrdersPage {
    pub total: i64,
    pub offset: i64,
    pub limit: i64,
    pub rows: Vec<OrderRow>,
}

/// One day of a run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RunDayRequest {
    #[schemars(length(min = 1))]
    pub id: String,
    #[schemars(extend("x-check" = "iso_date"))]
    pub date: Date,
}

/// A day's holdings, decisions and orders.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RunDay {
    pub id: String,
    pub date: Date,
    pub equity: f64,
    pub cash: f64,
    /// By value, largest first.
    pub positions: Vec<PositionRow>,
    pub decision_day: bool,
    /// Empty when not a decision day.
    pub decisions: Vec<DecisionRow>,
    /// Filled, rejected and forced, in archive order.
    pub orders: Vec<OrderRow>,
    /// What the run's market condition said at the day's close; null: it has none.
    pub market: Option<MarketReading>,
}

/// A holding at a day's close.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct PositionRow {
    pub code: String,
    /// The stock's name today (newest store version); null when no source gave one.
    pub name: Option<String>,
    pub shares: f64,
    pub value: f64,
    /// value / equity.
    pub weight: f64,
}

/// A target, backup or held stock on a decision day.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct DecisionRow {
    pub code: String,
    /// The stock's name today (newest store version); null when no source gave one.
    pub name: Option<String>,
    pub role: Role,
    /// null: no score.
    pub rank: Option<i64>,
    /// null: not a target or backup (the archive keeps the picks' scores), or no score.
    pub score: Option<f64>,
    /// null: not a target.
    pub weight: Option<f64>,
    pub raw_weight: Option<f64>,
    pub held: bool,
    pub action: Action,
    /// sell only.
    pub sell_reason: Option<SellReason>,
}

/// A run's uses of anomalous data, filtered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct AnomaliesRequest {
    #[serde(default = "AnomaliesRequest::default_limit")]
    #[schemars(range(min = 1, max = 500))]
    pub limit: i64,
    #[serde(default)]
    #[schemars(range(min = 0))]
    pub offset: i64,
    #[schemars(length(min = 1))]
    pub id: String,
    #[serde(default)]
    pub channel: Option<Channel>,
    #[serde(default)]
    pub code: Option<String>,
}

impl AnomaliesRequest {
    pub(crate) fn default_limit() -> i64 {
        100
    }
}

/// Uses in archive order (date, code, channel, anomaly_date, kind, seq).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct AnomaliesPage {
    pub total: i64,
    pub offset: i64,
    pub limit: i64,
    pub rows: Vec<AnomalyUse>,
}
