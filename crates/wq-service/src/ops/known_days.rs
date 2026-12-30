//! The trading days after the data's (wequant/service/schedule.py known_days, following): the exchange's published ones
//! (wq_store::TradingDays), then weekdays but the few that are closed every year, an estimate another holiday may move.
//! Without a published calendar, only those.

use std::path::Path;

use wq_core::panel::weekday;
use wq_store::date::civil_from_days;
use wq_store::{Store, TradingDays};

use super::data::incomplete;
use crate::models::DaySource;
use crate::operations::Answer;

/// Days after the last known one whose weekdays are taken for trading days: enough for a few monthly decisions.
const ESTIMATED_DAYS: i32 = 400;
const UNREADABLE: &str =
    "交易日历（trading_days.json）读不出来，不知道数据之后哪天开市：更新一次数据会重新写好它，或者从备份恢复这个文件";

/// home's published calendar; data_root_incomplete where it is there and does not read.
pub(super) fn published(home: &Path) -> Answer<Option<TradingDays>> {
    TradingDays::read(home).map_err(|error| incomplete(error.to_string(), Some(UNREADABLE.into()), vec![]))
}

/// The trading days after last, each with where it is known from.
pub(super) fn later(last: i32, published: Option<&TradingDays>) -> impl Iterator<Item = (i32, DaySource)> {
    let days = published.map_or(&[][..], |calendar| calendar.after(last));
    let covered = published.map_or(last, |calendar| calendar.until.max(last));
    let estimated = (covered + 1..=covered + ESTIMATED_DAYS).filter(|&day| weekday(day) < 5 && !closed_every_year(day));
    let known = days.iter().map(|&day| (day, DaySource::Calendar));
    known.chain(estimated.map(|day| (day, DaySource::Estimated)))
}

/// New Year's Day, Labour Day and the first days of October: the holidays with the same dates each year.
fn closed_every_year(day: i32) -> bool {
    let (_, month, day) = civil_from_days(day);
    matches!((month, day), (1 | 5, 1) | (10, 1..=3))
}

/// The trading days from first on, the data's and those after them, each with where it is known from.
pub(super) fn from(first: i32, store: &Store, published: Option<&TradingDays>) -> (Vec<i32>, Vec<DaySource>) {
    let calendar = store.calendar();
    let stored = calendar.iter().map(|&day| (day, DaySource::Stored));
    let after = calendar.last().map(|&last| later(last, published));
    let known = stored.chain(after.into_iter().flatten());
    known.filter(|&(day, _)| day >= first).unzip()
}

/// The trading day after last: it tells whether the week and the month of last have ended.
// TODO: a cache of values read from weeks or months has this day in its key: with another calendar, the last week of
// the same version differs. And the record of a run or a screen says which day it was and where it was known from.
pub(super) fn following(last: i32, published: Option<&TradingDays>) -> (i32, DaySource) {
    later(last, published).next().expect("400 days hold a weekday")
}

#[cfg(test)]
mod tests {
    use wq_store::date::{iso, parse_iso};

    use super::*;

    #[test]
    fn an_estimate_leaves_out_the_days_that_are_closed_every_year() {
        // 1 May and 1 January are Fridays, 1 and 2 October a Thursday and a Friday
        for (last, next) in [
            ("2026-04-30", "2026-05-04"),
            ("2026-09-30", "2026-10-05"),
            ("2026-12-31", "2027-01-04"),
        ] {
            let (day, source) = following(parse_iso(last).unwrap(), None);
            assert_eq!(
                (iso(day).as_str(), source),
                (next, DaySource::Estimated),
                "after {last}"
            );
        }
    }
}
