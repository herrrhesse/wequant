//! Money as whole 厘 in i64. It never wraps: a sum or a value beyond i64 ends the run (AccountError::Overflow).

use crate::account::AccountError;
use crate::account::execution::{FEN, LI};

pub fn add(a: i64, b: i64) -> Result<i64, AccountError> {
    a.checked_add(b).ok_or(AccountError::Overflow)
}

/// The cash left after the costs, below 0 when it does not pay for them; None beyond i64.
pub fn pay(cash: i64, costs: &[i64]) -> Option<i64> {
    costs.iter().try_fold(cash, |cash, &cost| cash.checked_sub(cost))
}

/// The whole shares of a quantity; more than an i64 holds are more than any cash buys.
pub fn whole(shares: f64) -> i64 {
    shares.floor() as i64
}

/// A price in 厘.
pub fn li(price: f64) -> i64 {
    (price * LI as f64).round_ties_even() as i64
}

/// The float Python's division gives, up to 2^53 厘 (9 万亿元); past that Python divides its int cash exactly and may
/// differ in the last bit.
pub fn yuan(li: i64) -> f64 {
    li as f64 / LI as f64
}

/// 厘 for shares at li 厘 each: the whole shares exactly, a fraction half up to the fen.
pub fn proceeds(shares: f64, li: i64) -> Result<i64, AccountError> {
    let count = whole(shares);
    let fraction = ((shares - count as f64) * li as f64 / FEN as f64 + 0.5).floor() as i64 * FEN;
    let value = count.checked_mul(li).ok_or(AccountError::Overflow)?;
    add(value, fraction)
}
