//! What runs_list, runs_show, runs_report and runs_diff answer where Python has no answer to compare with: of a file
//! that does not read, of the App's own runs, of one computed by rules that have changed since. The runs are those of
//! the library fixture's demo home, or made of them; what Python answers about these is in tests/library.rs.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use serde_json::{Value, json};
use wq_core::canonical::digest;
use wq_core::record::{Use, parts};
use wq_service::json::{JsonValue, form_of};
use wq_service::pyjson::loads;
use wq_service::runs::Archive;
use wq_service::{Context, app_only};
use wq_store::{RecordFile, Store};

mod common;

use common::{call, copy, detail, frames, while_closed};

fn context(home: &Path) -> Context {
    Context {
        home: Some(home.to_path_buf()),
        ..Context::default()
    }
}

/// The ids of a home's runs, as the list has them.
fn ids(home: &Path) -> Vec<String> {
    let rows = call(&context(home), "runs_list", &json!({}))["rows"].clone();
    let id = |row: &Value| row["id"].as_str().unwrap().to_string();
    rows.as_array().unwrap().iter().map(id).collect()
}

fn path_of(home: &Path, id: &str) -> PathBuf {
    home.join("runs").join(format!("{id}.wqrun"))
}

fn show(home: &Path, id: &str) -> Value {
    call(&context(home), "runs_show", &json!({"id": id}))
}

/// The list's row of a run.
fn row(home: &Path, id: &str) -> Value {
    let rows = call(&context(home), "runs_list", &json!({}))["rows"].clone();
    let found = rows.as_array().unwrap().iter().find(|row| row["id"] == id);
    found.unwrap_or_else(|| panic!("no {id} in {rows}")).clone()
}

/// A run saved in home, the newest there with its run.json and made.json changed by change: its id.
fn saved(home: &Path, change: impl FnOnce(&mut Value, &mut Value)) -> String {
    saved_with(home, change, vec![])
}

/// So, with the tables given for its own.
fn saved_with(home: &Path, change: impl FnOnce(&mut Value, &mut Value), tables: Vec<(&str, Vec<u8>)>) -> String {
    let file = RecordFile::open(&path_of(home, &ids(home)[0])).unwrap();
    let read = |name: &str| file.part(name).unwrap().unwrap();
    let document = |name: &str| loads(&String::from_utf8(read(name)).unwrap()).unwrap().to_serde();
    let (mut run, mut made) = (document("run.json"), document("made.json"));
    change(&mut run, &mut made);
    let id = digest(&form_of(&JsonValue::from(run["inputs"].clone())));
    run["id"] = json!(id);
    let parts: Vec<(&str, Vec<u8>)> = file
        .parts()
        .iter()
        .map(|part| match part.name.as_str() {
            "run.json" => ("run.json", run.to_string().into_bytes()),
            "made.json" => ("made.json", made.to_string().into_bytes()),
            name => {
                let given = tables.iter().find(|(of, _)| *of == name);
                (name, given.map_or_else(|| read(name), |(_, bytes)| bytes.clone()))
            }
        })
        .collect();
    Archive::new(home).save(&id, &parts).unwrap();
    id
}

/// The file with byte n another: a newer format's (byte 8), or damaged.
fn with_byte(path: &Path, n: usize, byte: u8) {
    let mut bytes = fs::read(path).unwrap();
    bytes[n] = byte;
    fs::write(path, bytes).unwrap();
}

