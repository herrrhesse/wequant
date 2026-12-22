//! A version's display name, YYYYMMDD.N: its last trading day, then which version of that day. Written when the version
//! is made and never changed; the rules are the Python store's (wequant.data.store: _name_day, _next_name).

use crate::date;

/// The day a version is named by: its last trading day, or the day it was made when it has none.
pub(crate) fn day(last: Option<&str>, created_at: &str) -> String {
    last.unwrap_or(created_at)
        .chars()
        .take(10)
        .filter(|&c| c != '-')
        .collect()
}

/// day.N, N one past the highest number taken gives that day, so the name is new among them.
pub(crate) fn next(day: &str, taken: &[String]) -> String {
    let numbers = taken.iter().filter_map(|name| parts(name)).filter(|(d, _)| *d == day);
    let highest = numbers.map(|(_, n)| u64::from(n)).max().unwrap_or(0);
    format!("{day}.{}", highest + 1)
}

/// A name's day and number; None when it is not YYYYMMDD.N: a date, then a number from 1 without leading zeros.
pub fn parts(name: &str) -> Option<(&str, u32)> {
    let digits = |text: &str| text.bytes().all(|b| b.is_ascii_digit());
    let (day, number) = name.split_once('.')?;
    if day.len() != 8 || !digits(day) || !digits(number) || number.starts_with('0') {
        return None;
    }
    date::parse_iso(&format!("{}-{}-{}", &day[..4], &day[4..6], &day[6..]))?;
    Some((day, number.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_a_date_then_a_number_from_1() {
        assert_eq!(parts("20261106.2"), Some(("20261106", 2)));
        assert_eq!(parts("20261106.10"), Some(("20261106", 10)));
        for wrong in [
            "",
            "20261106",
            "20261106.",
            "20261106.0",
            "20261106.02",
            "20261106.-1",
            "20261106.+1",
            "20261106.1.1",
            "2026-11-06.1",
            "20261131.1",
            "2026116.1",
            "２０２６1106.1",
            "20261106.99999999999",
        ] {
            assert_eq!(parts(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn the_next_name_is_one_past_the_highest_number_of_its_day() {
        let taken = ["20261106.2", "20261106.10", "20261107.30", "not a name"].map(String::from);
        assert_eq!(next("20261106", &taken), "20261106.11");
        assert_eq!(next("20261109", &taken), "20261109.1");
    }

    #[test]
    fn a_version_is_named_by_its_last_trading_day_else_by_the_day_it_was_made() {
        let made = "2026-12-12T20:00:00+00:00";
        assert_eq!(day(Some("2026-11-06"), made), "20261106");
        assert_eq!(day(None, made), "20261212");
    }
}
