//! The market condition of a strategy, and what it said in a screen and in a run (the App's own models).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{MarketAction, MarketUnknown, Period, PoolIndex};
use crate::types::{Date, ExprForm};

/// A condition on an index that has to be met for a strategy to buy, looked at at the close.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-strict" = true))]
pub struct MarketSpec {
    pub index: PoolIndex,
    /// A condition (bool) on the index's own bars, in points and unadjusted: C O H L V AMOUNT, and nothing that only
    /// stocks have.
    pub expr: ExprForm,
    /// While it is not met: no_buys: nothing is bought on a rebalance day, and what is held goes on as always;
    /// sell_all: that, and all that is held is sold the next day, looked at every day. It buys again on the first
    /// rebalance day that finds it met.
    #[serde(default = "MarketSpec::default_otherwise")]
    pub otherwise: MarketAction,
    #[serde(default = "MarketSpec::default_enabled")]
    pub enabled: bool,
}

impl MarketSpec {
    pub(crate) fn default_otherwise() -> MarketAction {
        MarketAction::NoBuys
    }
    pub(crate) fn default_enabled() -> bool {
        true
    }
}

/// What the strategy's market condition said at a day's close.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct MarketReading {
    pub index: PoolIndex,
    /// The index's Chinese name.
    pub name: String,
    /// The condition as it was written; of a run as WeQuant writes it, CLOSE for C: a record keeps no formula's text.
    pub text: String,
    /// The bars its formula is on.
    pub period: Period,
    pub otherwise: MarketAction,
    /// null: it has no value, which is neither: nothing is bought then, and nothing sold because of it.
    pub holds: Option<bool>,
    /// Why it has no value; null with one.
    pub reason: Option<MarketUnknown>,
    /// What it did at this close: sell_all: marked holdings to be sold; no_buys: a rebalance day buys nothing (a screen
    /// without holdings counts as one); null: nothing.
    pub action: Option<MarketAction>,
}

/// What a run's market condition said over its days.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct MarketSummary {
    pub index: PoolIndex,
    /// The index's Chinese name.
    pub name: String,
    /// The condition as WeQuant writes it, CLOSE for C: a record keeps no formula's text.
    pub text: String,
    /// The bars its formula is on.
    pub period: Period,
    pub otherwise: MarketAction,
    /// The days it was looked at: the rebalance days for no_buys, every trading day for sell_all.
    pub days: i64,
    /// On how many of them it was not met.
    pub not_met: i64,
    /// The spans in which it was not met, those that touch as one: from a day that found it so to the day before the
    /// next that was looked at. A day without a value is in none.
    pub periods: Vec<MarketSpan>,
    /// The days looked at on which it had no value; null: none.
    pub unknown: Option<MarketUnknownDays>,
}

/// From one day to another, both included.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct MarketSpan {
    pub start: Date,
    pub end: Date,
}

/// How many days, the first and the last of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct MarketUnknownDays {
    pub days: i64,
    pub start: Date,
    pub end: Date,
}