/// Each by its code, at the id asked for, and in the words the list has: whatever page or strategy that is asked for,
/// and without counting them.
#[test]
fn a_file_that_does_not_read_is_named_by_the_list_as_the_others_refuse_it() {
    let home = copy("demo", "runs-unread");
    let all = ids(&home);
    let [damaged, newer, copied, ..] = &all[..] else {
        panic!("{all:?}")
    };
    with_byte(&path_of(&home, damaged), 80, 0xff);
    with_byte(&path_of(&home, newer), 8, 2);
    let copy = home.join("runs").join("a copy.wqrun");
    fs::copy(path_of(&home, copied), &copy).unwrap();
    for file in [path_of(&home, damaged), path_of(&home, newer), copy] {
        let written = UNIX_EPOCH + Duration::from_secs(1_772_600_767);
        let file = File::options().write(true).open(file).unwrap();
        file.set_modified(written).unwrap();
    }
    let page = call(
        &context(&home),
        "runs_list",
        &json!({"limit": 1, "strategy_hash": "0".repeat(16)}),
    );
    assert_eq!((&page["total"], &page["rows"]), (&json!(0), &json!([])));
    let page = call(&context(&home), "runs_list", &json!({"limit": 1}));
    assert_eq!(page["total"], all.len() - 2);
    let unreadable = page["unreadable"].as_array().unwrap();
    let mut expected = vec![
        (format!("{damaged}.wqrun"), json!(damaged), "bad_file"),
        (format!("{newer}.wqrun"), json!(newer), "saved_by_newer"),
        ("a copy.wqrun".to_string(), Value::Null, "bad_name"),
    ];
    expected.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(unreadable.len(), expected.len(), "{unreadable:?}");
    for (found, (file, id, code)) in unreadable.iter().zip(&expected) {
        assert_eq!(
            (&found["file"], &found["id"], &found["code"]),
            (&json!(file), id, &json!(code))
        );
        assert_eq!(
            found["bytes"],
            fs::metadata(home.join("runs").join(file)).unwrap().len()
        );
        assert_eq!(found["modified_at"], "2026-03-04T05:06:07+00:00");
    }
    let hint = |id: &str| unreadable.iter().find(|found| found["id"] == id).unwrap()["hint"].clone();
    for (id, code) in [(damaged, "bad_file"), (newer, "saved_by_newer")] {
        for operation in ["runs_show", "runs_report"] {
            let answer = call(&context(&home), operation, &json!({"id": id}));
            assert_eq!(
                detail(&answer),
                (code, &json!(["id"]), hint(id).as_str().unwrap()),
                "{operation}"
            );
        }
        let answer = call(&context(&home), "runs_diff", &json!({"a": copied, "b": id}));
        assert_eq!(detail(&answer), (code, &json!(["b"]), hint(id).as_str().unwrap()));
    }
}

/// The system does not let it be read now: it is there, and neither damaged nor unknown.
#[test]
fn a_run_that_may_not_be_read_is_named_and_refused_as_such() {
    let home = copy("demo", "runs-closed");
    let id = ids(&home).remove(0);
    let (page, shown) = while_closed(&path_of(&home, &id), || {
        (call(&context(&home), "runs_list", &json!({})), show(&home, &id))
    });
    let code = if cfg!(windows) { "file_in_use" } else { "no_access" };
    assert_eq!(
        (&page["unreadable"][0]["id"], &page["unreadable"][0]["code"]),
        (&json!(id), &json!(code))
    );
    assert_eq!(detail(&shown).0, code);
    assert!(home.join("settings.json").is_file(), "it pins a run");
    let listed = while_closed(&home.join("settings.json"), || {
        call(&context(&home), "runs_list", &json!({}))
    });
    assert_eq!(
        listed["detail"][0]["code"], code,
        "which runs are pinned is not known: {listed}"
    );
}

/// The list reads no table, so a run whose tables are damaged is in it; it is refused once it is opened.
#[test]
fn a_run_with_a_damaged_table_is_refused_when_it_is_opened() {
    let home = copy("demo", "runs-table");
    let id = ids(&home).remove(0);
    let last = fs::metadata(path_of(&home, &id)).unwrap().len() as usize - 9;
    with_byte(&path_of(&home, &id), last, 0x5a);
    assert_eq!(row(&home, &id)["id"], id);
    assert_eq!(detail(&show(&home, &id)).0, "bad_file");
}

