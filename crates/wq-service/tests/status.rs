//! data_status where the App's answer is its own: the fields it fills otherwise than Python, and data of which something
//! does not read, for data_index_bars and strategy_schedule too. A damaged version that is not asked for never blocks
//! the rest: the answer names it. The data is a copy of the library fixture's (tests/library.rs compares the sound one
//! to Python's answers).

mod common;

use std::fs;
use std::path::{Path, PathBuf};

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

/// A copy of a home of the library fixture for one test: two versions, 2 the current one.
fn copy(home: &str, test: &str) -> PathBuf {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/library-fixtures/homes")
        .join(home);
    let target = common::folder(test);
    let mut todo = vec![PathBuf::new()];
    while let Some(folder) = todo.pop() {
        fs::create_dir_all(target.join(&folder)).unwrap();
        let entries = fs::read_dir(source.join(&folder))
            .unwrap_or_else(|e| panic!("{}: {e}; run uv run python -m tools.fixtures library", source.display()));
        for entry in entries {
            let entry = entry.unwrap();
            let path = folder.join(entry.file_name());
            match entry.file_type().unwrap().is_dir() {
                true => todo.push(path),
                false => drop(fs::copy(entry.path(), target.join(&path)).unwrap()),
            }
        }
    }
    target
}

fn cut_short(path: &Path) {
    let bytes = fs::read(path).unwrap();
    fs::write(path, &bytes[..bytes.len() / 2]).unwrap();
}

/// The one file under home of a role's folder and name, such as axis/calendar.
fn file(home: &Path, folder: &str, name: &str) -> PathBuf {
    let mut found = fs::read_dir(home.join(folder))
        .unwrap()
        .map(|entry| entry.unwrap().path());
    found
        .find(|path| path.file_name().unwrap().to_string_lossy().starts_with(name))
        .unwrap()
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
fn a_version_says_what_it_was_made_from_and_no_table_or_next_day() {
    let found = status(&copy("demo", "status-own-fields"), json!({}));
    let meta = found["meta"].as_object().unwrap();
    assert_eq!(meta.keys().collect::<Vec<_>>(), ["derived", "source"]);
    assert_eq!(found["meta"]["source"]["kind"], "wequant");
    assert_eq!(found["meta"]["derived"]["limits_format"], 1);
    assert_eq!(found["tables"], json!([]));
    assert_eq!(found["next_trading_day"], Value::Null);
    assert_eq!(found["update_due"], Value::Null);
    assert_eq!(found["limit_check_current"], true);
    assert!(found.get("unreadable_versions").is_none());
}

#[test]
fn an_older_version_that_does_not_read_is_named_and_blocks_nothing_else() {
    let home = copy("csi300", "status-old-version");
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
        "hint": "数据版本 1 的记录读不出来：当前数据不受影响，但下次更新数据会失败",
    }]);
    assert_eq!(status(&home, json!({})), expected);
    assert_eq!(status(&home, json!({"data_version": 2})), expected);
}

