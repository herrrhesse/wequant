//! data_rebuild_manifest: from the loss of manifest.json to the next update, what it says of a damaged newer version,
//! and what it refuses. Which roles the versions get is tested in wq-store, tests/rebuild.rs.

mod common;

use std::collections::BTreeSet;
use std::fs;

use common::market::{STOCKS, Setup, waited};
use common::{call, detail, files};
use serde_json::{Value, json};
use wq_source::fake::{Action, Fault};

/// A year of 600000.SH up to Friday 2026-01-09: version 1.
fn built(test: &str) -> Setup {
    let setup = Setup::new(test);
    let request = json!({"years": 1, "scope": {"stocks": ["600000.SH"]}});
    assert_eq!(setup.ask("data_build", request)["status"], "built");
    setup
}

/// It is the morning of a day, and the data are updated.
fn updated(setup: &mut Setup, now: fn() -> String) {
    setup.context.fresh.now = now;
    assert_eq!(setup.ask("data_update", json!({}))["status"], "updated");
}

fn tuesday() -> String {
    "2026-01-13T01:00:00+00:00".into()
}

fn wednesday() -> String {
    "2026-01-14T01:00:00+00:00".into()
}

fn lose_manifest(setup: &Setup) {
    fs::remove_file(setup.home.join("manifest.json")).unwrap();
}

/// Delete a data file of one of the versions 1 and 2 that the other has not, and say which.
fn lose_file(setup: &Setup, id: i64) -> String {
    let paths = |id: i64| -> BTreeSet<String> {
        let record = fs::read(setup.home.join(format!("versions/{id}.json"))).unwrap();
        let record: Value = serde_json::from_slice(&record).unwrap();
        let listed = record["files"].as_object().unwrap().values();
        listed.map(|file| file["path"].as_str().unwrap().to_string()).collect()
    };
    let path = paths(id).difference(&paths(3 - id)).next().unwrap().clone();
    fs::remove_file(setup.home.join(&path)).unwrap();
    path
}

fn look(setup: &Setup) -> Value {
    call(&setup.context, "data_rebuild_manifest", &json!({}))
}

fn agree(setup: &Setup, version: i64) -> Value {
    call(&setup.context, "data_rebuild_manifest", &json!({"version": version}))
}

#[test]
fn data_without_manifest_json_come_back_and_go_on() {
    let mut setup = built("rebuild-whole");
    updated(&mut setup, tuesday);
    let strategy = json!({"filters": [{"name": "有价", "expr": {"text": "C > 0"}}]});
    let screen = |setup: &Setup| setup.ask("screen", json!({"strategy": strategy}))["rows"].take();
    let (picks, status) = (screen(&setup), setup.ask("data_status", json!({})));
    assert_eq!(picks.as_array().unwrap().len(), 1);
    lose_manifest(&setup);
    let refused = call(&setup.context, "screen", &json!({"strategy": strategy}));
    assert!(detail(&refused).2.contains("可以在「数据」页根据留着的数据版本重建它"));
    let path = json!({"path": setup.home});
    assert_eq!(setup.ask("folder_check", path.clone())["rebuildable"], true);

    let before = files(&setup.home);
    let seen = look(&setup);
    assert_eq!(files(&setup.home), before);
    assert_eq!(
        (&seen["done"], &seen["version"], &seen["passed_over"], &seen["copy"]),
        (&json!(false), &json!(2), &Value::Null, &Value::Null)
    );
    let mut done = agree(&setup, 2);
    assert_eq!(done["done"].take(), true);
    assert_eq!(done["versions"], seen["versions"]);
    assert!(setup.ask("folder_check", path)["rebuildable"].is_null());
    assert_eq!(screen(&setup), picks);
    assert_eq!(setup.ask("data_status", json!({})), status);
    updated(&mut setup, wednesday);
    assert_eq!(setup.ask("data_status", json!({}))["current_version"], 3);
}