/// Its sha256 is right, so it is no accident of a disk; none of its numbers can be told.
#[test]
fn a_run_of_no_days_is_refused_as_damaged_by_all_that_open_it() {
    let home = copy("demo", "runs-no-days");
    let newest = Archive::new(&home).open(&ids(&home)[0]).unwrap();
    let mut found = frames(newest.tables().unwrap());
    let ledger = &mut found.ledger;
    ledger.daily.truncate(1);
    (ledger.positions, ledger.orders, ledger.delisted) = (vec![], vec![], vec![]);
    found.benchmark = found.benchmark.map(|closes| closes[..1].to_vec());
    (found.picks, found.funnel, found.decisions) = (vec![], vec![], vec![]);
    (found.anomalies, found.exits) = (vec![], None);
    let tables = parts(&found).unwrap();
    let id = saved_with(
        &home,
        |run, _| run["inputs"]["description"]["cash"] = json!(1e5),
        tables,
    );
    for operation in ["runs_show", "runs_report"] {
        let answer = call(&context(&home), operation, &json!({"id": id}));
        assert_eq!(detail(&answer).0, "bad_file", "{operation}");
    }
}

/// An order on a stock's anomalous day, the seq-th of the run.
fn on_an_anomaly(level: &str, seq: u32) -> Use {
    Use {
        row: 1,
        col: 0,
        channel: "fill".into(),
        anomaly_date: 19_000,
        kind: "event_added".into(),
        class: "adjustment".into(),
        level: level.into(),
        root: None,
        full_history: None,
        decision: None,
        order_status: Some("filled".into()),
        seq,
        value: None,
        share: None,
    }
}

/// The newest run's tables, but these uses of anomalous data.
fn with_uses(home: &Path, uses: Vec<Use>) -> Vec<(&'static str, Vec<u8>)> {
    let newest = Archive::new(home).open(&ids(home)[0]).unwrap();
    let mut found = frames(newest.tables().unwrap());
    found.anomalies = uses;
    parts(&found).unwrap()
}

/// A use of data the run was to leave out is one that leaving out the day cannot take back; a notice never is.
#[test]
fn the_uses_of_the_levels_a_run_leaves_out_are_told() {
    let home = copy("demo", "runs-left-out");
    let levels = ["error", "suspicious", "suspicious", "notice"];
    let uses = with_uses(&home, levels.map(|level| on_an_anomaly(level, 0)).to_vec());
    for (anomalies, suspicious, unavoidable) in
        [("flag", false, 0), ("exclude_day", false, 1), ("exclude_day", true, 3)]
    {
        let data = json!({"anomalies": anomalies, "exclude_suspicious": suspicious});
        let id = saved_with(
            &home,
            |run, _| run["inputs"]["description"]["data"] = data,
            uses.clone(),
        );
        let shown = &show(&home, &id)["anomalies"];
        assert_eq!(shown["unavoidable"], unavoidable, "{anomalies} {suspicious}");
    }
}

/// runs_anomalies has the others.
#[test]
fn a_run_counts_every_use_of_anomalous_data_and_shows_the_first_20() {
    let home = copy("demo", "runs-uses");
    let uses = with_uses(&home, (0..21).map(|seq| on_an_anomaly("error", seq)).collect());
    let id = saved_with(&home, |run, _| run["inputs"]["description"]["cash"] = json!(1e5), uses);
    let shown = &show(&home, &id)["anomalies"];
    let sample: Vec<u64> = shown["sample"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["seq"].as_u64().unwrap())
        .collect();
    assert_eq!((&shown["fills"], sample), (&json!(21), (0..20).collect()));
}

/// Another version of WeQuant may have had other metrics.
#[test]
fn a_metric_that_only_one_of_two_runs_has_differs_between_them() {
    let home = copy("demo", "runs-metrics");
    let old = ids(&home).remove(0);
    let metric = |unit: &str, value: Value| json!({"value": value, "unit": unit, "reason": null});
    let metrics = json!({"metrics": {"trading_days": metric("days", json!(3)), "fresh": metric("ratio", json!(0.5))}});
    let new = saved_with(
        &home,
        |run, _| run["inputs"]["description"]["cash"] = json!(1e5),
        vec![("metrics.json", metrics.to_string().into_bytes())],
    );
    let differ = |a: &str, b: &str| {
        let found = call(&context(&home), "runs_diff", &json!({"a": a, "b": b}));
        let mut metrics = found["metrics"].as_array().into_iter().flatten();
        let fresh = metrics.find(|one| one["name"] == "fresh");
        fresh.unwrap_or_else(|| panic!("{found}")).clone()
    };
    let expected = |a: Value, b: Value| json!({"name": "fresh", "unit": "ratio", "a": a, "b": b});
    assert_eq!(differ(&old, &new), expected(Value::Null, json!(0.5)));
    assert_eq!(differ(&new, &old), expected(json!(0.5), Value::Null));
}

