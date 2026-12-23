//! trading_days.json (docs/app-format.md, 交易日历): the trading days the exchange has published, beyond the data too.
//! One file beside the versions and no part of any: each version asks for the days after its own last one.

use std::io::ErrorKind;
use std::path::Path;
use std::time::Duration;

use serde::Deserialize;
use serde_json::json;

use crate::clean::in_place;
use crate::date;
use crate::error::{At, Result, format_error};
use crate::lock::WriteLock;
use crate::read::parse_format;
use crate::write::write_atomic;

pub const TRADING_DAYS: &str = "trading_days.json";
pub const TRADING_DAYS_FORMAT: u32 = 1;

/// Days as [`date`] counts them.
// TODO: data_relocate, once ported, moves the file with the data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TradingDays {
    /// The last day the calendar says anything of, a trading day or not.
    pub until: i32,
    days: Vec<i32>,
    /// In seconds since 1970; None where the file does not say.
    fetched_at: Option<i64>,
}

#[derive(Deserialize)]
struct Document {
    fetched_at: Option<String>,
    until: String,
    days: Vec<String>,
}

/// What the exchange has just published of the days from one to another: the trading days among them, rising.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Published {
    pub from: i32,
    pub until: i32,
    pub days: Vec<i32>,
}

impl TradingDays {
    /// Write root's calendar anew, fetched from source at a time: before the days published, those of the file there
    /// (if it reads) and known. One fetched later that reaches as far stays. Error::Locked while another writer is at
    /// work.
    pub fn publish(root: &Path, published: Published, known: &[i32], source: &str, at: &str) -> Result<TradingDays> {
        let _lock = WriteLock::acquire(root, Duration::ZERO)?;
        in_place(root)?;
        let (there, fetched_at) = (TradingDays::read(root).ok().flatten(), date::parse_timestamp(at));
        if let Some(found) = &there
            && found.fetched_at > fetched_at
            && found.until >= published.until
        {
            return Ok(found.clone());
        }
        let mut days: Vec<i32> = there
            .iter()
            .flat_map(|calendar| &calendar.days)
            .chain(known)
            .copied()
            .collect();
        days.retain(|&day| day < published.from);
        days.extend(published.days);
        days.sort_unstable();
        days.dedup();
        let doc = json!({
            "format": TRADING_DAYS_FORMAT,
            "source": source,
            "fetched_at": at,
            "until": date::iso(published.until),
            "days": days.iter().map(|&day| date::iso(day)).collect::<Vec<_>>(),
        });
        write_atomic(root, &root.join(TRADING_DAYS), format!("{doc}\n").as_bytes())?;
        Ok(TradingDays {
            until: published.until,
            days,
            fetched_at,
        })
    }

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
        Ok(Some(TradingDays {
            until,
            days,
            fetched_at: doc.fetched_at.as_deref().and_then(date::parse_timestamp),
        }))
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

    /// The days 100 to 107 as they were published, 103 and 104 no trading days.
    fn published() -> Published {
        Published {
            from: 100,
            until: 107,
            days: vec![100, 101, 102, 105, 106],
        }
    }

    #[test]
    fn a_calendar_published_anew_keeps_the_days_before_those_published() {
        let dir = TempDir::new("calendar-publish");
        let write = |published, known: &[i32]| {
            TradingDays::publish(dir.path(), published, known, "x", "2024-01-01T00:00:00+00:00").unwrap()
        };
        let first = write(published(), &[98, 99, 100, 103]); // 103 is no trading day any more
        assert_eq!(first.days, [98, 99, 100, 101, 102, 105, 106]);
        assert_eq!(TradingDays::read(dir.path()).unwrap(), Some(first));
        let next = Published {
            from: 102,
            until: 120,
            days: vec![102, 105, 110],
        };
        let then = write(next, &[97, 99]);
        assert_eq!(
            (then.until, &then.days[..]),
            (120, &[97, 98, 99, 100, 101, 102, 105, 110][..])
        );
        assert_eq!(TradingDays::read(dir.path()).unwrap(), Some(then));
    }

    #[test]
    fn a_calendar_fetched_later_stays_unless_it_ends_before() {
        let publish = |root: &Path, until, day| {
            let days = Published {
                from: 100,
                until,
                days: vec![100],
            };
            TradingDays::publish(root, days, &[], "x", &format!("2024-01-0{day}T00:00:00+00:00")).unwrap()
        };
        for (until, day, stays) in [
            (107, 1, true),
            (106, 1, true),
            (108, 1, false),
            (106, 2, false),
            (106, 3, false),
        ] {
            let dir = TempDir::new("calendar-later");
            let there = publish(dir.path(), 107, 2);
            let then = publish(dir.path(), until, day);
            assert_eq!(
                then.until,
                if stays { 107 } else { until },
                "{until}, fetched on day {day}"
            );
            assert_eq!(then == there, stays);
            assert_eq!(TradingDays::read(dir.path()).unwrap(), Some(then));
        }
    }

    #[test]
    fn a_calendar_that_does_not_read_is_written_anew() {
        let dir = TempDir::new("calendar-damaged");
        std::fs::write(dir.path().join(TRADING_DAYS), "{").unwrap();
        let days = TradingDays::publish(dir.path(), published(), &[99], "x", "2024-01-01T00:00:00+00:00").unwrap();
        assert_eq!(days.days, [99, 100, 101, 102, 105, 106]);
        assert_eq!(TradingDays::read(dir.path()).unwrap(), Some(days));
    }

    #[test]
    fn no_calendar_is_written_while_another_writer_is_at_work() {
        let dir = TempDir::new("calendar-locked");
        let held = WriteLock::acquire(dir.path(), Duration::ZERO).unwrap();
        let write = || TradingDays::publish(dir.path(), published(), &[], "x", "2024-01-01T00:00:00+00:00");
        assert!(matches!(write(), Err(Error::Locked { .. })));
        assert!(!dir.path().join(TRADING_DAYS).exists());
        drop(held);
        assert!(write().is_ok());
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
