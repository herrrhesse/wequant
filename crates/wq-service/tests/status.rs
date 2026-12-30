//! data_status, and data of which something does not read, for the other operations that read a version too. A damaged
//! version that is not asked for never blocks the rest: the answer names it.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{broken_in_use, homes, manifest_lost};
use serde_json::{Value, json};
use wq_service::{Context, call_body};
use wq_store::{TableData, fields, sha256_hex};

fn ask(home: &Path, operation: &str, body: &Value) -> Value {
    let context = Context {
        home: Some(home.to_path_buf()),
        ..Context::default()
    };
    let (text, _) = call_body(&context, operation, body.to_string().as_bytes());
    serde_json::from_str(&text).unwrap()
}

fn status(home: &Path, body: Value) -> Value {
    ask(home, "data_status", &body)
}

fn cut_short(path: &Path) {
    let bytes = fs::read(path).unwrap();
    fs::write(path, &bytes[..bytes.len() / 2]).unwrap();
}

/// path as a version's record writes it.
fn within(home: &Path, path: &Path) -> String {
    path.strip_prefix(home).unwrap().to_str().unwrap().replace('\\', "/")
}

fn refusal(answer: &Value) -> (&Value, &Value, &Value, &str) {
    let detail = &answer["detail"][0];
    (
        &answer["name"],
        &detail["code"],
        &detail["loc"],
        detail["hint"].as_str().unwrap_or(""),
    )
}

#[test]
fn a_version_says_what_it_was_made_from_and_no_table() {
    let found = status(&homes::demo("status-own-fields"), json!({}));
    let meta = found["meta"].as_object().unwrap();
    assert_eq!(meta.keys().collect::<Vec<_>>(), ["derived", "source"]);
    assert_eq!(found["meta"]["source"]["kind"], "baostock");
    assert_eq!(found["meta"]["derived"]["limits_format"], 2);
    assert_eq!(found["tables"], json!([]));
    assert_eq!(found["limit_check_current"], true);
    assert!(found.get("unreadable_versions").is_none());
}

/// The next update computes them again; until then the version serves as it is.
#[test]
fn a_version_with_the_price_limits_of_an_older_program_still_opens_and_is_backtested() {
    let home = homes::demo("status-older-limits");
    let version = status(&home, json!({}))["data_version"].as_u64().unwrap();
    let path = home.join(format!("versions/{version}.json"));
    let mut doc: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    doc["derived"]["limits_format"] = 1.into();
    fs::write(&path, doc.to_string()).unwrap();
    assert_eq!(status(&home, json!({}))["limit_check_current"], false);
    let strategy = json!({"factors": [{"name": "close", "expr": {"text": "C"}}], "top_n": 5});
    let request = json!({"strategy": strategy, "start": "2025-06-02", "end": "2025-11-28"});
    let run = ask(&home, "backtest", &request);
    assert!(run["orders"]["filled"].as_i64() > Some(0), "{run}");
}

#[test]
fn an_older_version_that_does_not_read_is_named_and_blocks_nothing_else() {
    let home = homes::versions("status-old-version", 2);
    let sound = status(&home, json!({}));
    cut_short(&home.join("versions/1.json"));
    let mut expected = sound;
    expected["versions"] = json!([2]);
    expected["version_list"]
        .as_array_mut()
        .unwrap()
        .retain(|v| v["id"] == 2);
    expected["unreadable_versions"] = json!([{
        "id": 1,
        "hint": "数据版本 1 的记录读不出来：当前数据不受影响，更新数据也照常，但在它不再保留之前，不会清理旧文件",
    }]);
    assert_eq!(status(&home, json!({})), expected);
    assert_eq!(status(&home, json!({"data_version": 2})), expected);
}

#[test]
fn an_older_version_that_does_not_read_is_refused_by_its_number_when_asked_for() {
    let home = homes::versions("status-old-version-asked", 2);
    cut_short(&home.join("versions/1.json"));
    let found = status(&home, json!({"data_version": 1}));
    let hint = "数据版本 1 读不出来，打不开：请改用当前版本";
    let expected = (
        &json!("USAGE"),
        &json!("data_root_incomplete"),
        &json!(["data_version"]),
        hint,
    );
    assert_eq!(refusal(&found), expected);
}

