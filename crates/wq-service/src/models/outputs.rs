//! The request and result types of wequant/service/outputs.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// A saved strategy version, for display.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct SavedRef {
    pub id: String,
    pub n: i64,
}

/// One warning, in the engine's order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Warning {
    /// snake_case, e.g. stale_holdings, data_anomaly, delisting_approximate.
    pub code: String,
    /// English, for logs: a fixed template filled from params.
    pub text: String,
    /// Every number and date of text (dates ISO, shares as 0..1); the frontend renders its own text from these.
    pub params: IndexMap<String, Option<Param>>,
}

/// How much anomalous data a result used; with exclude_day only the unavoidable remainder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct DataAnomaly {
    pub codes: i64,
    pub cells: i64,
    pub levels: LevelCounts,
    /// Cells by data_issues kind.
    pub kinds: IndexMap<String, i64>,
    /// Decisions whose signal windows read an anomalous cell.
    pub decisions: i64,
    /// Orders on anomalous cells.
    pub fills: i64,
    /// Largest share of equity held on anomalous cells.
    pub max_share: f64,
    /// null: no valuation use.
    pub max_share_day: Option<Date>,
    /// Uses exclusion cannot remove point-in-time (adjustment and gap classes).
    pub unavoidable: i64,
    /// The first 20 uses by date (all of them for a screen).
    pub sample: Vec<AnomalyUse>,
}

/// Anomalous cells used, by level.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct LevelCounts {
    pub error: i64,
    pub suspicious: i64,
    pub notice: i64,
}

/// One use of an anomalous cell by a run, a screen or an explain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct AnomalyUse {
    /// The decision day (signal), the fill day (fill) or the valued close (valuation).
    pub date: Date,
    pub code: String,
    pub channel: Channel,
    pub anomaly_date: Date,
    /// The data_issues kind.
    pub kind: String,
    /// The archive's class column: price, volume, bar, gap, limits, status or adjustment.
    pub anomaly_class: AnomalyClass,
    /// error, suspicious or notice.
    pub level: AnomalyLevel,
    /// Signal: the first root that read the cell; null otherwise.
    pub root: Option<String>,
    /// Signal: that root reads a stock's whole history; null otherwise.
    pub full_history: Option<bool>,
    /// Signal: the action (backtest) or role (screen, explain); null otherwise.
    pub decision: Option<AnomalyDecision>,
    /// Fill: filled, partial or the rejection reason; null otherwise.
    pub order_status: Option<String>,
    /// Valuation: yuan of the holding; null otherwise.
    pub value: Option<f64>,
    /// Valuation: of equity; null otherwise.
    pub share: Option<f64>,
    /// Fill: the order's row in the orders frame; 0 otherwise.
    pub seq: i64,
}

/// One metric of wequant.analytics.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct MetricOut {
    /// null: no value; see reason.
    pub value: Option<MetricValue>,
    /// fraction, ratio, days, count or date.
    pub unit: String,
    /// Why there is no value; null when there is one.
    pub reason: Option<String>,
}

/// Orders of a run by status; forced delisting exits counted apart.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct OrderCounts {
    pub total: i64,
    pub filled: i64,
    pub partial: i64,
    pub rejected: i64,
    pub rejected_by_reason: IndexMap<String, i64>,
    /// delist_write_down and delist_exit rows, not in the counts above.
    pub forced: IndexMap<String, i64>,
}

/// A delisted holding a run handled.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct DelistedRow {
    /// The trading day at whose open it was handled.
    pub date: Date,
    pub code: String,
    pub treatment: DelistedTreatment,
    pub shares: f64,
    /// Yuan at the last close.
    pub value: f64,
    /// Yuan returned as cash (0 for a write-down without recovery).
    pub cash: f64,
}

/// One order of a run, as archived.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct OrderRow {
    /// The fill day.
    pub date: Date,
    pub code: String,
    /// The stock's name today (newest store version); null when no source gave one.
    pub name: Option<String>,
    pub side: Side,
    pub status: OrderStatus,
    /// Shares asked for; null: the whole holding (a full exit).
    pub requested: Option<f64>,
    /// Shares filled.
    pub shares: f64,
    /// Yuan, raw fill price (0 for a write-down); null: no bar that day.
    pub price: Option<f64>,
    /// Yuan.
    pub value: f64,
    /// Yuan the stock traded that day; null: unknown.
    pub day_amount: Option<f64>,
    pub commission: f64,
    pub stamp_tax: f64,
    pub transfer_fee: f64,
    pub slippage: f64,
    /// Why rejected or partial, or delist_write_down / delist_exit; null: filled rebalance order.
    pub reason: Option<OrderReason>,
    /// Why the order was placed, from the run's decisions: a code of labels.order_causes; unrecorded when no decision
    /// row explains it.
    pub cause: OrderCause,
    /// The params the cause's sentence reads: rank, limit, step, weight or drift.
    pub cause_params: IndexMap<String, Option<Param>>,
}

/// Why a holding is sold on a decision day.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct SellReason {
    pub kind: SellReasonKind,
    /// The first pool item or chain step it failed, or the factor (or formula) without a value; null: not applicable.
    pub step: Option<String>,
    /// Its rank; null: not applicable.
    pub rank: Option<i64>,
    /// hold_rank or top_n; null: not applicable.
    pub limit: Option<i64>,
}
