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
        "turn",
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
        ("data_fill", json!({})),
        ("data_extend", index.clone()),
        ("data_extend_estimate", index),
    ] {
        assert_eq!(detail(&setup.ask(operation, request)).0, "own_data", "{operation}");
    }
    let again = setup.ask("data_refetch", json!({"code": "600000.SH"}));
    assert_eq!(detail(&again).0, "own_stock");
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
    let missing = &compared["metrics"]["benchmark_missing_days"]["value"];
    assert_eq!(missing, 0, "the update fetched the index from the user's first day on");
}

/// 600000.SH turns over 5% a day, 600001.SH 1%, and the file does not say of 600002.SH. As 0 it would be quiet too.
#[test]
fn a_turnover_rate_is_used_where_the_files_have_one() {
    let picks = |setup: &Setup, text: &str| {
        let strategy = json!({"filters": [{"name": "a", "expr": {"text": text}}]});
        let screen = setup.ask("screen", json!({"strategy": strategy}));
        let codes: Vec<String> = screen["rows"]
            .as_array()
            .unwrap_or_else(|| panic!("{screen}"))
            .iter()
            .map(|row| row["code"].as_str().unwrap().to_string())
            .collect();
        let warnings = screen["warnings"].as_array().unwrap().iter();
        let unknown = warnings.filter(|warning| warning["code"] == "turnover_unknown");
        (
            codes,
            unknown
                .map(|warning| warning["params"]["known_share"].as_f64().unwrap())
                .collect::<Vec<_>>(),
        )
    };
    let offered = |setup: &Setup| {
        let listed = setup.ask("expr_indicators", json!({}));
        let rows = listed["rows"].as_array().unwrap().iter();
        let of: Vec<_> = rows
            .filter(|row| row["id"] == "turn" || row["id"] == "avg_turn_20")
            .map(|row| json!([row["available"], row["first"]]))
            .collect();
        json!(of)
    };

    let setup = Setup::new("own-turnover");
    let mut text = format!("{HEADER},turn\n");
    for line in bars().lines().skip(1) {
        let turn = match &line[..6] {
            "600000" => "5",
            "600001" => "1",
            _ => "",
        };
        text += &format!("{line},{turn}\n");
    }
    let dir = files("turnover", &[("bars.csv", text.as_bytes())]);
    let made = setup.ask("data_own_import", json!({"paths": [dir]}));
    let caveats = made["caveats"].as_array().unwrap().iter();
    let told: Vec<_> = caveats.filter(|caveat| caveat["what"] == "turn").collect();
    assert!(
        told.len() == 1 && told[0]["text"].as_str().unwrap().starts_with("1 只股票"),
        "{made}"
    );
    let share = vec![2.0 / 3.0];
    assert_eq!(picks(&setup, "HSL > 2"), (vec!["600000.SH".to_string()], share.clone()));
    assert_eq!(picks(&setup, "HSL < 2"), (vec!["600001.SH".to_string()], share));
    // the average has a value from the 20th day on
    assert_eq!(offered(&setup), json!([[true, "2025-01-01"], [true, "2025-01-28"]]));

    let setup = Setup::new("own-no-turnover");
    let dir = files("no-turnover", &[("bars.csv", bars().as_bytes())]);
    setup.ask("data_own_import", json!({"paths": [dir]}));
    assert_eq!(picks(&setup, "HSL < 2"), (vec![], vec![0.0]));
    assert_eq!(offered(&setup), json!([[false, null], [false, null]]));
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

/// Three stocks BaoStock does not have, without a listing date, at 100 yuan on every weekday of 2025 up to the first of
/// December: one of Beijing, and two of Shanghai that a strategy holds when their data end.
#[test]
fn a_stock_that_does_not_go_on_is_held_at_its_last_price_not_written_off() {
    let setup = Setup::new("own-held");
    let mut text = format!("{HEADER}\n");
    for line in bars().lines().skip(1).filter(|line| &line[10..20] <= "2025-12-01") {
        text += &format!("{line}\n");
        if let Some(rest) = line.strip_prefix("600000.SH,") {
            for (code, factor) in [("430047.BJ", "1"), ("600998.SH", "1"), ("600999.SH", "")] {
                text += &format!("{code},{},100,100,100,100,1000000,100000000,{factor}\n", &rest[..10]);
            }
        }
    }
    let dir = files("held", &[("bars.csv", text.as_bytes())]);
    let made = setup.ask("data_own_import", json!({"paths": [dir]}));
    assert_eq!(made["codes"], 6, "{made}");
    let updated = setup.ask("data_update", json!({}));
    assert_eq!(
        updated["issues"]["own_not_joined"], 4,
        "600002.SH has no factor: {updated}"
    );
    let left = setup.ask("data_delistings", json!({}));
    let left: Vec<_> = left["rows"].as_array().unwrap().iter().collect();
    assert_eq!(left.len(), 4);
    for row in left {
        assert_eq!(
            (&row["kind"], &row["treatment"]),
            (&json!("suspension"), &json!("hold"))
        );
        assert_eq!(
            (&row["day"], &row["approximate"]),
            (&Value::Null, &json!(false)),
            "{row}"
        );
    }

    let pool = json!({"stocks": {"codes": ["600998.SH", "600999.SH"]}});
    let strategy = json!({"pool": pool, "factors": [{"name": "a", "expr": {"text": "C"}}], "top_n": 2});
    let period = json!({"strategy": strategy, "start": "2025-11-03", "end": "2026-01-09", "benchmark": null});
    let run = setup.ask("backtest", period);
    assert_eq!((&run["delisted"], &run["orders"]["forced"]), (&json!([]), &json!({})));
    assert_eq!(run["warnings"][0]["code"], "stale_holdings", "{run}");
    assert_eq!(run["warnings"].as_array().unwrap().len(), 1, "{run}");
    let last = setup.ask("runs_day", json!({"id": run["run_id"], "date": "2026-01-09"}));
    let held: Vec<_> = last["positions"].as_array().unwrap().iter().collect();
    let held: Vec<_> = held
        .iter()
        .map(|p| (p["code"].as_str().unwrap(), p["value"].as_f64()))
        .collect();
    assert_eq!(held, [("600998.SH", Some(500_000.0)), ("600999.SH", Some(490_000.0))]);
    // a million less 0.1% slippage, 0.03% commission and 0.001% transfer fee on 990,000
    assert_eq!(last["equity"], 1_000_000.0 - 990.0 - 297.0 - 9.9);
}
