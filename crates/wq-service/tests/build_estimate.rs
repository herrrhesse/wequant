//! data_build_estimate where the App's answer is its own: downloads it cannot use, and what a build takes on the disk.
//! Its other values are Python's (tests/validation.rs).

mod common;

use std::path::Path;

use serde_json::{Value, json};
use wq_service::{Context, Fresh};

const YEAR: i64 = 243;

/// The estimate of a request, on 2026-12-23, in a home.
fn estimate(home: &Path, body: Value) -> Value {
    estimate_at(|| "2026-12-23T04:00:00+00:00".into(), home, body)
}

fn estimate_at(now: fn() -> String, home: &Path, body: Value) -> Value {
    let context = Context {
        home: Some(home.to_path_buf()),
        fresh: Fresh {
            now,
            ..Fresh::default()
        },
        ..Context::default()
    };
    common::call(&context, "data_build_estimate", &body)
}

fn size(body: Value, field: &str) -> i64 {
    estimate(&common::folder("estimate-size"), body)[field]
        .as_i64()
        .unwrap()
}

fn listed(count: usize) -> Value {
    let codes: Vec<String> = (0..count).map(|n| format!("{:06}.SZ", n + 1)).collect();
    json!({"stocks": codes})
}

#[test]
fn downloads_the_app_would_not_use_shorten_nothing() {
    let home = common::folder("estimate-already");
    let empty = estimate(&home, json!({}));
    for code in ["600000.SH", "600519.SH"] {
        let file = home.join(format!("raw/baostock/history/{code}/2023-12-14_2026-12-11.parquet"));
        common::write(&file, b"Python's");
    }
    let found = estimate(&home, json!({}));
    assert_eq!(found["already"], 0);
    assert_eq!(found, empty);
}

/// The version: 17 grids of 61 bytes a stock and day together (docs/app-format.md). The downloads: 36 bytes a stock and
/// day and 1.8 KB a stock's factors, as measured. Neither is estimated short, nor the sum at more than half above both.
#[test]
fn a_build_s_disk_space_is_what_it_keeps_and_not_much_more() {
    for (years, stocks) in [(1, 5_250), (3, 5_330), (5, 5_418)] {
        let kept = stocks * (years * YEAR * (61 + 36) + 1_836);
        let found = size(json!({"years": years, "scope": {"all": true}}), "bytes");
        assert!(
            (kept..kept * 3 / 2).contains(&found),
            "{years} years: {found}, kept {kept}"
        );
    }
    let more = |count: usize| size(json!({"years": 1, "scope": listed(count)}), "bytes");
    assert!(more(2_000) - more(1_000) >= 1_000 * (YEAR * (61 + 36) + 1_836));
    let one = more(1);
    assert!(
        (1_000_000..50_000_000).contains(&one),
        "the lists and tables of one stock's data: {one}"
    );
}

/// A list's stocks go back to 2000, an index's members to its first list (2006-01-04, 2007-01-15), where the later of
/// two stops both: per stock and day the same bytes as the build's.
#[test]
fn the_history_s_disk_space_is_of_the_years_a_backfill_adds() {
    let history = |scope: Value| size(json!({"years": 5, "scope": scope}), "history_bytes");
    let per_day = |stocks: i64, from_year: f64| (stocks as f64 * (2021.98 - from_year) * YEAR as f64 * 97.0) as i64;
    let near = |found: i64, kept: i64| (kept..kept * 3 / 2).contains(&found);
    let list = history(listed(1_000));
    assert!(near(list, per_day(1_000, 2000.0)), "{list}");
    // 931 stocks were ever members, 440 of them in the build's 5 years: the others get those as well
    let built = |stocks: i64| stocks * 5 * YEAR * 97;
    let csi300 = history(json!({"indexes": ["000300.SH"]}));
    let expected = per_day(931, 2006.01) + built(931 - 440);
    assert!(near(csi300, expected), "{csi300}");
    let both = history(json!({"indexes": ["000300.SH", "000905.SH"]}));
    let expected = per_day(2_018, 2007.04) + built(2_018 - 1_176);
    assert!(near(both, expected), "{both}");
    let mut with_list = listed(1_000);
    with_list["indexes"] = json!(["000300.SH"]);
    let more = history(with_list) - csi300;
    assert!(near(more, per_day(1_000, 2006.01)), "{more}");
}

/// Of every stock 5566 were ever listed, 5418 in the last 5 years: the other 148 take a column of the version over the
/// build's days as well, 61 bytes a day, and no download.
#[test]
fn the_history_of_every_stock_has_room_for_the_delisted_ones_in_the_build_s_days() {
    let history = |scope: Value| size(json!({"years": 5, "scope": scope}), "history_bytes");
    let every_listed = history(listed(5_566));
    assert_eq!(history(json!({"all": true})) - every_listed, 148 * 5 * YEAR * 61);
}

/// A computer whose clock is years behind.
#[test]
fn a_clock_before_the_history_s_first_day_leaves_no_years_to_it() {
    let home = common::folder("estimate-clock");
    let found = estimate_at(
        || "1999-01-01T00:00:00+00:00".into(),
        &home,
        json!({"scope": listed(1_000)}),
    );
    let history = found["history_bytes"].as_i64().unwrap();
    assert!((0..50_000_000).contains(&history), "{history}");
    assert_eq!(found["history_seconds"], Value::Null);
}

#[test]
fn fewer_years_built_leave_more_to_the_history() {
    let of = |years: i64, field: &str| size(json!({"years": years, "scope": listed(1_000)}), field);
    let year = 1_000 * YEAR * 101;
    for (fewer, more) in [(1, 3), (3, 5)] {
        assert_eq!(of(more, "bytes") - of(fewer, "bytes"), 2 * year);
        let less = of(fewer, "history_bytes") - of(more, "history_bytes");
        assert!((less - 2 * year).abs() <= year / YEAR, "{less}");
    }
}

/// The hours the downloads of each piece take by the real member lists and listing days of 2026-11, stock by stock, at
/// the measured speeds (1.05 s a history and 0.95 s a year of it, 0.51 s a factor table). The estimate is not below
/// them, nor more than a quarter above: the indexes and the merges come on top.
#[test]
fn the_history_s_time_is_that_of_the_real_market_s_stocks() {
    let both = json!({"indexes": ["000300.SH", "000905.SH"]});
    for (scope, hours) in [
        (json!({"indexes": ["000300.SH"]}), [4.8, 4.6, 4.3]),
        (json!({"indexes": ["000905.SH"]}), [9.1, 8.6, 7.7]),
        (both, [9.9, 9.3, 8.3]),
        (json!({"all": true}), [23.0, 19.5, 16.4]),
    ] {
        for (years, hours) in [1, 3, 5].into_iter().zip(hours) {
            let found = size(json!({"years": years, "scope": scope}), "history_seconds") as f64 / 3600.0;
            assert!(
                (hours..hours * 1.25).contains(&found),
                "{scope} {years}: {found}, not {hours}"
            );
        }
    }
}

/// Before the 5 years since 2021-12-24: 5 to the end of 2016, 3 times 5 more and 2. A stock's days of a piece are one
/// request.
#[test]
fn each_stock_of_a_list_is_asked_for_once_in_each_piece_of_five_years() {
    let of = |count: usize| size(json!({"years": 5, "scope": listed(count)}), "history_seconds");
    let more = (of(2_000) - of(1_000)) as f64;
    let downloads = 1_000.0 * (4.0 * 5.8 + 2.95);
    assert!((downloads..downloads * 1.03).contains(&more), "{more}, not {downloads}");
}