/// The version of 2022 to 2026, or of every stock, is damaged; the first build's year of one stock is whole.
#[test]
fn history_and_stocks_only_the_damaged_version_has_are_told_with_the_file_to_look_for() {
    let backfilled = built("rebuild-history");
    backfilled.ask("data_backfill", json!({"oldest": 2022}));
    let extended = built("rebuild-stocks");
    extended.ask("data_extend", json!({"scope": {"all": true}}));
    for (setup, days, stocks) in [(backfilled, true, 0), (extended, false, STOCKS - 1)] {
        let file = lose_file(&setup, 2);
        lose_manifest(&setup);
        let seen = look(&setup);
        let lost = &seen["passed_over"];
        assert_eq!((&seen["version"], &lost["id"]), (&json!(1), &json!(2)), "{seen}");
        assert_eq!(seen["versions"][0]["file"], json!(file));
        assert_eq!(lost["lost_stocks"], json!(stocks));
        assert_eq!(lost["update_restores"], false);
        assert!(lost["seconds"].as_i64() > Some(0), "{lost}");
        let hint = lost["hint"].as_str().unwrap();
        assert!(hint.contains(&file) && !hint.contains("更新一次就能补上"), "{hint}");
        if days {
            assert_eq!(seen["versions"][1]["first_date"], "2025-01-13");
            assert_eq!(
                (&lost["lost_from"], &lost["lost_to"]),
                (&json!("2022-01-03"), &json!("2025-01-12"))
            );
            assert!(hint.contains("2022-01-03 到 2025-01-12 的历史"), "{hint}");
        } else {
            assert_eq!((&lost["lost_from"], &lost["lost_to"]), (&Value::Null, &Value::Null));
            assert!(hint.contains(&format!("{stocks} 只股票")), "{hint}");
        }
    }
}

#[test]
fn days_only_the_damaged_version_has_come_back_with_an_update() {
    let mut setup = built("rebuild-days");
    updated(&mut setup, tuesday);
    let last = setup.ask("data_status", json!({}))["last_trade_date"].take();
    lose_file(&setup, 2);
    lose_manifest(&setup);
    let seen = look(&setup);
    let passed = &seen["passed_over"];
    assert_eq!((&passed["id"], &passed["update_restores"]), (&json!(2), &json!(true)));
    assert!(
        passed["hint"].as_str().unwrap().contains("更新一次就能补上"),
        "{passed}"
    );
    assert_eq!(agree(&setup, 1)["done"], true);
    updated(&mut setup, tuesday);
    let status = setup.ask("data_status", json!({}));
    assert_eq!(status["last_trade_date"], last);
    assert_eq!(status["current_version"], 3, "a number is not used twice");
}

#[test]
fn where_it_cannot_be_done_nothing_changes_and_the_answer_says_why() {
    let mut setup = built("rebuild-refused");
    let refuses = |setup: &Setup, version: i64, code: &str, says: &str| {
        let before = files(&setup.home);
        let refused = agree(setup, version);
        let (found, _, hint) = detail(&refused);
        assert_eq!(found, code, "{refused}");
        assert!(hint.contains(says), "{says}: {hint}");
        assert_eq!(files(&setup.home), before, "{says}");
    };
    refuses(&setup, 1, "change_not_possible", "manifest.json 没有坏");
    updated(&mut setup, tuesday);
    let manifest = setup.home.join("manifest.json");
    fs::write(&manifest, r#"{"format": 99}"#).unwrap();
    refuses(&setup, 2, "data_root_incomplete", "请先更新桌面版");
    fs::write(&manifest, "{").unwrap();
    let newest = lose_file(&setup, 2);
    refuses(&setup, 2, "versions_changed", "请重新看一遍");
    let other = lose_file(&setup, 1);
    refuses(&setup, 1, "data_root_incomplete", &newest);
    refuses(&setup, 1, "data_root_incomplete", &other);
}

#[test]
fn nothing_is_rebuilt_while_a_job_of_the_data_is_not_finished() {
    let mut setup = built("rebuild-busy");
    setup.context.fresh.now = tuesday;
    setup.server.fault(Fault::new("query_trade_dates", Action::Stall));
    let update = setup.start_job("data_update", json!({}));
    waited(|| setup.ask("jobs_show", update.clone())["state"] == "running");
    let refused = look(&setup);
    assert_eq!(detail(&refused).0, "store_busy");
    setup.ask("jobs_cancel", update.clone());
    waited(|| !setup.ask("jobs_show", update.clone())["ended_at"].is_null());
}
