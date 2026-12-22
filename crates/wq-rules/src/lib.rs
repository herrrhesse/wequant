//! Exchange trading rules by board and date, bit for bit the Python wequant.rules: the rule book, price limits, lots,
//! fees, delisting periods and the limit check. The rule books are the Python package's own files, so there is one
//! copy of each.

pub mod book;
pub mod check;
pub mod codes;
pub mod date;
pub mod decimal;
pub mod delisting;
pub mod fees;
pub mod limits;
pub mod lots;
pub mod rounding;

pub use book::{Basis, Board, BookError, Exchange, RuleBook};

/// The packaged rule book (wequant/rules/rules.toml).
pub const RULES_TOML: &str = include_str!("../../../wequant/rules/rules.toml");
/// The delisting periods (wequant/rules/delisting.toml).
pub const DELISTING_TOML: &str = include_str!("../../../wequant/rules/delisting.toml");
