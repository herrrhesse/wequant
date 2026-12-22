//! Strategies (wequant/strategy): what a rebalance strategy holds and when, read from its form and checked, with one
//! canonical form and a hash.

mod checks;
pub mod compile;
pub mod errors;
pub mod form;
mod section;
#[allow(clippy::module_inception)] // the module of strategy.py, as its siblings follow their Python modules
mod strategy;
pub mod summary;

pub use checks::{POOL_BOARDS, RESERVED};
pub use errors::{FormError, Key, Position, SpecError, SpecErrors};
pub use form::{Date, FORMULA, Int, Source, Sourced, identity};
pub use section::{py_sum, weight_shares};
pub use strategy::{
    Condition, Factor, Filter, Group, MODES, PERIODS, PREFERS, Pool, SELL_MODES, SH_SZ, STRATEGY_VERSION, Sell, Stocks,
    Strategy, WEIGHTINGS,
};
