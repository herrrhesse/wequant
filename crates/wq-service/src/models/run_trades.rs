//! The request and result types of runs_trades: what each stock a run bought and sold made or lost.

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::OrderCause;
use crate::types::{Date, Param};

/// What ended a trade: a rebalance that no longer chose the stock, the sell rule that hit, the market condition that was
/// not met, the rule for delistings, or unrecorded where the run has no decision that explains the sale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum TradeExit {
    Rebalance,
    StopLoss,
    TakeProfit,
    TrailingStop,
    MaxHold,
    SellFormula,
    Market,
    Delisting,
    Unrecorded,
}

impl TradeExit {
    /// The kind of the last sale's cause.
    pub fn of(cause: OrderCause) -> TradeExit {
        match cause {
            OrderCause::StopLoss => TradeExit::StopLoss,
            OrderCause::TakeProfit => TradeExit::TakeProfit,
            OrderCause::TrailingStop => TradeExit::TrailingStop,
            OrderCause::MaxHold => TradeExit::MaxHold,
            OrderCause::SellFormula => TradeExit::SellFormula,
            OrderCause::Market => TradeExit::Market,
            OrderCause::Delisting => TradeExit::Delisting,
            OrderCause::Unrecorded => TradeExit::Unrecorded,
            OrderCause::Enter
            | OrderCause::Backup
            | OrderCause::Rebalance
            | OrderCause::ExitPool
            | OrderCause::ExitFilter
            | OrderCause::ExitNoScore
            | OrderCause::ExitRank
            | OrderCause::ExitSlots => TradeExit::Rebalance,
        }
    }
}

/// What the trades are sorted by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum TradeSort {
    Bought,
    #[default]
    Sold,
    Days,
    Invested,
    Profit,
    ProfitRate,
}

/// The trades of a run, filtered, sorted and paged. A trade is a stock from its first purchase, with none of it held,
/// until all of it is sold.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct TradesRequest {
    #[serde(default = "TradesRequest::default_limit")]
    #[schemars(range(min = 1, max = 500))]
    pub limit: i64,
    #[serde(default)]
    #[schemars(range(min = 0))]
    pub offset: i64,
    #[schemars(length(min = 1))]
    pub id: String,
    /// The trades still held at the end instead of those that have ended.
    #[serde(default)]
    pub held: bool,
    /// Only those that ended this way; null: all. Of no effect on those still held.
    #[serde(default)]
    pub exit: Option<TradeExit>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub sort: TradeSort,
    /// The largest or latest first; equal ones stay in the order they ended.
    #[serde(default = "TradesRequest::default_descending")]
    pub descending: bool,
}

impl TradesRequest {
    pub(crate) fn default_limit() -> i64 {
        100
    }

    pub(crate) fn default_descending() -> bool {
        true
    }
}

/// A page of trades, and what all of the run's trades came to, whatever page or filter is asked for: the profits of
/// closed and held are together the run's last equity less its cash at the start.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct TradesPage {
    pub total: i64,
    pub offset: i64,
    pub limit: i64,
    pub rows: Vec<TradeRow>,
    pub closed: TradeStats,
    /// By what ended them, each with a trade.
    pub by_exit: Vec<TradesOfExit>,
    pub held: HeldTrades,
}

/// A trade. Its money is what moved, costs and slippage included; dividends are in the profit, as the run turns them
/// into shares.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct TradeRow {
    pub code: String,
    /// The stock's name today (newest store version); null when no source gave one.
    pub name: Option<String>,
    /// The day of its first purchase.
    pub bought: Date,
    /// The day the last of it was sold; null: still held.
    pub sold: Option<Date>,
    /// How many closes it was held at.
    pub days: i64,
    /// Yuan: the most of one's own money that was in it, purchases less sales so far. Not all purchases added up.
    pub invested: f64,
    /// Yuan the sales returned.
    pub returned: f64,
    /// Yuan it is worth at the run's last close; null: sold.
    pub value: Option<f64>,
    /// Yuan.
    pub profit: f64,
    /// profit over invested.
    pub profit_rate: f64,
    /// What ended it (labels.trade_exits); null: still held.
    pub exit: Option<TradeExit>,
    /// Why its last sale was placed, as OrderRow has it; null: still held.
    pub cause: Option<OrderCause>,
    pub cause_params: IndexMap<String, Option<Param>>,
}

/// What some trades that have ended came to. One that neither gained nor lost counts as neither; null: no trade to take
/// a mean of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct TradeStats {
    pub trades: i64,
    pub wins: i64,
    pub losses: i64,
    pub win_rate: Option<f64>,
    /// Yuan.
    pub mean_gain: Option<f64>,
    pub mean_gain_rate: Option<f64>,
    /// Yuan, below 0.
    pub mean_loss: Option<f64>,
    pub mean_loss_rate: Option<f64>,
    pub mean_days: Option<f64>,
    /// Yuan.
    pub profit: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct TradesOfExit {
    pub exit: TradeExit,
    pub stats: TradeStats,
}

/// The trades still held at the run's last close.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct HeldTrades {
    pub count: i64,
    /// Yuan, of what they are worth at the last close.
    pub profit: f64,
}
