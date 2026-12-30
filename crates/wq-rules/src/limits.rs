//! Price limits in 厘 from the rule book (wequant.rules.limits), one bar at a time.
//!
//! A limit is the preclose moved by the band and rounded half up to the tick, then kept at least one tick from the
//! preclose and at least one tick above zero.

use crate::book::{Board, RuleBook};
use crate::rounding::round_half_up;

/// limit_state: a band applies.
pub const LIMITED: i8 = 1;
/// limit_state: a rule sets no limit (a new listing's free days).
pub const FREE: i8 = 2;
/// limit_state: no rule, no preclose or no tick.
pub const UNKNOWN: i8 = 3;
/// Raised whenever the same data and rule book give other limits than before; 2: a new listing's days count from the
/// stock's listing date. A version with another number is computed again by the next update.
pub const LIMITS_FORMAT: i64 = 2;

/// What a bar's limits depend on: its board and day, its preclose (厘), whether it is ST, its listing date and its
/// listing day (1 on the listing date). None where the Python frame holds a null.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bar {
    pub board: Option<Board>,
    pub date: i32,
    pub preclose: Option<i32>,
    pub is_st: Option<bool>,
    pub list_date: Option<i32>,
    pub listing_day: Option<i32>,
}

/// A bar's limits: up and down in 厘 when LIMITED, the id of the rule that set them, and the limit_state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limit<'a> {
    pub up: Option<i64>,
    pub down: Option<i64>,
    pub rule: Option<&'a str>,
    pub state: i8,
}

/// Upper limit in 厘: pre raised by bp basis points, half up to the tick, at least one tick above pre.
pub fn up_price(pre: i64, bp: i64, tick: i64) -> i64 {
    let rounded = round_half_up(i128::from(pre) * i128::from(10_000 + bp), i128::from(10_000 * tick)) as i64 * tick;
    rounded.max(pre + tick)
}

/// Lower limit in 厘: pre lowered by bp basis points, half up to the tick, between one tick and pre - tick.
pub fn down_price(pre: i64, bp: i64, tick: i64) -> i64 {
    let rounded = round_half_up(i128::from(pre) * i128::from(10_000 - bp), i128::from(10_000 * tick)) as i64 * tick;
    rounded.min(pre - tick).max(tick)
}

/// The limits of one bar, as wequant.rules.limits.price_limits gives them for its row: the band and the tick in force
/// on its day, the new-listing rule in force on its listing date.
pub fn price_limit<'a>(book: &'a RuleBook, bar: &Bar) -> Limit<'a> {
    let band = bar.board.and_then(|b| book.band(b, bar.date));
    let tick = bar.board.and_then(|b| book.lot(b, bar.date)).map(|lot| lot.tick);
    let listing = bar
        .board
        .zip(bar.list_date)
        .and_then(|(b, day)| book.new_listing(b, day));
    let free = matches!((bar.listing_day, listing), (Some(day), Some(l)) if i64::from(day) <= l.free_days);
    let first_bp = listing
        .and_then(|l| l.first_up_bp.zip(l.first_down_bp))
        .filter(|_| bar.listing_day == Some(1));
    let rule = if free || first_bp.is_some() {
        listing.map(|l| l.id.as_str())
    } else {
        band.map(|b| b.id.as_str())
    };
    let state = match (rule, free, bar.preclose, tick) {
        (None, _, _, _) => UNKNOWN,
        (Some(_), true, _, _) => FREE,
        (Some(_), false, Some(_), Some(_)) => LIMITED,
        _ => UNKNOWN,
    };
    let bp = band.map(|b| if bar.is_st == Some(true) { b.st_bp } else { b.normal_bp });
    let (up_bp, down_bp) = first_bp.map_or((bp, bp), |(up, down)| (Some(up), Some(down)));
    let priced = |bp: Option<i64>, price: fn(i64, i64, i64) -> i64| match (state, bar.preclose, bp, tick) {
        (LIMITED, Some(pre), Some(bp), Some(tick)) => Some(price(i64::from(pre), bp, tick)),
        _ => None,
    };
    Limit {
        up: priced(up_bp, up_price),
        down: priced(down_bp, down_price),
        rule,
        state,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::date::days_from_civil;

    fn bar(board: Board, preclose: i32) -> Bar {
        Bar {
            board: Some(board),
            date: days_from_civil(2024, 6, 3),
            preclose: Some(preclose),
            is_st: Some(false),
            list_date: None,
            listing_day: None,
        }
    }

    #[test]
    fn a_main_board_stock_at_ten_yuan_may_move_one_yuan() {
        let limit = price_limit(RuleBook::packaged(), &bar(Board::Main, 10_000));
        assert_eq!(
            (limit.up, limit.down, limit.state),
            (Some(11_000), Some(9_000), LIMITED)
        );
    }

    #[test]
    fn a_limit_rounds_half_up_to_the_fen() {
        assert_eq!(up_price(10_050, 1000, 10), 11_060); // 11.055 元 rounds up to 11.06
        assert_eq!(down_price(10_050, 1000, 10), 9_050); // 9.045 元 rounds up to 9.05
    }

    #[test]
    fn a_limit_stays_a_tick_from_the_preclose_and_above_zero() {
        assert_eq!(up_price(10, 1000, 10), 20);
        assert_eq!(down_price(10, 1000, 10), 10);
    }

    #[test]
    fn a_bar_without_a_preclose_has_unknown_limits() {
        let limit = price_limit(
            RuleBook::packaged(),
            &Bar {
                preclose: None,
                ..bar(Board::Main, 0)
            },
        );
        assert_eq!((limit.up, limit.state), (None, UNKNOWN));
    }

    #[test]
    fn a_new_listings_free_days_have_no_limit() {
        let day = days_from_civil(2024, 6, 3);
        let listed = Bar {
            list_date: Some(day),
            listing_day: Some(1),
            ..bar(Board::Main, 10_000)
        };
        let limit = price_limit(RuleBook::packaged(), &listed);
        assert_eq!((limit.up, limit.rule, limit.state), (None, Some("ipo-main-2023"), FREE));
    }
}