#[test]
fn an_older_version_that_does_not_read_is_refused_by_its_number_when_asked_for() {
    let home = copy("csi300", "status-old-version-asked");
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

/// Refused with what folder_check says of the folder, whichever version is asked for.
#[test]
fn data_whose_current_version_does_not_read_is_refused_as_the_folder_check_says() {
    type Damage = fn(&Path);
    let damages: [(&str, Damage); 5] = [
        ("manifest", |home| cut_short(&home.join("manifest.json"))),
        ("record", |home| cut_short(&home.join("versions/2.json"))),
        ("record-gone", |home| {
            fs::remove_file(home.join("versions/2.json")).unwrap()
        }),
        ("axis-gone", |home| {
            fs::remove_file(file(home, "axis", "calendar")).unwrap()
        }),
        ("securities-gone", |home| {
            fs::remove_file(file(home, "meta", "securities")).unwrap()
        }),
    ];
    for (name, damage) in damages {
        let home = copy("csi300", &format!("status-current-{name}"));
        damage(&home);
        let folder = ask(&home, "folder_check", &json!({"path": home.to_str().unwrap()}));
        let why = folder["why"].as_str().unwrap_or_else(|| panic!("{name}: {folder}"));
        for body in [json!({}), json!({"data_version": 1}), json!({"data_version": 2})] {
            let found = status(&home, body.clone());
            let expected = (&json!("USAGE"), &json!("data_root_incomplete"), &json!([]), why);
            assert_eq!(refusal(&found), expected, "{name} {body}: {found}");
        }
    }
}

#[test]
fn a_current_version_whose_files_are_there_but_do_not_read_is_refused_too() {
    for (folder, name) in [("axis", "calendar"), ("meta", "securities")] {
        let home = copy("csi300", &format!("status-current-cut-{name}"));
        cut_short(&file(&home, folder, name));
        let found = status(&home, json!({}));
        let hint = "这里的数据版本记录读不出来，打不开：请选别的文件夹，或者选一个空文件夹重新建库";
        let expected = (&json!("USAGE"), &json!("data_root_incomplete"), &json!([]), hint);
        assert_eq!(refusal(&found), expected, "{name}: {found}");
    }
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
    let old = "数据版本 1 读不出来，打不开：请改用当前版本";
    let current = "这里的数据版本记录读不出来，打不开：请选别的文件夹，或者选一个空文件夹重新建库";
    let none: [&str; 0] = [];
    for (name, cut, refused) in [
        ("old", &[1][..], vec![(1, json!(["data_version"]), old)]),
        ("current", &[2], vec![(2, json!(none), current)]),
        (
            "both",
            &[1, 2],
            vec![(1, json!(none), current), (2, json!(none), current)],
        ),
    ] {
        let home = copy("quoted", &format!("index-bars-cut-{name}"));
        for version in cut {
            let text = fs::read(home.join(format!("versions/{version}.json"))).unwrap();
            let doc: Value = serde_json::from_slice(&text).unwrap();
            cut_short(&home.join(doc["files"]["meta/index_bars"]["path"].as_str().unwrap()));
        }
        for version in [1, 2] {
            let body = json!({"codes": ["000300.SH"], "data_version": version});
            let found = ask(&home, "data_index_bars", &body);
            match refused.iter().find(|(at, _, _)| *at == version) {
                Some((_, loc, hint)) => {
                    let expected = (&json!("USAGE"), &json!("data_root_incomplete"), loc, *hint);
                    assert_eq!(refusal(&found), expected, "{name} {version}: {found}");
                }
                None => assert_eq!(found["data_version"], version, "{name}: {found}"),
            }
            let days = ask(&home, "data_calendar", &json!({"data_version": version}));
            assert_eq!(days["data_version"], version, "{name}: {days}");
        }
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
    let old = "数据版本 1 读不出来，打不开：请改用当前版本";
    let current = "这里的数据版本记录读不出来，打不开：请选别的文件夹，或者选一个空文件夹重新建库";
    for (id, asked, loc, hint) in [
        (1, json!({"data_version": 1}), json!(["data_version"]), old),
        (2, json!({"data_version": 2}), json!([]), current),
        (2, json!({}), json!([]), current),
    ] {
        let home = copy("quoted", "status-without-days");
        without_days(&home, id);
        assert_eq!(ask(&home, "data_calendar", &asked)["dates"], json!([]), "{id} {asked}");
        let found = status(&home, asked.clone());
        let expected = (&json!("USAGE"), &json!("data_root_incomplete"), &loc, hint);
        assert_eq!(refusal(&found), expected, "{id} {asked}: {found}");
        let mut schedule = asked.clone();
        schedule["strategy"] = json!({});
        assert_eq!(ask(&home, "strategy_schedule", &schedule), found, "{id} {asked}");
    }
}
