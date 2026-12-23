//! One stock's rows over a build's days (query_history_k_data_plus, wequant.data.merge.daily.read_history), checked by
//! the rules of a snapshot's rows. A row with a date that is no date (counted on the last day) or of another code is
//! dropped (row_malformed / row_dropped); rows of other days are not read.

use std::collections::{BTreeMap, HashSet};

use wq_source::Table;
use wq_store::roles::Issue;

use super::codes::to_baostock;
use super::error::Stop;
use super::factors::ex_date;
use super::flags::{self, Check};
use super::issues::quoted;
use super::snapshot::{Row, skipped, stock_row, text_of, unique};

/// The fields asked for (wequant.data.sources.baostock.HISTORY_FIELDS).
pub const FIELDS: [&str; 12] = [
    "date",
    "code",
    "open",
    "high",
    "low",
    "close",
    "preclose",
    "volume",
    "amount",
    "turn",
    "tradestatus",
    "isST",
];

/// A stock's rows on the days.
#[derive(Debug, Default)]
pub struct History {
    /// Each day BaoStock gave the stock a row for, by its place among the days; None where differing rows left none.
    pub days: Vec<(usize, Option<Row>)>,
    /// One per day and kind: the first a day's rows raised.
    pub issues: Vec<Issue>,
}

/// A Stop when the fields of code's history are not the query's. An answer without rows may come without fields.
pub fn check_history(code: &str, table: &Table) -> Result<(), Stop> {
    let fits = table.fields == FIELDS && table.rows.iter().all(|row| row.len() == FIELDS.len());
    if fits || table.is_empty() {
        return Ok(());
    }
    Err(Stop::Fields {
        table: format!("{code} 的历史日线"),
        found: table.fields.clone(),
    })
}