/// Version 1 is a way out where it does not need the same file.
#[test]
fn data_whose_current_version_does_not_read_is_refused_with_the_file_and_the_way_out() {
    for of_its_own in [true, false] {
        for name in ["record", "axis/calendar", "meta/securities"] {
            for gone in [true, false] {
                let home = common::folder("status-current");
                homes::growing(if of_its_own { 3 } else { 4 }).write(&home);
                homes::growing(4).write(&home);
                let path = match name {
                    "record" => home.join("versions/2.json"),
                    name => part(&home, 2, name),
                };
                match gone {
                    true => fs::remove_file(&path).unwrap(),
                    false => cut_short(&path),
                }
                let another_can_be_used = of_its_own || name == "record";
                let hint = broken_in_use(&within(&home, &path), gone, another_can_be_used);
                for body in [json!({}), json!({"data_version": 2})] {
                    let found = status(&home, body.clone());
                    let expected = (
                        &json!("USAGE"),
                        &json!("data_root_incomplete"),
                        &json!([]),
                        hint.as_str(),
                    );
                    assert_eq!(refusal(&found), expected, "{name} {body}: {found}");
                }
            }
        }
    }
}

#[test]
fn data_whose_manifest_does_not_read_is_refused_with_what_the_data_page_can_do() {
    let home = homes::versions("status-current-manifest", 2);
    cut_short(&home.join("manifest.json"));
    let folder = ask(&home, "folder_check", &json!({"path": home.to_str().unwrap()}));
    assert_eq!(folder["rebuildable"], true, "{folder}");
    let hint = manifest_lost("坏了");
    let found = status(&home, json!({}));
    let expected = (
        &json!("USAGE"),
        &json!("data_root_incomplete"),
        &json!([]),
        hint.as_str(),
    );
    assert_eq!(refusal(&found), expected, "{found}");
}

