//! The user's own data from the check of the files to the days BaoStock adds, as the App does it. What each rule and
//! each place of the data comes to is tested in wq-data, tests/own.rs.

mod common;

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use common::market::{STOCKS, Setup, waited};
use common::{call, detail, folder};
use serde_json::{Value, json};
use wq_source::Query;

const HEADER: &str = "code,date,open,high,low,close,volume,amount,factor";

/// The made-up market's bars of 2025 as a user has them; 600002.SH has no factor.
fn bars() -> String {
    let answers = wq_data::fake::made_up(STOCKS);
    let mut text = format!("{HEADER}\n");
    for (theirs, ours, factor) in [
        ("sh.600000", "600000.SH", "3.5"),
        ("sh.600001", "600001.SH", "1"),
        ("sh.600002", "600002.SH", ""),
    ] {
        let fields = "date,open,high,low,close,volume,amount";
        let found = answers(&Query::daily_bars(theirs, fields, "2025-01-01", "2025-12-31"));
        assert_eq!(found.fields.join(","), fields);
        for row in found.rows {
            text += &format!("{ours},{},{factor}\n", row.join(","));
        }
    }
    text
}

/// A folder with these files.
fn files(test: &str, files: &[(&str, &[u8])]) -> PathBuf {
    let dir = folder(&format!("own-files-{test}"));
    fs::create_dir_all(&dir).unwrap();
    for (name, bytes) in files {
        fs::write(dir.join(name), bytes).unwrap();
    }
    dir
}

fn caveats(answer: &Value) -> Vec<&str> {
    let caveats = answer["caveats"].as_array().unwrap();
    caveats.iter().map(|caveat| caveat["what"].as_str().unwrap()).collect()
}

/// The days a stock has a bar of from a day on, each with its adjusted close.
fn closes(setup: &Setup, code: &str, start: &str) -> Vec<(String, f64)> {
    let request = json!({"codes": [code], "start": start, "fields": ["adj_close"]});
    let bars = setup.ask("data_bars", request);
    let rows = bars["rows"].as_array().unwrap_or_else(|| panic!("{bars}"));
    let bar = |row: &Value| Some((row["date"].as_str()?.to_string(), row["values"]["adj_close"].as_f64()?));
    rows.iter().filter_map(bar).collect()
}

