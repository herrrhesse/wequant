//! Which trading days have closed (wequant.data.update: due_days and refresh).

use wq_source::{Query, Table};
use wq_store::date::{civil_from_days, days_from_civil, iso, parse_iso, year_of};
use wq_store::{Published, TradingDays};

/// Shanghai's hours before UTC, without daylight saving since 1991.
const SHANGHAI: i64 = 8 * 3600;
/// The time of day in Shanghai by which BaoStock has a day's bars: it loads them at about 17:30.
const PUBLISHED: i64 = 18 * 3600;
const DAY: i64 = 24 * 3600;

/// The day in Shanghai at now, in seconds since 1970.
pub fn today(now: i64) -> i32 {
    (now + SHANGHAI).div_euclid(DAY) as i32
}

/// The latest day whose bars BaoStock has if it is a trading day: today only once its time has come.
pub fn latest(now: i64) -> i32 {
    today(now) - i32::from((now + SHANGHAI).rem_euclid(DAY) < PUBLISHED)
}

/// Whether a trading day after last has closed by now: one of the calendar's, and after the days it covers, or without
/// one, any weekday. An estimate that names a holiday does no harm: the update brings a calendar that knows better.
pub fn is_due(calendar: Option<&TradingDays>, last: i32, now: i64) -> bool {
    closed_since(calendar, last, now) > 0
}

/// How many trading days after last have closed by now, estimated as [`is_due`] does.
pub fn closed_since(calendar: Option<&TradingDays>, last: i32, now: i64) -> usize {
    let latest = latest(now);
    let known = calendar.map_or(&[][..], |calendar| calendar.after(last));
    let covered = calendar.map_or(last, |calendar| calendar.until.max(last));
    let beyond = (covered + 1..=latest).filter(|&day| is_weekday(day)).count();
    known.partition_point(|&day| day <= latest) + beyond
}

/// The last trading day that has closed by now, estimated as [`is_due`] does; the latest day where nothing is known.
pub fn last_closed(calendar: Option<&TradingDays>, now: i64) -> i32 {
    let latest = latest(now);
    let covered = calendar.map_or(i32::MIN, |calendar| calendar.until);
    let beyond = (latest - 6..=latest)
        .rev()
        .find(|&day| day > covered && is_weekday(day));
    let known = calendar.map_or(&[][..], |calendar| calendar.after(i32::MIN));
    let last = known[..known.partition_point(|&day| day <= latest)].last();
    beyond.or(last.copied()).unwrap_or(latest)
}

/// When a day begins in Shanghai, in seconds since 1970.
pub fn midnight(day: i32) -> i64 {
    i64::from(day) * DAY - SHANGHAI
}

/// Monday to Friday: 1970-01-01 was a Thursday.
fn is_weekday(day: i32) -> bool {
    (day + 3).rem_euclid(7) < 5
}

/// The calendar an update asks for: from the start of last's year to the end of next year.
pub fn query(last: i32, now: i64) -> Query {
    let (year, ..) = civil_from_days(today(now));
    let (from, until) = (days_from_civil(year_of(last), 1, 1), days_from_civil(year + 1, 12, 31));
    Query::trade_dates(&iso(from), &iso(until))
}

