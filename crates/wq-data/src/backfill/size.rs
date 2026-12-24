//! How much work the pieces of a backfill are: of one that runs, and of one that is only thought of.

use super::first_of;
use crate::downloads::{FACTOR_SECONDS, INDEX_SECONDS, MERGE_SECONDS, history_seconds};
use crate::update::pace::Expected;

/// A stock's days in a year, for how long its history and a merge of it take.
const TRADING_DAYS: usize = 243;

/// How much work a piece is.
#[derive(Clone, Debug, PartialEq)]
pub struct Size {
    /// The stocks to ask for, and those of them the version has not: they get its days too, and a factor table.
    pub stocks: usize,
    pub new: usize,
    /// Its trading days, those left after it, and those of the version before it.
    pub(super) days: usize,
    pub(super) left: usize,
    pub(super) held: usize,
}

impl Size {
    /// The stages ahead; the days left are taken to cost as much each as these.
    pub(super) fn expected(&self) -> [Expected; 6] {
        let history = |days: usize| history_seconds(days as f64 / TRADING_DAYS as f64);
        let (new, known) = (self.new as f64, (self.stocks - self.new) as f64);
        let stocks = known * history(self.days) + new * history(self.days + self.held);
        let factors = new * FACTOR_SECONDS;
        let merge = (self.stocks * (self.days + self.held)) as f64 * MERGE_SECONDS;
        let left = self.left as f64 / self.days as f64;
        [
            ("build_indexes", INDEX_SECONDS),
            ("build_stocks", stocks),
            ("build_factors", factors),
            ("build_merge", merge),
            ("build_commit", merge),
            ("later", left * (INDEX_SECONDS + stocks + factors + 2.0 * merge)),
        ]
    }

    pub fn seconds(&self) -> f64 {
        self.expected().iter().map(|(_, seconds)| seconds).sum()
    }
}

/// The pieces of a backfill of the days from since to last, the newest first, to a version of so many later ones. asks
/// tells of the days from one to another how many stocks a piece of them asks for, and how many of these no later piece
/// has, nor the version.
pub fn ahead(since: i32, mut last: i32, mut held: usize, asks: impl Fn(i32, i32) -> (usize, usize)) -> Vec<Size> {
    let mut pieces = Vec::new();
    while last >= since {
        let from = first_of(last).max(since);
        let (stocks, new) = asks(from, last);
        let days = ((last - from + 1) as usize * TRADING_DAYS).div_ceil(365);
        pieces.push(Size {
            stocks,
            new,
            days,
            left: 0,
            held,
        });
        held += days;
        last = from - 1;
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    /// By the measured speeds: 0.95 s for the year of days the version has, and 0.51 s for its factor table.
    #[test]
    fn a_stock_the_version_has_not_costs_its_later_days_and_a_factor_table_more() {
        let of = |new: usize| Size {
            stocks: 10,
            new,
            days: TRADING_DAYS,
            left: 0,
            held: TRADING_DAYS,
        };
        let more = of(1).seconds() - of(0).seconds();
        assert!((more - 1.46).abs() < 1e-6, "{more}");
    }
}
