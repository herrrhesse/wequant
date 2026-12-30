//! list_days and list_days_bound (wequant.panel.build.list_days, earlier_days, list_days_bound).

use wq_store::Matrix;
use wq_store::date::year_of;

use super::{Inputs, row_on_or_after};

/// More weekdays than the exchanges close in any year (HOLIDAY_WEEKDAYS: 18 to 20 since 2010).
const HOLIDAY_WEEKDAYS: i64 = 22;

/// Trading days from each code's listing day (list_date, else first_date), that day counted as 1 and suspended days
/// too, 0 before it; a listing before the calendar adds earlier_days. And whether that is a lower bound: the
/// listing day unknown or before the calendar.
pub fn list_days(inputs: &Inputs) -> (Matrix<i16>, Vec<bool>) {
    let (rows, cols) = inputs.shape();
    let start = inputs.calendar.first().copied().unwrap_or(i32::MAX);
    let mut days = Matrix::filled(rows, cols, 0i16);
    let mut bound = vec![false; cols];
    for (col, listed) in inputs.securities.iter().enumerate() {
        let Some(listed) = listed else { continue };
        bound[col] = listed.list_date.is_none_or(|d| d < start);
        let day = listed.list_date.unwrap_or(listed.first_date);
        let first = row_on_or_after(&inputs.calendar, day) as i64;
        let earlier = earlier_days(day, start);
        for (row, cell) in days.column_mut(col).iter_mut().enumerate() {
            let row = row as i64;
            let counted = (row - first + 1).max(0) + if row >= first { earlier } else { 0 };
            *cell = counted.min(i64::from(i16::MAX)) as i16;
        }
    }
    (days, bound)
}

/// A lower bound of the trading days from a listing day to start, 0 for one on or after it: the weekdays between,
/// less HOLIDAY_WEEKDAYS for each calendar year they touch.
pub fn earlier_days(listed: i32, start: i32) -> i64 {
    if listed >= start {
        return 0;
    }
    let years = i64::from(year_of(start) - year_of(listed));
    (weekdays(listed, start) - HOLIDAY_WEEKDAYS * (years + 1)).max(0)
}

/// Monday to Friday days in [begin, end), begin <= end (numpy busday_count with its default week).
pub fn weekdays(begin: i32, end: i32) -> i64 {
    let span = i64::from(end - begin);
    let whole = span / 7 * 5;
    let rest = (0..span % 7).filter(|k| weekday(begin + *k as i32) < 5).count() as i64;
    whole + rest
}

/// 0 for Monday to 6 for Sunday; 1970-01-01 was a Thursday.
fn weekday(day: i32) -> i32 {
    (day + 3).rem_euclid(7)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wq_store::date::days_from_civil;

    #[test]
    fn weekdays_skip_saturdays_and_sundays() {
        let monday = days_from_civil(2024, 1, 1);
        assert_eq!(weekday(monday), 0);
        assert_eq!(weekdays(monday, monday + 7), 5);
        assert_eq!(weekdays(monday + 5, monday + 7), 0); // the weekend alone
        assert_eq!(weekdays(monday + 4, monday + 10), 4); // Friday, then Monday to Wednesday
    }

    #[test]
    fn a_listing_before_the_calendar_takes_holidays_off_each_year_it_touches() {
        let start = days_from_civil(2024, 1, 2);
        let listed = days_from_civil(2022, 1, 3); // 521 weekdays to start, over 2022, 2023 and 2024
        assert_eq!(weekdays(listed, start), 521);
        assert_eq!(earlier_days(listed, start), 521 - 22 * 3);
    }

    #[test]
    fn a_listing_on_or_after_the_calendar_adds_nothing() {
        let start = days_from_civil(2024, 1, 2);
        assert_eq!(earlier_days(start, start), 0);
        assert_eq!(earlier_days(start + 30, start), 0);
    }
}