/// The days a calendar's answer covers and the trading days among them; None for one that holds no calendar.
pub fn published(table: &Table) -> Option<Published> {
    if table.fields != ["calendar_date", "is_trading_day"] {
        return None;
    }
    let read = |row: &Vec<String>| Some((parse_iso(&row[0])?, row[1] == "1"));
    let days: Vec<(i32, bool)> = table.rows.iter().map(read).collect::<Option<_>>()?;
    let rising = days.is_sorted_by(|a, b| a.0 < b.0);
    let trading = days.iter().filter(|(_, trading)| *trading).map(|(day, _)| *day);
    let found = Published {
        from: days.first()?.0,
        until: days.last()?.0,
        days: trading.collect(),
    };
    (rising && !found.days.is_empty()).then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wq_store::date::parse_timestamp;

    fn at(text: &str) -> i64 {
        parse_timestamp(text).unwrap()
    }

    fn day(text: &str) -> i32 {
        parse_iso(text).unwrap()
    }

    #[test]
    fn a_day_has_closed_at_six_in_the_evening_in_shanghai() {
        for (now, closed) in [
            ("2024-03-06T09:59:59+00:00", "2024-03-05"),
            ("2024-03-06T10:00:00+00:00", "2024-03-06"),
            ("2024-03-06T15:59:59+00:00", "2024-03-06"),
            ("2024-03-06T16:00:00+00:00", "2024-03-06"),
            ("2024-12-31T16:00:00+00:00", "2024-12-31"),
        ] {
            assert_eq!(iso(latest(at(now))), closed, "{now}");
        }
    }

    /// 2024-03-08 is a Friday, the 11th a Monday.
    #[test]
    fn an_update_is_due_by_the_calendar_and_after_its_days_by_the_weekdays() {
        let calendar = |until: &str, days: &[&str]| {
            let days = Published {
                from: day("2024-03-01"),
                until: day(until),
                days: days.iter().map(|text| day(text)).collect(),
            };
            let root = std::env::temp_dir().join(format!("wq-due-{}-{until}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            let written = TradingDays::publish(&root, days, &[], "x", "2024-03-01T00:00:00+00:00").unwrap();
            std::fs::remove_dir_all(&root).unwrap();
            written
        };
        let (friday, monday) = ("2024-03-08T10:00:00+00:00", "2024-03-11T10:00:00+00:00");
        let due = |calendar: Option<&TradingDays>, last: &str, now: &str| is_due(calendar, day(last), at(now));
        let holiday = calendar("2024-12-31", &["2024-03-07", "2024-03-12"]); // the 8th and the 11th are none
        assert!(!due(Some(&holiday), "2024-03-07", monday));
        assert!(due(Some(&holiday), "2024-03-07", "2024-03-12T10:00:00+00:00"));
        assert!(due(Some(&holiday), "2024-03-06", friday));

        let ended = calendar("2024-03-08", &["2024-03-07"]);
        assert!(
            !due(Some(&ended), "2024-03-07", "2024-03-10T10:00:00+00:00"),
            "a weekend"
        );
        assert!(due(Some(&ended), "2024-03-07", monday));
        assert!(due(None, "2024-03-07", friday));
        assert!(!due(None, "2024-03-07", "2024-03-08T09:00:00+00:00"));
        assert!(!due(None, "2024-03-08", "2024-03-10T10:00:00+00:00"));

        let closed = |calendar: Option<&TradingDays>, now: &str| iso(last_closed(calendar, at(now)));
        assert_eq!(closed(Some(&holiday), monday), "2024-03-07");
        assert_eq!(closed(Some(&ended), "2024-03-10T10:00:00+00:00"), "2024-03-07");
        assert_eq!(closed(Some(&ended), monday), "2024-03-11");
        assert_eq!(closed(None, "2024-03-11T09:00:00+00:00"), "2024-03-08", "before 18:00");
    }

    #[test]
    fn a_calendar_is_asked_for_from_the_data_s_last_year_to_the_end_of_next_year() {
        let asked = query(day("2023-11-30"), at("2024-12-31T16:00:00+00:00")); // 2025 has begun in Shanghai
        assert_eq!(asked, Query::trade_dates("2023-01-01", "2026-12-31"));
    }

    #[test]
    fn an_answer_that_is_no_calendar_is_not_taken_for_one() {
        let table = |fields: &[&str], rows: &[[&str; 2]]| Table {
            fields: fields.iter().map(|f| f.to_string()).collect(),
            rows: rows.iter().map(|row| row.map(str::to_string).to_vec()).collect(),
        };
        let fields = ["calendar_date", "is_trading_day"];
        let days = [["2024-03-07", "1"], ["2024-03-08", "0"], ["2024-03-09", "0"]];
        let found = published(&table(&fields, &days)).unwrap();
        assert_eq!(
            (iso(found.from), iso(found.until)),
            ("2024-03-07".into(), "2024-03-09".into())
        );
        assert_eq!(found.days, [day("2024-03-07")]);
        for bad in [
            table(&["calendar_date", "open"], &days),
            table(&fields, &[]),
            table(&fields, &days[1..]),
            table(&fields, &[["2024-03-07", "1"], ["2024-03-07", "1"]]),
            table(&fields, &[["2024-03-07", "1"], ["2024-3-8", "0"]]),
        ] {
            assert_eq!(published(&bad), None, "{bad:?}");
        }
    }
}
