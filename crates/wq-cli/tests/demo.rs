//! `wq demo` makes a data directory that passes the validator and has what trying WeQuant on it needs.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::{Value, json};
use wq_service::{Context, call_in};

fn wq(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_wq")).args(args).output().unwrap()
}

#[test]
fn a_demo_directory_holds_a_market_with_something_of_everything() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("wq-cli-demo");
    let _ = fs::remove_dir_all(&dir);
    let at = dir.to_str().unwrap();
    let made = wq(&["demo", at]);
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    let expected = json!({"version": 1, "first": "2023-01-02", "last": "2025-12-31", "days": 783, "stocks": 60});
    assert_eq!(serde_json::from_slice::<Value>(&made.stdout).unwrap(), expected);
    let checked = wq(&["validate", at]);
    let report = String::from_utf8_lossy(&checked.stdout).into_owned();
    assert!(
        checked.status.success() && report.contains("0 errors, 0 warnings"),
        "{report}"
    );
    assert!(!wq(&["demo", at]).status.success(), "it is there already");

    let context = Context {
        home: Some(dir.clone()),
        ..Context::default()
    };
    let ask = |operation: &str, request: Value| call_in(&context, operation, request).unwrap();
    let saved = ask("strategy_list", json!({}));
    let ids: Vec<&str> = saved["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["demo-csi300", "demo-momentum"], "{saved}");
    let version = fs::read_to_string(dir.join("versions/1.json")).unwrap();
    assert!(
        version.contains("2026-01-01T01:0"),
        "made the morning after its last day"
    );
    let issues = fs::read_dir(dir.join("issues"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let issues = fs::read_to_string(issues).unwrap();
    for kind in ["price_missing", "average_price", "turn_malformed", "event_added"] {
        assert!(issues.contains(kind), "no {kind}: {issues}");
    }

    let store = wq_store::Store::open(&dir).unwrap();
    let column = |code: &str| {
        let codes = store.securities().unwrap();
        codes
            .iter()
            .position(|security| security.as_ref().is_some_and(|s| s.code == code))
            .unwrap()
    };
    let (close, up) = (
        store.field::<i32>("close").unwrap(),
        store.field::<i32>("limit_up").unwrap(),
    );
    let at_the_limit = |code: &str| {
        let column = column(code);
        (120..127).all(|row| close.get(row, column) == up.get(row, column))
    };
    assert!(at_the_limit("600030.SH") && !at_the_limit("600010.SH"));
    let bars = |code: &str| {
        let column = column(code);
        (0..783)
            .filter(|&row| close.get(row, column) != wq_store::fields::NA_I32)
            .count()
    };
    let expected = [
        ("600010.SH", 783),
        ("000061.SZ", 771),
        ("600070.SH", 521),
        ("300042.SZ", 453),
        ("000081.SZ", 782),
    ];
    assert_eq!(expected.map(|(code, _)| (code, bars(code))), expected);
}
