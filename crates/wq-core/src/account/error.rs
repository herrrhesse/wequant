//! Why an account cannot go on.

use std::fmt;

/// Why an account cannot go on; a rejected order is no error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountError {
    /// The initial cash (Backtest refuses it before).
    Cash(String),
    /// A call out of turn: a trade while no day is open, a day opened twice.
    Turn(String),
    /// An order, or a target, no engine may send.
    Order(String),
    /// A column to buy has no price, today's or yesterday's.
    NoPrice,
    /// A traded stock whose lot or fee rule is not in force yet.
    NoRule(String),
    /// Money beyond 9.2e15 yuan.
    Overflow,
}

impl fmt::Display for AccountError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AccountError::Cash(message)
            | AccountError::Turn(message)
            | AccountError::Order(message)
            | AccountError::NoRule(message) => f.write_str(message),
            AccountError::NoPrice => {
                f.write_str("a column to buy has neither a fill price today nor a close yesterday")
            }
            AccountError::Overflow => f.write_str("the run's money grew beyond what it can be counted in"),
        }
    }
}

impl std::error::Error for AccountError {}