#[test]
fn own_files_are_checked_imported_used_and_brought_up_to_date() {
    let setup = Setup::new("own");
    let dir = files("whole", &[("bars.csv", bars().as_bytes()), ("notes.txt", b"")]);
    let request = json!({"paths": [dir]});

    let check = setup.ask("data_own_check", request.clone());
    let days = 261; // the weekdays of 2025
    assert_eq!(
        (&check["ok"], &check["reason"]),
        (&json!(true), &Value::Null),
        "{check}"
    );
    assert_eq!(
        (&check["codes"], &check["days"], &check["rows"]),
        (&json!(3), &json!(days), &json!(3 * days))
    );
    assert_eq!(
        (&check["first"], &check["last"]),
        (&json!("2025-01-01"), &json!("2025-12-31"))
    );
    assert_eq!(check["problems"], json!([]));
    assert!(!setup.home.exists(), "a check writes nothing");

    let id = setup.start_job("data_own_import", request.clone());
    waited(|| setup.ask("jobs_show", id.clone())["ended_at"].is_string());
    let made = setup.ask("jobs_result", id);
    assert_eq!(
        (&made["version"], &made["codes"], &made["days"]),
        (&json!(1), &json!(3), &json!(days)),
        "{made}"
    );
    assert_eq!((&made["issues"], &made["problems"]), (&json!(0), &json!([])));
    let told = [
        "factor",
        "st",
        "name",
        "list_date",
        "members",
        "index_bars",
        "new_stocks",
    ];
    assert_eq!((caveats(&made), caveats(&check)), (told.to_vec(), told.to_vec()));

    let strategy = json!({"factors": [{"name": "a", "expr": {"text": "C"}}], "top_n": 2});
    let mut run = json!({"strategy": strategy, "start": "2025-03-03", "end": "2025-11-28"});
    let compared = setup.ask("backtest", run.clone());
    assert_eq!(detail(&compared).1, &json!(["benchmark"]), "no index has a bar yet");
    run["benchmark"] = Value::Null;
    let alone = setup.ask("backtest", run.clone());
    assert!(alone["orders"]["filled"].as_i64() > Some(0), "{alone}");

    assert_eq!(detail(&setup.ask("data_own_import", request)).0, "store_exists");
    let index = json!({"scope": {"all": false, "indexes": ["000300.SH"], "stocks": []}});
    for (operation, request) in [
        ("data_backfill", json!({"oldest": 2020})),
        ("data_extend", index.clone()),
        ("data_extend_estimate", index),
    ] {
        assert_eq!(detail(&setup.ask(operation, request)).0, "own_data", "{operation}");
    }
    assert_eq!(setup.server.connections(), 0);

    let before = closes(&setup, "600000.SH", "2025-12-01");
    let updated = setup.ask("data_update", json!({}));
    assert_eq!(updated["status"], "updated", "{updated}");
    assert_eq!(updated["issues"]["own_not_joined"], 1, "{updated}");
    assert!(updated["text"].as_str().unwrap().contains("1 只没有接上"), "{updated}");
    let after = closes(&setup, "600000.SH", "2025-12-01");
    assert_eq!(after[..before.len()], before);
    assert_eq!(after.last().unwrap().0, "2026-01-09");
    assert_eq!(
        closes(&setup, "600002.SH", "2025-12-01").last().unwrap().0,
        "2025-12-31"
    );
    run["benchmark"] = "000300.SH".into();
    let compared = setup.ask("backtest", run);
    assert_eq!(
        compared["metrics"]["total_return"], alone["metrics"]["total_return"],
        "{compared}"
    );
}

#[test]
fn files_that_cannot_be_imported_say_why_and_where() {
    let setup = Setup::new("own-refused");
    let line = "600000.SH,2025-01-02,10,10,10,10,100,1000,1\n";
    let garbled = [format!("{HEADER}\n{line}").as_bytes(), b"\xff\xff\n"].concat();
    for (name, bytes, says) in [("bars.parquet", &b"PAR1"[..], "CSV"), ("bars.csv", &garbled, "第 3 行")] {
        let dir = files("refused", &[(name, bytes)]);
        for operation in ["data_own_check", "data_own_import"] {
            let refused = setup.ask(operation, json!({"paths": [dir]}));
            let (code, loc, hint) = detail(&refused);
            assert_eq!((code, loc), ("bad_file", &json!(["paths"])), "{refused}");
            assert!(hint.contains(name) && hint.contains(says), "{hint}");
        }
    }
    let lacking = files(
        "lacking",
        &[("bars.csv", b"code,date,close\n600000.SH,2025-01-02,10\n")],
    );
    let check = setup.ask("data_own_check", json!({"paths": [lacking]}));
    let reason = check["reason"].as_str().unwrap();
    assert!(
        check["ok"] == false && reason.contains("open、high、low、volume、amount"),
        "{check}"
    );
    assert_eq!(check["problems"][0]["rule"], "missing_columns");
    let refused = setup.ask("data_own_import", json!({"paths": [lacking]}));
    assert_eq!(detail(&refused).0, "bad_file");
    let gone = setup.ask("data_own_check", json!({"paths": [lacking.join("no.csv")]}));
    assert_eq!(detail(&gone).0, "no_file");
    assert!(!setup.home.exists());
}

#[test]
fn a_check_nobody_waits_for_ends() {
    let mut setup = Setup::new("own-unwanted");
    let dir = files("unwanted", &[("bars.csv", bars().as_bytes())]);
    setup.context.unwanted = Some(Arc::new(AtomicBool::new(true)));
    let answer = call(&setup.context, "data_own_check", &json!({"paths": [dir]}));
    assert_eq!(answer["name"], "INTERRUPTED", "{answer}");
}
