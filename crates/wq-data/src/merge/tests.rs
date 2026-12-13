//! One rule each, at the lowest layer of the merge; the fixtures (tests/merge.rs) hold it to Python as a whole.

use wq_source::Table;
use wq_store::date::parse_iso;

use super::detect::{self, Merged};
use super::error::Stop;
use super::snapshot::{self, Bar, FIELDS, Status};

const SOURCE: &str = "baostock@0.9.4";

fn day() -> i32 {
    parse_iso("2026-11-10").unwrap()
}

/// A snapshot row of a traded stock, with fields changed as given.
fn row(code: &str, changes: &[(&str, &str)]) -> Vec<String> {
    let mut values: Vec<(&str, &str)> = vec![
        ("date", "2026-11-10"),
        ("code", code),
        ("open", "10.0000"),
        ("high", "10.5000"),
        ("low", "9.8000"),
        ("close", "10.2000"),
        ("preclose", "10.0000"),
        ("volume", "1000"),
        ("amount", "10100.0000"),
        ("adjustflag", "3"),
        ("turn", "0.5000"),
        ("tradestatus", "1"),
        ("pctChg", "2.0"),
        ("peTTM", ""),
        ("pbMRQ", ""),
        ("psTTM", ""),
        ("pcfNcfTTM", ""),
        ("isST", "0"),
    ];
    for (field, text) in changes {
        values.iter_mut().find(|v| v.0 == *field).unwrap().1 = text;
    }
    values.into_iter().map(|(_, v)| v.to_string()).collect()
}

fn table(rows: Vec<Vec<String>>) -> Table {
    Table {
        fields: FIELDS.iter().map(|f| f.to_string()).collect(),
        rows,
    }
}

fn read(rows: Vec<Vec<String>>) -> snapshot::Day {
    snapshot::read(day(), Some(&table(rows)), SOURCE).unwrap()
}

fn kinds(day: &snapshot::Day) -> Vec<(&str, &str, &str)> {
    day.issues
        .iter()
        .map(|i| (i.code.as_str(), i.kind.as_str(), i.action.as_str()))
        .collect()
}

#[test]
fn a_traded_row_without_a_price_keeps_its_status_and_drops_its_bar_with_one_row() {
    let read = read(vec![row("sh.600000", &[("high", "")])]);
    assert_eq!(kinds(&read), [("600000.SH", "price_missing", "row_dropped")]);
    let only = &read.rows[0];
    assert_eq!((only.bar, only.dropped), (None, true));
    assert_eq!(
        only.status,
        Some(Status {
            tradestatus: 1,
            st: false
        })
    );
}

#[test]
fn a_zero_amount_is_left_to_the_flags() {
    let read = read(vec![row("sh.600000", &[("amount", "0.0000")])]);
    assert!(read.issues.is_empty());
    assert_eq!(read.rows[0].bar.map(|b| b.amount), Some(0.0));
}

#[test]
fn identical_rows_of_a_code_keep_one_and_differing_ones_keep_none() {
    let same = read(vec![row("sh.600000", &[]), row("sh.600000", &[])]);
    assert_eq!(kinds(&same), [("600000.SH", "duplicate_row", "duplicate_dropped")]);
    assert_eq!(same.rows.len(), 1);
    let differing = read(vec![row("sh.600000", &[]), row("sh.600000", &[("close", "10.3000")])]);
    assert_eq!(kinds(&differing), [("600000.SH", "duplicate_row", "row_dropped")]);
    assert!(differing.rows.is_empty());
}

