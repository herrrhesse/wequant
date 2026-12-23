//! TDX-style formula text (wequant/formula, S4.1): read, compiled into expression trees, and trees written back as
//! text.

mod compile;
mod difflib;
mod format;
pub mod names;
pub mod syntax;

pub use compile::{CONDITION_ROLES, CompileError, Compiled, MAX_TEXT, PERIODS, Term, Variable, compile_formula};
pub use difflib::close_match;
pub use format::{EMPTY_ARGUMENT, format_formula};
pub use names::LOT;
pub use syntax::{FormulaError, MAX_NESTING, Span};