/// By the version file it read, not by its number: another data folder has other versions of the same numbers.
#[test]
fn a_run_of_the_app_can_be_run_again_while_the_very_data_it_read_is_kept() {
    let home = copy("demo", "runs-again");
    let data = Store::open(&home).unwrap();
    let key = data.digest().to_string();
    for (version, key, again) in [
        (data.id(), &key, true),
        (data.id(), &"0".repeat(64), false),
        (99, &key, false),
    ] {
        let id = saved(&home, |run, made| {
            run["inputs"]["data_key"] = json!(key);
            run["inputs"]["description"]["cash"] = json!(1e5 + version as f64); // another run for each
            made["from"] = json!("app");
            made["store_version"] = json!(version);
        });
        let row = row(&home, &id);
        assert_eq!(row["rerunnable"], again, "{version} {key}");
        assert_eq!((row.get("from_python"), row.get("outdated")), (None, None), "{row}");
        assert_eq!(show(&home, &id)["rerunnable"], again);
    }
    let converted = saved(&home, |run, made| {
        run["inputs"]["data_key"] = json!(key);
        run["inputs"]["description"]["cash"] = json!(2e5);
        (made["from"], made["store_version"]) = (json!("python"), json!(data.id()));
    });
    let row = row(&home, &converted);
    assert_eq!((&row["from_python"], &row["rerunnable"]), (&json!(true), &json!(false)));
}

/// Run again, it would come out otherwise, though its data is there.
#[test]
fn a_run_by_rules_that_have_changed_since_says_so_and_is_not_run_again() {
    let home = copy("demo", "runs-outdated");
    let data = Store::open(&home).unwrap();
    for (from, converted) in [("app", Value::Null), ("python", json!(true))] {
        let id = saved(&home, |run, made| {
            run["inputs"]["data_key"] = json!(data.digest());
            run["inputs"]["versions"]["execution"] = json!(1);
            made["from"] = json!(from);
            made["store_version"] = json!(data.id());
        });
        for found in [row(&home, &id), show(&home, &id)] {
            assert_eq!(
                (&found["from_python"], &found["outdated"], &found["rerunnable"]),
                (&converted, &json!(true), &json!(false))
            );
        }
    }
}

/// None is made up: the rules may have changed since.
#[test]
fn a_run_whose_fees_were_not_recorded_says_so_and_shows_none() {
    let home = copy("demo", "runs-fees");
    let before = show(&home, &ids(&home)[0]);
    let id = saved(&home, |run, _| {
        run["fees"] = Value::Null;
        run["inputs"]["description"]["cash"] = json!(1e5);
    });
    let shown = show(&home, &id);
    assert_eq!(shown["fees"], json!([]));
    let mut warnings = before["warnings"].as_array().unwrap().clone();
    warnings.push(shown["warnings"].as_array().unwrap().last().unwrap().clone());
    assert_eq!(shown["warnings"], json!(warnings));
    assert_eq!(warnings.last().unwrap()["code"], "fees_unknown");
    assert!(app_only::WARNINGS.iter().any(|(code, _)| *code == "fees_unknown"));
}

/// The version in use may be damaged, or there may be none: what a run says of itself needs no data.
#[test]
fn runs_are_read_without_their_data() {
    let home = copy("demo", "runs-no-data");
    let (list, id) = (call(&context(&home), "runs_list", &json!({})), ids(&home).remove(0));
    let shown = show(&home, &id);
    fs::write(home.join("manifest.json"), "{").unwrap();
    assert_eq!(call(&context(&home), "runs_list", &json!({})), list);
    assert_eq!(show(&home, &id), shown);
}
