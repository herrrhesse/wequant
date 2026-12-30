//! absent_rows.json (docs/app-format.md, 补齐缺的行情): the rows BaoStock was asked for by the user and has not. One
//! file beside the versions and no part of any: what it says is about BaoStock.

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

pub const ABSENT_ROWS: &str = "absent_rows.json";
pub const ABSENT_ROWS_FORMAT: u32 = 1;

/// A stock, and the first and the last day there is no row of; there may be rows in between.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AbsentRows {
    pub code: String,
    pub first: i32,
    pub last: i32,
}

#[derive(Deserialize)]
struct Document {
    stocks: Vec<Stock>,
}

#[derive(Deserialize)]
struct Stock {
    code: String,
    first: String,
    last: String,
}

impl AbsentRows {
    /// Whether a stock's row of a day is one of them, given that there is none.
    pub fn have(all: &[AbsentRows], code: &str, day: i32) -> bool {
        let mut of_it = all.iter().filter(|rows| rows.code == code);
        of_it.any(|rows| (rows.first..=rows.last).contains(&day))
    }

    /// Write root's file anew, asked of source at a time. Error::Locked while another writer is at work.
    pub fn publish(root: &Path, stocks: &[AbsentRows], source: &str, at: &str) -> Result<()> {
        let _lock = WriteLock::acquire(root, Duration::ZERO)?;
        in_place(root)?;
        let of = |s: &AbsentRows| json!({"code": s.code, "first": date::iso(s.first), "last": date::iso(s.last)});
        let doc = json!({
            "format": ABSENT_ROWS_FORMAT,
            "source": source,
            "asked_at": at,
            "stocks": stocks.iter().map(of).collect::<Vec<_>>(),
        });
        write_atomic(root, &root.join(ABSENT_ROWS), format!("{doc}\n").as_bytes())
    }

    /// root's; none without the file.
    pub fn read(root: &Path) -> Result<Vec<AbsentRows>> {
        let path = root.join(ABSENT_ROWS);
        let text = match std::fs::read(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e).at(&path),
        };
        let doc: Document = parse_format(&path, &text, "list of absent rows", ABSENT_ROWS_FORMAT)?;
        let day =
            |text: &String| date::parse_iso(text).ok_or_else(|| format_error(&path, format!("{text:?} is not a date")));
        let read = |stock: Stock| {
            let (first, last) = (day(&stock.first)?, day(&stock.last)?);
            let code = stock.code;
            Ok(AbsentRows { code, first, last })
        };
        doc.stocks.into_iter().map(read).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::TempDir;

    #[test]
    fn the_rows_written_are_read_and_one_that_is_not_as_written_is_an_error() {
        let dir = TempDir::new("absent-rows");
        assert_eq!(AbsentRows::read(dir.path()).unwrap(), []);
        let stocks = [("600000.SH", 100, 120), ("000001.SZ", 90, 90)].map(|(code, first, last)| AbsentRows {
            code: code.into(),
            first,
            last,
        });
        AbsentRows::publish(dir.path(), &stocks, "x", "2024-01-01T00:00:00+00:00").unwrap();
        assert_eq!(AbsentRows::read(dir.path()).unwrap(), stocks);
        for text in [
            "{",
            r#"{"format": 2, "stocks": []}"#,
            r#"{"format": 1, "stocks": [{"code": "600000.SH"}]}"#,
        ] {
            std::fs::write(dir.path().join(ABSENT_ROWS), text).unwrap();
            assert!(AbsentRows::read(dir.path()).is_err(), "{text}");
        }
    }
}
