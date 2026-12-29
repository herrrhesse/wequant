//! Reading: it writes nothing into the user's data root, and a saved strategy the App cannot open keeps its name.
//! The answers themselves are in answers.rs.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use common::{call, homes};
use serde_json::{Value, json};
use wq_service::Context;

fn context(home: &Path) -> Context {
    Context {
        home: Some(home.to_path_buf()),
        ..Context::default()
    }
}

/// Every file of a data root but the locks a read of the data takes while it reads.
fn files(home: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = common::files(home);
    files.retain(|name, _| !name.starts_with("readers/"));
    files
}

#[test]
fn reading_changes_no_file() {
    let home = homes::demo("reading");
    let (context, before) = (context(&home), files(&home));
    let codes = json!({"codes": ["600010.SH"], "start": "2025-12-01"});
    let strategy = json!({"strategy": {"filters": [{"name": "收阳", "expr": {"text": "C > O"}}]}});
    let run = call(&context, "runs_list", &json!({}))["rows"][0]["id"].take();
    for (operation, request) in [
        ("data_status", json!({})),
        ("data_versions", json!({})),
        ("data_bars", codes),
        ("data_delistings", json!({})),
        ("strategy_list", json!({"archived": true})),
        ("strategy_show", json!({"id": "momentum"})),
        ("strategy_versions", json!({"id": "momentum"})),
        ("strategy_schedule", strategy.clone()),
        ("screen", strategy),
        ("pools_list", json!({})),
        ("runs_show", json!({"id": run})),
        ("runs_report", json!({"id": run})),
        ("settings_show", json!({})),
        ("storage_usage", json!({})),
        ("storage_cleanup", json!({"dry_run": true})),
    ] {
        let answer = call(&context, operation, &request);
        assert!(answer["exit"].is_null(), "{operation}: {answer}");
        assert!(files(&home) == before, "{operation}");
    }
}

/// An imported strategy gets another name where a saved one has its own, one the App cannot open too: the save after it
/// would find the name taken.
#[test]
fn a_name_of_a_strategy_that_does_not_read_is_taken() {
    let home = common::folder("names-taken");
    fs::create_dir_all(&home).unwrap();
    let context = context(&home);
    call(
        &context,
        "strategy_save",
        &json!({"strategy": {}, "id": "s1", "name": "坏了一版"}),
    );
    fs::write(home.join("strategies/s1/1.json"), "{").unwrap();
    common::write(&home.join("strategies/all-lost/1.json"), b"{");
    let one = |name| json!({"name": name, "strategy": {"max_weight": 0.5}});
    let text = json!(["坏了一版", "all-lost", "没有人用"].map(one)).to_string();
    let preview = call(
        &context,
        "strategy_import_preview",
        &json!({"text": text, "file_name": "a.json"}),
    );
    let given: Vec<&Value> = preview["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| &item["name"])
        .collect();
    assert_eq!(given, ["坏了一版 (2)", "all-lost (2)", "没有人用"]);
}