#[test]
fn a_malformed_code_skips_its_rows_with_one_row_under_its_text() {
    let read = read(vec![row("sh.60000", &[]), row("sh.60000", &[]), row("sh.000300", &[])]);
    let issues: Vec<_> = read
        .issues
        .iter()
        .map(|i| (i.code.as_str(), i.detail.as_deref().unwrap()))
        .collect();
    assert_eq!(
        issues,
        [
            ("sh.000300", r#"{"check": "stock", "rows": 1}"#),
            ("sh.60000", r#"{"check": "code", "rows": 2}"#),
        ]
    );
    assert!(read.rows.is_empty());
}

#[test]
fn a_malformed_status_drops_the_status_row_and_keeps_the_bar() {
    let read = read(vec![row("sz.000001", &[("isST", "2")])]);
    assert_eq!(kinds(&read), [("000001.SZ", "status_malformed", "status_dropped")]);
    assert_eq!(read.issues[0].table, "daily_status");
    assert!(read.rows[0].bar.is_some() && read.rows[0].status.is_none());
}

#[test]
fn a_price_not_in_whole_fen_drops_the_bar() {
    let read = read(vec![row("sh.600000", &[("close", "10.205")])]);
    assert_eq!(kinds(&read), [("600000.SH", "row_malformed", "row_dropped")]);
    let detail = read.issues[0].detail.as_deref().unwrap();
    assert_eq!(
        detail,
        r#"{"check": "price", "close": "10.205", "high": "10.5000", "low": "9.8000", "open": "10.0000"}"#
    );
}

#[test]
fn a_suspended_row_reads_no_price() {
    let read = read(vec![row(
        "sh.600000",
        &[("volume", "0"), ("close", "x"), ("tradestatus", "0")],
    )]);
    assert!(read.issues.is_empty());
    assert_eq!(read.rows[0].bar, None);
}

#[test]
fn a_malformed_turn_keeps_the_bar_without_a_turn() {
    let read = read(vec![row("sh.600000", &[("turn", "1,2")])]);
    assert_eq!(kinds(&read), [("600000.SH", "turn_malformed", "value_dropped")]);
    assert!(read.rows[0].bar.unwrap().turn.is_nan());
}

#[test]
fn prices_out_of_order_keep_the_bar_flagged() {
    let read = read(vec![row("sh.600000", &[("low", "10.1000")])]);
    assert_eq!(kinds(&read), [("600000.SH", "price_order", "flagged")]);
    assert!(read.rows[0].bar.is_some());
}

#[test]
fn prices_read_in_li_and_a_preclose_may_be_whole_li() {
    let bar = read(vec![row("sh.600000", &[("preclose", "10.0130")])]).rows[0]
        .bar
        .unwrap();
    assert_eq!((bar.open, bar.high, bar.preclose), (10_000, 10_500, Some(10_013)));
    let malformed = read(vec![row("sh.600000", &[("preclose", "10.0125")])]);
    assert_eq!(kinds(&malformed), [("600000.SH", "row_malformed", "row_dropped")]);
}

#[test]
fn a_snapshot_unusable_as_a_whole_stops() {
    let at = |rows| snapshot::read(day(), Some(&table(rows)), SOURCE).unwrap_err();
    assert_eq!(
        snapshot::read(day(), None, SOURCE).unwrap_err(),
        Stop::SnapshotMissing { day: day() }
    );
    assert_eq!(at(vec![]), Stop::SnapshotMissing { day: day() });
    let wrong = at(vec![row("sh.600000", &[("date", "2026-11-09")])]);
    assert_eq!(wrong.kind(), "snapshot_date");
    let mut short = table(vec![row("sh.600000", &[])]);
    short.fields.pop();
    assert_eq!(
        snapshot::read(day(), Some(&short), SOURCE).unwrap_err().kind(),
        "fields"
    );
}

fn bar(volume: i64, amount: f64) -> Bar {
    Bar {
        open: 10_000,
        high: 10_500,
        low: 9_800,
        close: 10_200,
        preclose: Some(10_000),
        volume,
        amount,
        turn: f64::NAN,
    }
}

fn flags(bars: &[(Bar, Option<Status>)], previous: Option<(i64, f64)>) -> Vec<String> {
    let merged: Vec<Merged> = bars
        .iter()
        .enumerate()
        .map(|(i, (bar, status))| Merged {
            code: "600000.SH",
            day: day() + i as i32,
            bar,
            status: *status,
        })
        .collect();
    let previous = previous.map(|p| ("600000.SH", p)).into_iter().collect();
    detect::flags(&merged, &previous, SOURCE)
        .into_iter()
        .map(|i| i.kind)
        .collect()
}

const TRADED: Option<Status> = Some(Status {
    tradestatus: 1,
    st: false,
});
const SUSPENDED: Option<Status> = Some(Status {
    tradestatus: 0,
    st: false,
});

#[test]
fn a_suspended_bar_with_no_amount_is_a_stale_volume() {
    assert_eq!(flags(&[(bar(1000, 0.0), SUSPENDED)], None), ["stale_volume"]);
}

#[test]
fn an_amount_repeating_the_bar_before_at_another_volume_is_carried() {
    assert_eq!(
        flags(&[(bar(1000, 10_100.0), TRADED)], Some((900, 10_100.004))),
        ["amount_carried"]
    );
    assert!(flags(&[(bar(1000, 10_100.0), TRADED)], Some((1000, 10_100.0))).is_empty());
    let two = [(bar(1000, 10_100.0), TRADED), (bar(1001, 10_100.0), TRADED)];
    assert_eq!(flags(&two, None), ["amount_carried"]);
}

#[test]
fn an_average_outside_high_and_low_is_flagged() {
    assert_eq!(flags(&[(bar(1000, 12_000.0), TRADED)], None), ["average_price"]);
    assert!(flags(&[(bar(1000, 10_501.0), TRADED)], None).is_empty()); // within the yuan the amount may be cut by
}

#[test]
fn a_preclose_not_in_whole_fen_is_flagged_beside_the_amount_flags() {
    let odd = Bar {
        preclose: Some(10_005),
        ..bar(1000, 0.0)
    };
    assert_eq!(flags(&[(odd, SUSPENDED)], None), ["preclose_odd", "stale_volume"]);
}
