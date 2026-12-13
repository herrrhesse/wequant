//! Valid order sizes under a board's lot rule (wequant.rules.lots).

use crate::book::Lot;

/// Largest valid buy order of at most qty shares; 0 below the board minimum.
pub fn max_buy(lot: &Lot, qty: i64) -> i64 {
    if qty < lot.min_qty {
        return 0;
    }
    lot.min_qty + (qty - lot.min_qty).div_euclid(lot.step) * lot.step
}

/// The whole (possibly fractional) position when qty covers it, else the largest valid order of whole shares of at
/// most qty. A partial sell is whole lots, which may include the position's whole odd remainder: odd lots go in one
/// order.
pub fn max_sell(lot: &Lot, qty: f64, position: f64) -> f64 {
    if qty >= position {
        return position;
    }
    let (whole, shares) = (position.floor() as i64, qty.floor() as i64);
    let odd = whole - max_buy(lot, whole);
    let with_odd = if odd <= shares {
        odd + max_buy(lot, shares - odd)
    } else {
        0
    };
    max_buy(lot, shares).max(with_odd) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lot(min_qty: i64, step: i64) -> Lot {
        Lot {
            id: "l".into(),
            board: crate::Board::Main,
            since: 0,
            min_qty,
            step,
            tick: 10,
            confirm: None,
        }
    }

    #[test]
    fn a_buy_is_whole_lots_and_nothing_below_the_minimum() {
        assert_eq!(max_buy(&lot(100, 100), 250), 200);
        assert_eq!(max_buy(&lot(100, 100), 99), 0);
    }

    #[test]
    fn a_star_buy_takes_any_share_above_two_hundred() {
        assert_eq!(max_buy(&lot(200, 1), 201), 201);
        assert_eq!(max_buy(&lot(200, 1), 199), 0);
    }

    #[test]
    fn a_sell_of_the_whole_position_takes_its_fraction_too() {
        assert_eq!(max_sell(&lot(100, 100), 500.0, 123.4), 123.4);
    }

    #[test]
    fn a_partial_sell_may_carry_the_odd_remainder() {
        // 250 held: the odd 50 and one lot make 150 of the 180 asked; whole lots alone make 100
        assert_eq!(max_sell(&lot(100, 100), 180.0, 250.0), 150.0);
    }
}
