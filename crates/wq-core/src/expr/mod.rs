//! Signal expressions (wequant/expr): checked trees of panel fields and operators, with one canonical JSON form, and
//! their values on a panel.

mod apply;
mod cache;
mod evaluate;
mod grid;
mod leaves;
mod lookback;
mod market;
mod tree;
mod value;
pub mod vocab;

pub use cache::{Cache, panel_key};
pub use evaluate::{EvalError, evaluate, evaluate_all, evaluate_periods};
pub use grid::Grid;
pub use leaves::field;
pub use lookback::{fields, lookback, periods};
pub use market::{Ask, Cells, GoOn, Rankings, evaluate_market, needs};
pub use tree::{Arg, Expr, ExprError, Input, MAX_BARS, MAX_DEPTH, MAX_NODES, Node, from_form, is_code};
pub use value::Value;
pub use vocab::Kind;
