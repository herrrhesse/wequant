//! A finished backtest as the tables its record keeps (docs/app-format.md, 回测记录; Python's are wequant/runs): what
//! the account did, what was decided and why. [`parts`] makes them the parts of a record file, [`Tables`] reads them
//! back, each when it is asked for. The record's JSON documents are the service's.

mod read;
mod write;

use std::sync::Arc;

use crate::account::Ledger;
use crate::strategy::Pick;

pub use read::Tables;
pub use write::parts;

/// A name that many rows share: a step's, a rule's, a kind's.
pub type Name = Arc<str>;

/// What a backtest leaves. A row is a day of dates, a column a stock of codes, both as the backtest's panel has them;
/// of a record read back, dates are the run's days and codes the stocks it names.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frames {
    /// Days since 1970-01-01, ascending.
    pub dates: Vec<i32>,
    pub codes: Vec<String>,
    pub ledger: Ledger,
    /// The benchmark's close on each day of the ledger, NaN where it has none; None for a run without a benchmark.
    pub benchmark: Option<Vec<f64>>,
    pub picks: Vec<Pick>,
    pub funnel: Vec<Step>,
    /// Of the universe, each pool item and each step.
    pub verdicts: Vec<Judged>,
    pub decisions: Vec<Decision>,
    pub anomalies: Vec<Use>,
    /// None for a strategy that marks nothing to be sold.
    pub exits: Option<Vec<Exit>>,
    /// Every day of the ledger; None for a strategy without a market condition.
    pub market: Option<Vec<MarketDay>>,
}

/// What the market condition said at a day's close, and what came of it.
#[derive(Clone, Debug, PartialEq)]
pub struct MarketDay {
    pub row: usize,
    /// It is met; None without a value, which reason tells: no_bar, too_few_bars or no_value.
    pub holds: Option<bool>,
    pub reason: Option<Name>,
    /// The strategy looked at it: every day where it sells all, else the decision days.
    pub looked: bool,
    /// What it did because of it: sell_all with something to sell, else no_buys on a decision day.
    pub action: Option<Name>,
}

/// A step of a decision day's funnel.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub row: usize,
    pub step: Name,
    pub passed: u32,
    /// None for a step that takes no stock out: a member of a group.
    pub left: Option<u32>,
}

/// What one thing a stock is judged by said of each of the decisions, in their order; None without a value.
#[derive(Clone, Debug, PartialEq)]
pub struct Judged {
    pub name: Name,
    pub verdicts: Vec<Option<bool>>,
}

/// What a decision day made of a stock that was held, a target or a backup. Every other one was looked at and left
/// alone.
#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    pub row: usize,
    pub col: usize,
    pub scored: bool,
    pub rank: Option<u32>,
    pub held: bool,
    /// buy, keep, sell, wait or none.
    pub action: Name,
    pub sell: Option<Sell>,
}

/// Why a held stock was no target.
#[derive(Clone, Debug, PartialEq)]
pub struct Sell {
    /// universe, filter, no_score, rank or slots.
    pub kind: Name,
    pub step: Option<Name>,
    pub rank: Option<u32>,
    pub limit: Option<u32>,
}

/// A use of an anomalous cell (wequant/backtest/anomalies.py).
#[derive(Clone, Debug, PartialEq)]
pub struct Use {
    /// The decision day, the fill day or the valued close.
    pub row: usize,
    pub col: usize,
    /// signal, fill or valuation.
    pub channel: Name,
    /// Of the panel, so it may be before the run's days.
    pub anomaly_date: i32,
    pub kind: Name,
    pub class: Name,
    pub level: Name,
    /// Of a signal: the first root that read the cell, whether that reads a stock's whole history, and the decision.
    pub root: Option<Name>,
    pub full_history: Option<bool>,
    pub decision: Option<Name>,
    /// Of a fill: filled, partial, or why the order was rejected; and the order's row.
    pub order_status: Option<Name>,
    pub seq: u32,
    /// Of a valuation: the holding's yuan, and its part of the equity.
    pub value: Option<f64>,
    pub share: Option<f64>,
}

/// A holding that a sell rule marks at a day's close (wequant/backtest/holding.py, EXITS), its order the next day.
#[derive(Clone, Debug, PartialEq)]
pub struct Exit {
    pub row: usize,
    pub col: usize,
    pub rule: Name,
    /// The day the rule first marked it.
    pub first: i32,
    /// The drop or the gain; None for a rule without one.
    pub value: Option<f64>,
    /// Yuan, in the prices of the day it was first marked.
    pub cost: f64,
    pub close: Option<f64>,
    pub peak: f64,
    /// Of max_hold: the days held and the most.
    pub days: Option<u32>,
    pub limit: Option<u32>,
    /// Of a sell formula.
    pub name: Option<Name>,
    pub period: Option<Name>,
}
