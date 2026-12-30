//! TDX-style formula text (wequant/formula, S4.1): read, compiled into expression trees, and trees written back as
//! text.

mod compile;
mod difflib;
mod format;
pub mod names;
mod numbers;
pub mod syntax;

pub(crate) use compile::not_on_index;
pub use compile::{
    CONDITION_ROLES, CompileError, Compiled, MARKET, MAX_TEXT, PERIODS, Term, Variable, compile_formula,
    of_stocks_alone,
};
pub use difflib::close_match;
pub use format::{EMPTY_ARGUMENT, format_formula, written_numbers};
pub use names::LOT;
pub use numbers::{Written, numbers, with_number};
pub use syntax::{FormulaError, MAX_NESTING, Span};
