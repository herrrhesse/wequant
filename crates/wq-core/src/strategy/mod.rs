//! Strategies (wequant/strategy): what a rebalance strategy holds and when, read from its form and checked, with one
//! canonical form and a hash.

mod checks;
mod choose;
pub mod compile;
pub mod errors;
pub mod form;
mod frames;
mod funnel;
mod market;
mod numbers;
pub mod sanity;
mod schedule;
mod section;
mod select;
#[allow(clippy::module_inception)] // the module of strategy.py, as its siblings follow their Python modules
mod strategy;
pub mod summary;
mod warnings;

pub use checks::{POOL_BOARDS, RESERVED};
pub use choose::{Choice, choose, choose_with_rules};
pub use errors::{FormError, Key, Position, SpecError, SpecErrors};
pub use form::{Date, FORMULA, Int, Source, Sourced, identity};
pub use frames::{Detail, Pick, SellReason, decided, detail, picks};
pub use funnel::{FunnelRow, Reject, funnel, rejects};
pub use market::{MarketCondition, NO_BUYS, OTHERWISE, SELL_ALL, Unknown, Verdict};
pub use numbers::Number;
pub use schedule::{decision_rows, upcoming};
pub use section::{
    Evaluated, Named, Percentiles, Section, cross_section, percentiles, py_sum, section_by, weight_shares,
};
pub use select::{Plan, SelectError, Way, select};
pub use strategy::{
    Condition, Factor, Filter, Group, MODES, PERIODS, PREFERS, Pool, SELL_MODES, SH_SZ, STRATEGY_MEANING,
    STRATEGY_VERSION, Sell, Step, Stocks, Strategy, WEIGHTINGS,
};
pub use warnings::{decision_warnings, market_warnings};