/// The history of code read; a Stop when its fields are not the query's.
pub fn read(code: &str, days: &[i32], table: &Table, source: &str) -> Result<History, Stop> {
    check_history(code, table)?;
    let (wanted, last) = (to_baostock(code), *days.last().expect("days to build"));
    let mut out = History::default();
    let mut dropped = |check: &Check, day: i32, text: &str| {
        let detail = quoted(check, &[text]);
        out.issues
            .push(skipped(check, code, day, "row_dropped", detail, source));
    };
    let mut by_day: BTreeMap<usize, Vec<&Vec<String>>> = BTreeMap::new();
    for row in &table.rows {
        let Some(day) = ex_date(&row[0]) else {
            dropped(&flags::ROW_DATE, last, &row[0]);
            continue;
        };
        match days.binary_search(&day) {
            Ok(_) if row[1] != wanted => dropped(&flags::ROW_CODE, day, &row[1]),
            Ok(at) => by_day.entry(at).or_default().push(row),
            Err(_) => {}
        }
    }
    for (at, rows) in by_day {
        let row = unique(code, &rows, days[at], source, &mut out.issues);
        let row = row.map(|row| {
            let text = |field: &str| text_of(&FIELDS, row, field);
            stock_row(code.to_string(), text, days[at], source, &mut out.issues)
        });
        out.days.push((at, row));
    }
    let mut seen = HashSet::new();
    out.issues.retain(|i| seen.insert((i.date.clone(), i.kind.clone())));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use wq_store::date::parse_iso;

    use super::*;

    const DAYS: [&str; 3] = ["2026-11-05", "2026-11-06", "2026-11-09"];

    fn row(date: &str, code: &str, close: &str) -> Vec<String> {
        let texts = [
            date,
            code,
            "10.0000",
            "11.0000",
            "9.0000",
            close,
            "10.0000",
            "1000",
            "10000.0000",
            "0.5",
            "1",
            "0",
        ];
        texts.map(str::to_string).to_vec()
    }

    fn read_rows(rows: Vec<Vec<String>>) -> History {
        let days = DAYS.map(|d| parse_iso(d).unwrap());
        let fields = FIELDS.map(str::to_string).to_vec();
        read("600000.SH", &days, &Table { fields, rows }, "baostock@0.9.4").unwrap()
    }

    /// (date, kind, detail) of each issue.
    fn issues(history: &History) -> Vec<(&str, &str, &str)> {
        let issues = history.issues.iter();
        issues
            .map(|i| (i.date.as_str(), i.kind.as_str(), i.detail.as_deref().unwrap()))
            .collect()
    }

    /// The place among the days of each day given, and the close left of it.
    fn closes(history: &History) -> Vec<(usize, Option<i32>)> {
        let close = |row: &Option<Row>| row.as_ref().and_then(|r| r.bar).map(|bar| bar.close);
        history.days.iter().map(|(at, row)| (*at, close(row))).collect()
    }

    #[test]
    fn a_row_of_another_code_is_dropped_on_its_day() {
        let found = read_rows(vec![
            row(DAYS[0], "sh.600000", "10.1000"),
            row(DAYS[1], "sz.000001", "10.2000"),
        ]);
        assert_eq!(closes(&found), [(0, Some(10_100))]);
        let detail = r#"{"check": "code", "code": "sz.000001"}"#;
        assert_eq!(issues(&found), [(DAYS[1], "row_malformed", detail)]);
    }

    #[test]
    fn a_row_with_a_date_that_is_no_date_is_dropped_on_the_last_day() {
        let found = read_rows(vec![row("2026/11/05", "sh.600000", "10.1000")]);
        assert_eq!(closes(&found), []);
        let detail = r#"{"check": "date", "date": "2026/11/05"}"#;
        assert_eq!(issues(&found), [(DAYS[2], "row_malformed", detail)]);
    }

    #[test]
    fn a_day_and_kind_is_recorded_once_with_the_first_row_that_raised_it() {
        let rows = [
            row(DAYS[0], "sz.000001", "10.1000"),
            row(DAYS[0], "sz.000002", "10.1000"),
            row(DAYS[0], "sh.600000", "x"),
        ];
        let detail = r#"{"check": "code", "code": "sz.000001"}"#;
        assert_eq!(issues(&read_rows(rows.to_vec())), [(DAYS[0], "row_malformed", detail)]);
    }

    #[test]
    fn a_day_keeps_an_issue_of_each_kind() {
        let rows = [
            row(DAYS[0], "sz.000001", "10.1000"),
            row(DAYS[0], "sh.600000", "10.1000"),
            row(DAYS[0], "sh.600000", "10.2000"),
        ];
        let found = read_rows(rows.to_vec());
        let kinds: Vec<&str> = found.issues.iter().map(|i| i.kind.as_str()).collect();
        assert_eq!(kinds, ["row_malformed", "duplicate_row"]);
    }

    #[test]
    fn a_row_shorter_than_the_fields_stops() {
        let fields = FIELDS.map(str::to_string).to_vec();
        let rows = vec![vec![DAYS[0].to_string()]];
        let stop = read("600000.SH", &[parse_iso(DAYS[0]).unwrap()], &Table { fields, rows }, "").unwrap_err();
        assert!(matches!(stop, Stop::Fields { .. }), "{stop:?}");
    }

    #[test]
    fn rows_of_other_days_are_not_read() {
        let found = read_rows(vec![
            row("2026-11-07", "sh.600000", "x"),
            row("2026-11-04", "sz.000001", "10.1000"),
        ]);
        assert_eq!((closes(&found), issues(&found)), (vec![], vec![]));
    }

    #[test]
    fn rows_come_out_by_day_whatever_their_order() {
        let rows = [DAYS[2], DAYS[0]].map(|day| row(day, "sh.600000", "10.1000"));
        assert_eq!(
            closes(&read_rows(rows.to_vec())),
            [(0, Some(10_100)), (2, Some(10_100))]
        );
    }

    #[test]
    fn a_day_whose_rows_differ_was_given_and_has_none_left() {
        let rows = ["10.1000", "10.2000"].map(|close| row(DAYS[0], "sh.600000", close));
        let found = read_rows(rows.to_vec());
        assert_eq!(closes(&found), [(0, None)]);
        assert_eq!(
            issues(&found),
            [(DAYS[0], "duplicate_row", r#"{"check": "unique", "rows": 2}"#)]
        );
    }

    #[test]
    fn other_fields_stop_unless_the_answer_has_no_row() {
        let days = [parse_iso(DAYS[0]).unwrap()];
        let table = |rows| Table {
            fields: vec!["date".into()],
            rows,
        };
        let stop = read("600000.SH", &days, &table(vec![vec![DAYS[0].into()]]), "").unwrap_err();
        assert!(
            matches!(&stop, Stop::Fields { table, .. } if table == "600000.SH 的历史日线"),
            "{stop:?}"
        );
        assert!(read("600000.SH", &days, &table(vec![]), "").unwrap().days.is_empty());
    }
}
