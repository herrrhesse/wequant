//! trading_days.json (docs/app-format.md, 交易日历): the trading days the exchange has published, beyond the data too.
//! One file beside the versions and no part of any: each version asks for the days after its own last one.

use std::io::ErrorKind;
use std::path::Path;

use serde::Deserialize;

use crate::date;
use crate::error::{At, Result, format_error};
use crate::read::parse_format;

pub const TRADING_DAYS: &str = "trading_days.json";
pub const TRADING_DAYS_FORMAT: u32 = 1;

/// Days as [`date`] counts them.
// TODO: data_relocate, once ported, moves the file with the data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TradingDays {
    /// The last day the calendar says anything of, a trading day or not.
    pub until: i32,
    days: Vec<i32>,
}

#[derive(Deserialize)]
struct Document {
    until: String,
    days: Vec<String>,
}

impl TradingDays {
    /// root's; None without the file.
    pub fn read(root: &Path) -> Result<Option<TradingDays>> {
        let path = root.join(TRADING_DAYS);
        let text = match std::fs::read(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).at(&path),
        };
        let doc: Document = parse_format(&path, &text, "trading calendar", TRADING_DAYS_FORMAT)?;
        let day =
            |text: &String| date::parse_iso(text).ok_or_else(|| format_error(&path, format!("{text:?} is not a date")));
        let (until, days) = (day(&doc.until)?, doc.days.iter().map(day).collect::<Result<Vec<_>>>()?);
        let rising = days.is_sorted_by(|a, b| a < b);
        if !rising || days.last().is_some_and(|&last| last > until) {
            return Err(format_error(&path, "its days do not rise to the last one it covers"));
        }
        Ok(Some(TradingDays { until, days }))
    }

    /// The published trading days after day.
    pub fn after(&self, day: i32) -> &[i32] {
        &self.days[self.days.partition_point(|&d| d <= day)..]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;
    use crate::tests::TempDir;

    fn read(name: &str, text: &str) -> Result<Option<TradingDays>> {
        let dir = TempDir::new(name);
        std::fs::write(dir.path().join(TRADING_DAYS), text).unwrap();
        TradingDays::read(dir.path())
    }

    #[test]
    fn the_days_after_a_day_are_those_published_past_it() {
        let text = r#"{"format": 1, "source": "x", "until": "2024-01-07", "days": ["2024-01-03", "2024-01-05"]}"#;
        let calendar = read("calendar-days", text).unwrap().unwrap();
        let day = |text| date::parse_iso(text).unwrap();
        assert_eq!(calendar.until, day("2024-01-07"));
        for (after, expected) in [
            ("2024-01-01", &["2024-01-03", "2024-01-05"][..]),
            ("2024-01-03", &["2024-01-05"]),
            ("2024-01-04", &["2024-01-05"]),
            ("2024-01-05", &[]),
            ("2030-01-01", &[]),
        ] {
            let expected: Vec<i32> = expected.iter().map(|text| day(text)).collect();
            assert_eq!(calendar.after(day(after)), expected, "{after}");
        }
        assert_eq!(TradingDays::read(TempDir::new("calendar-none").path()).unwrap(), None);
    }

    #[test]
    fn a_calendar_that_is_not_as_written_does_not_read() {
        let of = |until: &str, days: &str| format!(r#"{{"format": 1, "until": "{until}", "days": [{days}]}}"#);
        for text in [
            "",
            "{",
            "[]",
            r#"{"format": 1}"#,
            &of("2024-01-07", r#""2024-01-05", "2024-01-03""#),
            &of("2024-01-07", r#""2024-01-05", "2024-01-05""#),
            &of("2024-01-04", r#""2024-01-05""#),
            &of("2024-01-32", r#""2024-01-05""#),
            &of("2024-01-07", r#""20240105""#),
        ] {
            let found = read("calendar-bad", text);
            assert!(matches!(found, Err(Error::Format { .. })), "{text}: {found:?}");
        }
        let newer = read("calendar-newer", r#"{"format": 2, "until": "2024-01-07", "days": []}"#);
        assert!(matches!(newer, Err(Error::OtherFormat { .. })));
    }
}
