//! Statutory fees of a fill: stamp tax and transfer fee, in 厘 rounded half up to the fen (wequant.rules.fees).
//! Commission is the broker's, not a rule.

use crate::book::{Basis, Exchange, Rate, RuleBook};
use crate::rounding::round_half_up;

/// 厘 per share: a par value of 1 元 is assumed for every stock.
pub const PAR: i64 = 1000;
/// 厘 per fen.
pub const FEN: i64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Buy,
    Sell,
}

/// The fees of one fill, in 厘.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fees {
    pub stamp_tax: i64,
    pub transfer_fee: i64,
}

impl Fees {
    pub fn total(&self) -> i64 {
        self.stamp_tax + self.transfer_fee
    }
}

/// The fees of a fill of whole shares at price 厘 on day; None when no stamp-tax or transfer-fee rule is in force yet
/// for the exchange (the Python version's LookupError).
pub fn trade_fees(book: &RuleBook, exchange: Exchange, day: i32, side: Side, shares: i64, price: i64) -> Option<Fees> {
    let stamp = book.stamp_tax(exchange, day)?;
    let transfer = book.transfer_fee(exchange, day)?;
    Some(Fees {
        stamp_tax: fee(stamp, side, shares, price),
        transfer_fee: fee(transfer, side, shares, price),
    })
}

fn fee(rate: &Rate, side: Side, shares: i64, price: i64) -> i64 {
    let base = i128::from(shares) * i128::from(if rate.basis == Basis::Par { PAR } else { price });
    let fraction = if side == Side::Buy { rate.buy } else { rate.sell };
    let fen = round_half_up(
        base * i128::from(fraction.num),
        i128::from(fraction.den) * i128::from(FEN),
    );
    (fen * i128::from(FEN)) as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::date::days_from_civil;

    #[test]
    fn stamp_tax_since_2023_08_28_is_half_a_permille_of_a_sale_only() {
        let day = days_from_civil(2024, 1, 2);
        let book = RuleBook::packaged();
        let sell = trade_fees(book, Exchange::Sz, day, Side::Sell, 1000, 10_000).unwrap();
        let buy = trade_fees(book, Exchange::Sz, day, Side::Buy, 1000, 10_000).unwrap();
        assert_eq!((sell.stamp_tax, buy.stamp_tax), (5_000, 0)); // 0.05% of 10,000 元 is 5 元
    }

    #[test]
    fn a_fee_rounds_half_up_to_the_fen() {
        let day = days_from_civil(2024, 1, 2);
        let fees = trade_fees(RuleBook::packaged(), Exchange::Sz, day, Side::Sell, 1, 10_010).unwrap();
        assert_eq!(fees.stamp_tax, 10); // 0.05% of 10.01 元 is 0.5005 分: one fen
    }
}