#[test]
fn the_python_version_s_data_is_refused_as_such() {
    let home = common::folder("status-python-data");
    common::write(&home.join("manifest.json"), br#"{"version": 1, "tables": {}}"#);
    let found = status(&home, json!({}));
    let (name, code, loc, hint) = refusal(&found);
    assert_eq!(
        (name, code, loc),
        (&json!("USAGE"), &json!("python_data_root"), &json!([]))
    );
    let folder = ask(&home, "folder_check", &json!({"path": home.to_str().unwrap()}));
    assert_eq!(Some(hint), folder["why"].as_str());
}

/// An index file that does not read stops only the version that has it, and only the operation that reads it. Version 1
/// named beside a damaged current one is no way out, so the refusal is the current one's.
#[test]
fn index_bars_that_do_not_read_are_refused_for_the_version_that_has_them() {
    for (name, cut, refused) in [
        ("old", &[1][..], &[1][..]),
        ("current", &[2], &[2]),
        ("both", &[1, 2], &[1, 2]),
    ] {
        let home = homes::versions(&format!("index-bars-cut-{name}"), 2);
        for &version in cut {
            cut_short(&part(&home, version, "meta/index_bars"));
        }
        let (loc, hint) = match name {
            "old" => (
                json!(["data_version"]),
                "数据版本 1 读不出来，打不开：请改用当前版本".to_string(),
            ),
            _ => {
                let path = within(&home, &part(&home, 2, "meta/index_bars"));
                (json!([]), broken_in_use(&path, false, name == "current"))
            }
        };
        for version in [1, 2] {
            let body = json!({"codes": ["000300.SH"], "data_version": version});
            let found = ask(&home, "data_index_bars", &body);
            if refused.contains(&version) {
                let expected = (&json!("USAGE"), &json!("data_root_incomplete"), &loc, hint.as_str());
                assert_eq!(refusal(&found), expected, "{name} {version}: {found}");
            } else {
                assert_eq!(found["data_version"], version, "{name}: {found}");
            }
            let days = ask(&home, "data_calendar", &json!({"data_version": version}));
            assert_eq!(days["data_version"], version, "{name}: {days}");
        }
    }
}

/// The path of a file of version id: a grid's block of 2024, or a meta table.
fn part(home: &Path, id: u64, name: &str) -> PathBuf {
    let text = fs::read(home.join(format!("versions/{id}.json"))).unwrap();
    let doc: Value = serde_json::from_slice(&text).unwrap();
    let path = match doc["files"].get(name) {
        Some(file) => &file["path"],
        None => {
            let blocks = doc["grid"][name]["blocks"].as_array().unwrap();
            let of_2024 = |block: &&Value| block["start"].as_str().unwrap().starts_with("2024");
            &blocks.iter().find(of_2024).unwrap()["path"]
        }
    };
    home.join(path.as_str().unwrap())
}

/// Each operation is refused where a file it reads does not read, for the version that has the file, and only there:
/// never answered as a day without a value, a stock without a name or an indicator without days.
#[test]
fn what_a_version_s_stocks_have_is_refused_where_it_does_not_read_for_the_version_that_has_it() {
    let old = "数据版本 1 读不出来，打不开：请改用当前版本";
    let close = json!({"codes": ["600000.SH"], "fields": ["close"]});
    let open = json!({"codes": ["600000.SH"], "fields": ["open"]});
    let value = |form: &str| json!({"codes": ["600000.SH"], "form": form});
    let asks = [
        ("search", "data_securities", json!({"query": "6"})),
        ("close", "data_bars", close),
        ("open", "data_bars", open),
        ("value", "expr_eval", value("\"close\"")),
        ("member", "expr_eval", value("\"member@000300.SH\"")),
        ("trial", "formula_trial", json!({"code": "600000.SH", "text": "V;"})),
        ("indicators", "expr_indicators", json!({})),
        ("issues", "data_issues", json!({})),
        ("delistings", "data_delistings", json!({})),
    ];
    for (id, name, refused) in [
        (1, "close", &["close", "value", "trial", "indicators", "delistings"][..]),
        (2, "close", &["close", "value", "trial", "indicators", "delistings"]),
        (
            2,
            "status",
            &["close", "open", "value", "member", "trial", "delistings"],
        ),
        (2, "tradestatus", &["indicators"]),
        (2, "meta/members", &["member", "indicators"]),
        (1, "issues", &["issues"]),
        (2, "issues", &["issues"]),
    ] {
        let home = homes::versions(&format!("reads-cut-{id}-{}", name.replace('/', "-")), 2);
        let (cut, other) = (part(&home, id, name), part(&home, 3 - id, name));
        assert_ne!(cut, other, "{name}: both versions read this file");
        cut_short(&cut);
        let current = broken_in_use(&within(&home, &cut), false, true);
        for version in [1, 2] {
            for (ask_name, operation, body) in &asks {
                let mut body = body.clone();
                body["data_version"] = json!(version);
                let found = ask(&home, operation, &body);
                if version == id && refused.contains(ask_name) {
                    let (loc, hint) = match id {
                        1 => (json!(["data_version"]), old),
                        _ => (json!([]), current.as_str()),
                    };
                    let expected = (&json!("USAGE"), &json!("data_root_incomplete"), &loc, hint);
                    assert_eq!(refusal(&found), expected, "{name} {id}, {ask_name}: {found}");
                } else {
                    assert_eq!(
                        found["data_version"],
                        json!(version),
                        "{name} {id}, {ask_name}: {found}"
                    );
                }
            }
        }
    }
}

/// The bars of an older version carry today's names, which only the current version has.
#[test]
fn an_older_version_s_bars_need_the_names_of_the_current_one() {
    let home = homes::versions("reads-names", 2);
    fs::remove_file(home.join("versions/2.json")).unwrap();
    for (operation, body) in [
        ("data_bars", json!({"codes": ["600000.SH"], "data_version": 1})),
        (
            "formula_trial",
            json!({"code": "600000.SH", "text": "C;", "data_version": 1}),
        ),
    ] {
        let found = ask(&home, operation, &body);
        let (name, code, loc, _) = refusal(&found);
        assert_eq!(
            (name, code, loc),
            (&json!("USAGE"), &json!("data_root_incomplete"), &json!([])),
            "{operation}"
        );
    }
}

/// Python opens the overrides file with every panel and fails where it is not UTF-8.
#[test]
fn an_overrides_file_that_does_not_read_changes_no_bars() {
    let home = homes::versions("reads-overrides", 2);
    let body = json!({"codes": ["600000.SH"]});
    let before = ask(&home, "data_bars", &body);
    assert!(!before["rows"].as_array().unwrap().is_empty(), "{before}");
    common::write(&home.join("overrides/delisting.toml"), b"\xff");
    assert_eq!(ask(&home, "data_bars", &body), before);
}

/// Without data the indicators have no days; data that does not read is another thing.
#[test]
fn indicators_of_data_that_does_not_read_are_refused_not_without_days() {
    let home = homes::versions("reads-indicators", 2);
    cut_short(&home.join("manifest.json"));
    for body in [json!({}), json!({"data_version": 1}), json!({"data_version": 9})] {
        let found = ask(&home, "expr_indicators", &body);
        assert_eq!(refusal(&found).1, &json!("data_root_incomplete"), "{body}: {found}");
    }
}

/// Version id of home without a trading day: its calendar file is there and sound, but empty.
fn without_days(home: &Path, id: u64) {
    let bytes = TableData::new(0).column::<i32>("date", &[]).unwrap().bytes();
    let (sha256, role) = (sha256_hex(&bytes), fields::CALENDAR.role);
    let path = fields::file_path(role, &sha256);
    fs::write(home.join(&path), &bytes).unwrap();
    let version = home.join(format!("versions/{id}.json"));
    let mut doc: Value = serde_json::from_slice(&fs::read(&version).unwrap()).unwrap();
    doc["calendar"] = json!({"days": 0, "first": null, "last": null});
    doc["files"][role] = json!({"path": path, "sha256": sha256, "bytes": bytes.len(), "rows": 0});
    fs::write(&version, doc.to_string()).unwrap();
}

/// The store opens such a version (data_calendar answers with no day); what needs a trading day refuses it, each
/// operation in the same words.
#[test]
fn a_version_without_a_trading_day_is_refused_alike_by_data_status_and_strategy_schedule() {
    for (id, asked, loc) in [
        (1, json!({"data_version": 1}), json!(["data_version"])),
        (2, json!({"data_version": 2}), json!([])),
        (2, json!({}), json!([])),
    ] {
        let home = homes::versions("status-without-days", 2);
        without_days(&home, id);
        assert_eq!(ask(&home, "data_calendar", &asked)["dates"], json!([]), "{id} {asked}");
        let found = status(&home, asked.clone());
        let (name, code, at, _) = refusal(&found);
        assert_eq!(
            (name, code, at),
            (&json!("USAGE"), &json!("data_root_incomplete"), &loc),
            "{id} {asked}: {found}"
        );
        let mut schedule = asked.clone();
        schedule["strategy"] = json!({});
        assert_eq!(ask(&home, "strategy_schedule", &schedule), found, "{id} {asked}");
    }
}

/// Of a folder that is not the data root in use.
const NO_MANIFEST: &str = "这里有数据，但是 manifest.json 不见了，打不开：请先从备份恢复 manifest.json；确定不要这些数据，就选一个空文件夹重新建库";

/// Versions without the file that says which is current: data to be restored, never an empty folder to be built anew.
/// Each operation that needs the data is asked, so that none answers as without any.
#[test]
fn data_without_its_manifest_is_refused_with_what_to_restore() {
    let home = homes::versions("no-manifest", 3);
    let saved = ask(&home, "pools_save", &json!({"name": "自选", "codes": ["600000.SH"]}))["id"].take();
    fs::remove_file(home.join("manifest.json")).unwrap();
    let before = common::files(&home);
    let hint_in_use = manifest_lost("不见了");
    let strategy = json!({"filters": [{"name": "上涨", "expr": {"text": "C > O"}}]});
    for (operation, body) in [
        ("data_status", json!({})),
        ("data_status", json!({"data_version": 2})),
        ("data_status", json!({"data_version": 9})),
        ("data_calendar", json!({})),
        ("data_index_bars", json!({"codes": ["000300.SH"]})),
        ("data_securities", json!({"query": "6"})),
        ("data_bars", json!({"codes": ["600000.SH"]})),
        ("data_issues", json!({})),
        ("data_delistings", json!({})),
        ("expr_eval", json!({"codes": ["600000.SH"], "form": "\"close\""})),
        ("formula_trial", json!({"code": "600000.SH", "text": "C;"})),
        ("expr_indicators", json!({})),
        ("expr_indicators", json!({"data_version": 2})),
        ("expr_indicators", json!({"data_version": 9})),
        ("strategy_schedule", json!({"strategy": strategy})),
        ("pools_from_index", json!({"index": "000300.SH"})),
        ("pools_export", json!({"id": saved})),
        ("storage_usage", json!({})),
        ("storage_cleanup", json!({})),
        ("storage_cleanup", json!({"dry_run": true})),
    ] {
        let found = ask(&home, operation, &body);
        let expected = (&json!("USAGE"), &json!("data_root_incomplete"), hint_in_use.as_str());
        let (name, code, _, hint) = refusal(&found);
        assert_eq!((name, code, hint), expected, "{operation} {body}: {found}");
    }
    for (operation, body) in [
        ("strategy_validate", json!({"strategy": strategy})),
        ("strategy_list", json!({})),
        ("pools_list", json!({})),
        ("pools_show", json!({"id": saved})),
        ("settings_show", json!({})),
    ] {
        let found = ask(&home, operation, &body);
        assert!(found.get("exit").is_none(), "{operation} needs no data: {found}");
    }
    assert_eq!(common::files(&home), before);
}

/// Neither the first-run setup nor another folder's choice takes it for a new one.
#[test]
fn data_without_its_manifest_never_opens_the_setup_and_is_not_taken() {
    let base = common::folder("no-manifest-setup");
    let home = homes::versions("no-manifest-setup/data", 3);
    fs::remove_file(home.join("manifest.json")).unwrap();
    let app = Context {
        settings: Some(base.join("settings.json")),
        default_home: Some(home.clone()),
        ..Context::default()
    };
    let status = common::call(&app, "setup_status", &json!({}));
    assert_eq!(
        (&status["has_data"], &status["needs_setup"]),
        (&json!(true), &json!(false))
    );

    let elsewhere = Context {
        default_home: Some(base.join("elsewhere")),
        ..app.clone()
    };
    let status = common::call(&elsewhere, "setup_status", &json!({}));
    assert_eq!(
        (&status["has_data"], &status["needs_setup"]),
        (&json!(false), &json!(true))
    );
    let checked = common::call(&elsewhere, "folder_check", &json!({"path": home}));
    assert_eq!(
        (&checked["kind"], &checked["why"]),
        (&json!("incomplete"), &json!(NO_MANIFEST))
    );
    for empty_ok in [true, false] {
        let found = common::call(
            &elsewhere,
            "data_use_home",
            &json!({"path": home, "empty_ok": empty_ok}),
        );
        let (_, code, _, hint) = refusal(&found);
        assert_eq!((code, hint), (&json!("data_root_incomplete"), NO_MANIFEST), "{found}");
    }
    assert!(!home.join("manifest.json").exists());
}

/// Whole weeks and months, and the days to come, need the day after the data's last: they are refused, and the folder
/// check names the file. Everything else goes on, and the folder can still be chosen.
#[test]
fn a_trading_calendar_that_does_not_read_stops_only_what_needs_it() {
    let home = homes::demo("calendar-cut");
    let trial = |period: &str| json!({"code": "600010.SH", "text": "C;", "period": period});
    let schedule = json!({"strategy": {"period": "week"}});
    let folder = || ask(&home, "folder_check", &json!({"path": home.to_str().unwrap()}));
    assert_eq!(status(&home, json!({}))["next_trading_day"], "2026-01-01");
    assert_eq!(folder().get("unreadable"), None);

    cut_short(&home.join("trading_days.json"));
    let hint = "交易日历（trading_days.json）读不出来，不知道数据之后哪天开市：更新一次数据会重新写好它，或者从备份恢复这个文件";
    for (operation, body) in [
        ("formula_trial", trial("week")),
        ("formula_trial", trial("month")),
        ("strategy_schedule", schedule),
    ] {
        let found = ask(&home, operation, &body);
        let expected = (&json!("USAGE"), &json!("data_root_incomplete"), &json!([]), hint);
        assert_eq!(refusal(&found), expected, "{operation} {body}: {found}");
    }
    for (operation, body) in [
        ("formula_trial", trial("day")),
        (
            "expr_eval",
            json!({"form": "[\"WEEK\",\"close\"]", "codes": ["600010.SH"]}),
        ),
        ("data_calendar", json!({})),
    ] {
        let found = ask(&home, operation, &body);
        assert_eq!(found["data_version"], 2, "{operation} {body}: {found}");
    }
    let found = status(&home, json!({}));
    assert_eq!(
        (&found["data_version"], &found["next_trading_day"]),
        (&json!(2), &Value::Null)
    );
    let found = folder();
    assert_eq!(found["kind"], "app_data");
    let effect = "交易日历（trading_days.json）读不出来：用到周线或月线的选股、解释和公式试算，还有调仓日程，现在都不能用；别的不受影响。更新一次数据会重新写好它，或者从备份恢复这个文件";
    assert_eq!(
        found["unreadable"],
        json!([{"file": "trading_days.json", "hint": effect}])
    );
}
