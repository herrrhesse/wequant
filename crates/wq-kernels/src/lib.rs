//! TDX-style operators on date × stock grids, the Rust port of the Python `wequant.ops`.
//!
//! A grid has one row per trading day and one column per stock; NaN (and ±inf) means no value. Time-series
//! operators run over each stock's bars, skipping the days without one, and write their results back to the same
//! rows; cross-sectional operators run over each date's stocks with a value. Every operator does its arithmetic in
//! the order the Python version does, so the results are the same bit for bit.

mod arith;
mod drivers;
mod inputs;
mod logic;
mod rolling;
mod scan;
mod section;

pub use arith::{abs, add, div, ln, max, min, mul, sub};
pub use inputs::{KernelError, Value};
pub use logic::{and, between, eq, ge, gt, if_, le, lt, not, or};
pub use rolling::{
    avedev, corr, count, every, exist, hhv, hhvbars, llv, llvbars, ma, slope, std, stdp, sum, ts_rank, wma,
};
pub use scan::{barscount, barslast, cross, ema, ref_, sma, valuewhen};
pub use section::{cs_demean, cs_pct, cs_rank, cs_zscore};

/// The array crate the grids come from, for callers that view their own matrices as grids.
pub use ndarray;

/// A grid: rows are trading days, columns are stocks.
pub type Grid = ndarray::Array2<f64>;

/// What an operator returns: its grid, or why its arguments were refused.
pub type Result<T = Grid> = std::result::Result<T, KernelError>;
