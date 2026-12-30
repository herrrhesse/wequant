//! What changes the run archive or takes a record out of it: runs_pin, runs_delete, runs_export, runs_import and the
//! clean-up of the runs beyond the archive's limit. The runs are those of the demo market (common/homes.rs).

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use wq_core::canonical::digest;
use wq_core::record::{Frames, parts};
use wq_service::Context;
use wq_service::json::{JsonValue, form_of};
use wq_service::pyjson::loads;
use wq_service::runs::{Archive, Record};
use wq_store::{RecordFile, record_bytes};

use common::{call, detail, files, folder, frames, homes, while_closed, write};

fn context(home: &Path) -> Context {
    Context {
        home: Some(home.to_path_buf()),
        ..Context::default()
    }
}

/// The ids of a home's runs, newest first.
fn ids(home: &Path) -> Vec<String> {
    let rows = call(&context(home), "runs_list", &json!({}))["rows"].clone();
    let id = |row: &Value| row["id"].as_str().unwrap().to_string();
    rows.as_array().unwrap().iter().map(id).collect()
}

fn path_of(home: &Path, id: &str) -> PathBuf {
    home.join("runs").join(format!("{id}.wqrun"))
}

fn import(home: &Path, path: &Path) -> Value {
    call(&context(home), "runs_import", &json!({"path": path}))
}

/// The record at path with a part made of its own by change.
fn with_part(path: &Path, name: &str, change: impl Fn(String) -> String) -> Vec<u8> {
    let file = RecordFile::open(path).unwrap();
    let bytes = |part: &str| file.part(part).unwrap().unwrap().into_owned();
    let parts = file.parts().iter().map(|part| match part.name == name {
        true => (name, change(String::from_utf8(bytes(name)).unwrap()).into_bytes()),
        false => (part.name.as_str(), bytes(&part.name)),
    });
    record_bytes(&parts.collect::<Vec<_>>()).unwrap()
}

fn without_part(path: &Path, name: &str) -> Vec<u8> {
    let file = RecordFile::open(path).unwrap();
    let others = file.parts().iter().filter(|part| part.name != name);
    let others: Vec<_> = others
        .map(|part| (part.name.as_str(), file.part(&part.name).unwrap().unwrap().into_owned()))
        .collect();
    assert_eq!(others.len() + 1, file.parts().len(), "it has {name}");
    record_bytes(&others).unwrap()
}

/// The record at path with its tables as change leaves them.
fn with_tables(path: &Path, change: impl Fn(&mut Frames)) -> Vec<u8> {
    let file = RecordFile::open(path).unwrap();
    let mut found = frames(wq_core::record::Tables::of(&file).unwrap());
    change(&mut found);
    let mut tables: BTreeMap<_, _> = parts(&found).unwrap().into_iter().collect();
    let all = file.parts().iter().map(|part| {
        let bytes = tables.remove(part.name.as_str());
        (
            part.name.as_str(),
            bytes.unwrap_or_else(|| file.part(&part.name).unwrap().unwrap().into_owned()),
        )
    });
    record_bytes(&all.collect::<Vec<_>>()).unwrap()
}

/// Of the five runs the second oldest is pinned before.
#[test]
fn the_runs_that_are_pinned_stay_when_the_others_are_cleaned_up() {
    let home = homes::demo("runs-changed");
    let all = ids(&home);
    let ask = |operation: &str, body: Value| call(&context(&home), operation, &body);
    let mut both = [&all[0], &all[3]];
    both.sort();
    assert_eq!(ask("runs_pin", json!({"id": all[0]}))["pinned_runs"], json!(both));
    let unpinned = ask("runs_pin", json!({"id": all[3], "pinned": false}));
    assert_eq!(unpinned["pinned_runs"], json!([all[0]]));

    ask("settings_update", json!({"runs_limit_gb": 1e-9}));
    let mut others = all[1..].to_vec();
    others.reverse();
    let cleaned = ask("storage_cleanup", json!({}));
    assert_eq!(cleaned["runs_removed"], json!(others), "the oldest first");
    assert_eq!(ids(&home), all[..1]);

    assert_eq!(ask("runs_delete", json!({"id": all[0]}))["id"], json!(all[0]));
    assert_eq!(ids(&home), [""; 0]);
    let settings = ask("settings_show", json!({}));
    assert_eq!(
        (&settings["pinned_runs"], &settings["runs_limit_gb"]),
        (&json!([]), &json!(1e-9))
    );
}

/// Whatever the folder: the file is the record itself, and comes back byte for byte.
#[test]
fn an_exported_run_is_imported_as_it_was() {
    let (home, other) = (homes::demo("runs-exported"), folder("runs-imported"));
    let id = &ids(&home)[0];
    let record = fs::read(path_of(&home, id)).unwrap();
    let file = other.join("exports").join("我的 回测");
    let written = call(&context(&home), "runs_export", &json!({"id": id, "path": file}));
    assert_eq!(written, json!({"path": file, "bytes": record.len()}));
    assert_eq!(import(&other, &file), json!({"id": id, "added": true, "name": null}));
    assert_eq!(fs::read(path_of(&other, id)).unwrap(), record);
    assert_eq!(ids(&other), std::slice::from_ref(id));
    let before = files(&other);
    assert_eq!(import(&other, &file), json!({"id": id, "added": false, "name": null}));
    assert_eq!(files(&other), before);
}

/// A rename changes its name and nothing that another part of its record says; with the name off again, the file is
/// what it was.
#[test]
fn a_run_is_renamed_and_nothing_else_of_it_changes() {
    let home = homes::demo("runs-renamed");
    let all = ids(&home);
    let ask = |operation: &str, body: Value| call(&context(&home), operation, &body);
    let rename = |name: Value| ask("runs_rename", json!({"id": all[1], "name": name}));
    let names = || {
        let rows = ask("runs_list", json!({}))["rows"].clone();
        let name = |row: &Value| row["name"].clone();
        rows.as_array().unwrap().iter().map(name).collect::<Vec<_>>()
    };
    let before = files(&home);
    let named = "动量加止损，持有 10";
    assert_eq!(
        rename(json!(format!("  {named} "))),
        json!({"id": all[1], "name": named})
    );
    assert_eq!(
        names(),
        [json!(null), json!(named), json!(null), json!(null), json!(null)]
    );
    assert_eq!(ids(&home), all, "in the order they were made");
    let shown = ask("runs_show", json!({"id": all[1]}));
    assert_eq!((&shown["name"], &shown["pinned"]), (&json!(named), &json!(false)));
    let report = ask("runs_report", json!({"id": all[1]}))["report"].clone();
    assert!(
        report
            .as_str()
            .unwrap()
            .starts_with(&format!("# Backtest {}: {named}\n", all[1]))
    );
    let (was, is) = (
        &before[&format!("runs/{}.wqrun", all[1])],
        fs::read(path_of(&home, &all[1])).unwrap(),
    );
    let parts = |bytes: &[u8]| {
        let path = folder("runs-renamed-parts").join("a.wqrun");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        let file = RecordFile::open(&path).unwrap();
        let others = file.parts().iter().filter(|part| part.name != "made.json");
        others.map(|part| (part.name.clone(), part.sha256)).collect::<Vec<_>>()
    };
    assert_eq!(parts(was), parts(&is));

    for (name, says) in [("二\n行".to_string(), "一行"), ("长".repeat(81), "80")] {
        let refused = rename(json!(name));
        let why = &refused["detail"][0];
        assert_eq!((&why["code"], &why["loc"]), (&json!("wrong_type"), &json!(["name"])));
        assert!(why["hint"].as_str().unwrap().contains(says), "{why}");
    }
    assert_eq!(rename(json!("长".repeat(80)))["name"], json!("长".repeat(80)));
    assert_eq!(rename(json!(" ")), json!({"id": all[1], "name": null}));
    assert_eq!(files(&home), before);
    let unknown = ask("runs_rename", json!({"id": "0".repeat(16), "name": "x"}));
    assert_eq!(unknown["detail"][0]["code"], "unknown_run");
}

/// A name from outside is for a run that has none; the user's own stays.
#[test]
fn an_import_brings_a_name_only_to_a_run_without_one() {
    let (home, other) = (homes::demo("runs-named-export"), folder("runs-named-import"));
    let id = &ids(&home)[0];
    let export = |home: &Path, name: Option<&str>| {
        call(&context(home), "runs_rename", &json!({"id": id, "name": name}));
        let file = home.join(format!("{}.wqrun", name.unwrap_or("none")));
        call(&context(home), "runs_export", &json!({"id": id, "path": file}));
        file
    };
    let (none, first, second) = (
        export(&home, None),
        export(&home, Some("一")),
        export(&home, Some("二")),
    );
    let told = |file: &Path| {
        let told = import(&other, file);
        let kept = call(&context(&other), "runs_show", &json!({"id": id}))["name"].clone();
        assert_eq!(told["name"], kept);
        (told["added"].clone(), kept)
    };
    assert_eq!(told(&none), (json!(true), json!(null)));
    assert_eq!(told(&first), (json!(false), json!("一")));
    assert_eq!(fs::read(path_of(&other, id)).unwrap(), fs::read(&first).unwrap());
    for file in [&second, &none] {
        assert_eq!(told(file), (json!(false), json!("一")));
    }
}

/// The list reads no table, so it does not know of this damage.
#[test]
fn a_run_with_a_damaged_table_is_not_exported() {
    let home = homes::demo("runs-export-damaged");
    let id = &ids(&home)[0];
    let mut record = fs::read(path_of(&home, id)).unwrap();
    let last = record.len() - 100;
    record[last] ^= 1;
    fs::write(path_of(&home, id), record).unwrap();
    let before = files(&home);
    let answer = call(&context(&home), "runs_export", &json!({"id": id}));
    assert_eq!((detail(&answer).0, detail(&answer).1), ("bad_file", &json!(["id"])));
    assert_eq!(files(&home), before);
}

/// Each is refused at path, and only what is Python's is said to be.
#[test]
fn a_file_that_is_no_whole_record_is_not_imported() {
    let (home, other) = (homes::demo("runs-import-from"), folder("runs-import-refused"));
    let whole = path_of(&home, &ids(&home)[0]);
    let record = fs::read(&whole).unwrap();
    let mut table = record.clone();
    let last = table.len() - 100;
    table[last] ^= 1;
    let mut newer = record.clone();
    newer[8] = u8::MAX;
    let of_another_id = with_part(&whole, "run.json", |run| run.replacen("\"top_n\":", "\"top_n\":1", 1));
    let without_days = with_tables(&whole, |found| {
        found.ledger.daily.clear();
        found.benchmark = Some(vec![]);
    });
    let undecided = without_part(&whole, "detail");
    let file = folder("runs-import-file").join("a.wqrun");
    for (what, bytes, code, of_python) in [
        ("a text", b"nothing".to_vec(), "bad_file", false),
        ("Python's", b"PK\x03\x04 and more".to_vec(), "bad_file", true),
        ("cut short", record[..record.len() - 8].to_vec(), "bad_file", false),
        ("a damaged table", table, "bad_file", false),
        ("another run than its id says", of_another_id, "bad_file", false),
        ("a run of no days", without_days, "bad_file", false),
        ("a run without its decisions", undecided, "bad_file", false),
        ("a newer WeQuant's", newer, "saved_by_newer", false),
    ] {
        write(&file, &bytes);
        let answer = import(&other, &file);
        let (found, loc, hint) = detail(&answer);
        assert_eq!(
            (found, loc, hint.contains("Python")),
            (code, &json!(["path"]), of_python),
            "{what}"
        );
        assert!(!other.join("runs").exists(), "{what}");
    }
    for path in [file.with_file_name("gone.wqrun"), home.join("runs")] {
        let answer = import(&other, &path);
        assert_eq!(
            (&answer["name"], &answer["detail"][0]["code"]),
            (&json!("NOT_FOUND"), &json!("no_file"))
        );
    }
    write(&file, &record);
    let answer = while_closed(&file, || import(&other, &file));
    assert_ne!(detail(&answer).0, "bad_file", "it may be whole: {answer}");
}

/// A home of a test, and the newest of its runs with its record at path.
struct Known {
    home: PathBuf,
    path: PathBuf,
    id: String,
}

fn known(test: &str) -> Known {
    let home = homes::demo(test);
    let id = ids(&home).remove(0);
    let path = path_of(&home, &id);
    Known { home, path, id }
}

/// The bytes of the record at a path with something changed.
type Change = Box<dyn Fn(&Path) -> Vec<u8>>;

/// What the record of a run becomes that is run again elsewhere, and the parts whose results are others then.
type Again = (&'static str, Change, &'static [&'static str]);

fn metric(name: &'static str, change: fn(f64) -> f64) -> Change {
    Box::new(move |path| {
        with_part(path, "metrics.json", |text| {
            let mut found = loads(&text).unwrap().to_serde();
            let value = &mut found["metrics"][name]["value"];
            *value = json!(change(value.as_f64().unwrap()));
            found.to_string()
        })
    })
}

fn picks(change: fn(&mut wq_core::strategy::Pick)) -> Change {
    Box::new(move |path| {
        with_tables(path, |found| {
            let pick = found.picks.iter_mut().find(|pick| pick.weight.is_some());
            change(pick.unwrap());
        })
    })
}

fn document(name: &'static str, change: fn(&mut Value)) -> Change {
    Box::new(move |path| {
        with_part(path, name, |text| {
            let mut found = loads(&text).unwrap().to_serde();
            change(&mut found);
            found.to_string()
        })
    })
}

/// Only what the maths library computes may differ, and only in its last digits; how a record was made, and what it
/// notes of the calendar and the fees, is no result.
#[test]
fn two_records_of_a_run_are_the_same_but_for_the_last_digits_of_some_numbers() {
    const LAST: f64 = 1.0 + 0.9e-9;
    const MORE: f64 = 1.0 + 1.2e-9;
    let again: Vec<Again> = vec![
        ("annual return", metric("annual_return", |x| x * LAST), &[]),
        (
            "annual return, more",
            metric("annual_return", |x| x * MORE),
            &["metrics.json"],
        ),
        (
            "without the best days",
            metric("annual_return_ex_best", |x| x * LAST),
            &[],
        ),
        ("total return", metric("total_return", |x| x * LAST), &["metrics.json"]),
        (
            "sharpe without a risk-free rate",
            metric("sharpe", |x| x * LAST),
            &["metrics.json"],
        ),
        (
            "a metric gone",
            document("metrics.json", |doc| {
                drop(doc["metrics"].as_object_mut().unwrap().remove("turnover"))
            }),
            &["metrics.json"],
        ),
        ("a score", picks(|pick| pick.score *= LAST), &[]),
        ("a score, more", picks(|pick| pick.score *= MORE), &["picks"]),
        (
            "a weight",
            picks(|pick| pick.weight = pick.weight.map(|x| x * LAST)),
            &[],
        ),
        (
            "a weight, more",
            picks(|pick| pick.weight = pick.weight.map(|x| x * MORE)),
            &["picks"],
        ),
        ("a weight gone", picks(|pick| pick.weight = None), &["picks"]),
        (
            "a weight before its limit",
            picks(|pick| pick.raw_weight = pick.raw_weight.map(|x| x * LAST)),
            &[],
        ),
        (
            "a weight before its limit, more",
            picks(|pick| pick.raw_weight = pick.raw_weight.map(|x| x * MORE)),
            &["picks"],
        ),
        (
            "a pick more",
            Box::new(|path| with_tables(path, |found| found.picks.truncate(found.picks.len() - 1))),
            &["picks"],
        ),
        ("a rank", picks(|pick| pick.rank += 1), &["picks"]),
        (
            "the cash of a day",
            Box::new(|path| with_tables(path, |found| found.ledger.daily[5].cash *= LAST)),
            &["daily"],
        ),
        (
            "the last day",
            document("run.json", |doc| doc["end"] = json!("2024-12-30")),
            &["run.json"],
        ),
        (
            "a stock looked at",
            document("run.json", |doc| doc["detail"]["sha256"] = json!("0")),
            &["run.json"],
        ),
        (
            "the next trading day",
            document("run.json", |doc| {
                doc["next_open"] = json!({"date": "2025-01-02", "estimated": true})
            }),
            &[],
        ),
        ("the fees", document("run.json", |doc| doc["fees"] = Value::Null), &[]),
        (
            "how it was made",
            document("made.json", |doc| doc["code_version"] = json!("another")),
            &[],
        ),
        (
            "a warning",
            document("warnings.json", |doc| {
                *doc = json!([{"code": "cash_left", "text": "", "params": {}}])
            }),
            &["warnings.json"],
        ),
    ];
    let known = known("runs-same");
    let archive = Archive::new(&known.home);
    let other = folder("runs-same-file").join("b.wqrun");
    for (what, change, expected) in again {
        let changed = change(&known.path);
        assert_ne!(changed, fs::read(&known.path).unwrap(), "{what}");
        write(&other, &changed);
        let other = Record::open(&other).unwrap();
        let there = archive.open(&known.id).unwrap();
        assert_eq!(there.differs_from(&other).unwrap(), expected, "{what}");
        assert_eq!(other.differs_from(&there).unwrap(), expected, "{what}, the other way");
    }
}

/// The numbers of the maths library are in the Sharpe ratio too where a risk-free rate is taken off.
#[test]
fn a_sharpe_ratio_with_a_risk_free_rate_may_differ_in_its_last_digits() {
    let known = known("runs-sharpe");
    let rate = |doc: &mut Value| doc["inputs"]["description"]["metrics"]["risk_free_rate"] = json!(0.02);
    let (one, two) = (known.home.join("one"), known.home.join("two"));
    write(&one, &with_id(&document("run.json", rate)(&known.path), &known.home));
    write(&two, &metric("sharpe", |x| x * (1.0 + 0.9e-9))(&one));
    let open = |path: &Path| Record::open(path).unwrap();
    assert_eq!(open(&one).differs_from(&open(&two)).unwrap(), [""; 0]);
}

/// The record with the id its inputs have.
fn with_id(record: &[u8], home: &Path) -> Vec<u8> {
    let path = home.join("without-its-id");
    write(&path, record);
    with_part(&path, "run.json", |text| {
        let mut run = loads(&text).unwrap().to_serde();
        let inputs = form_of(&JsonValue::from(run["inputs"].clone()));
        run["id"] = json!(digest(&inputs));
        run.to_string()
    })
}

/// The one that is here stays, whatever the file has.
#[test]
fn an_import_never_replaces_a_run_that_is_here() {
    let known = known("runs-import-there");
    let there = fs::read(&known.path).unwrap();
    let file = folder("runs-import-there-file").join("b.wqrun");
    for (change, refused) in [
        (metric("annual_return", |x| x * (1.0 + 1e-12)), false),
        (metric("annual_return", |x| x + 0.01), true),
    ] {
        write(&file, &change(&known.path));
        let answer = import(&known.home, &file);
        match refused {
            false => assert_eq!(answer, json!({"id": known.id, "added": false, "name": null})),
            true => assert_eq!((detail(&answer).0, detail(&answer).1), ("bad_file", &json!(["path"]))),
        }
        assert_eq!(fs::read(&known.path).unwrap(), there);
    }
    write(&file, &there);
    let (mut damaged, mut newer) = (there.clone(), there);
    let last = damaged.len() - 100;
    damaged[last] ^= 1; // in a table: the list does not know of it
    newer[8] = u8::MAX;
    for (bytes, code) in [(damaged, "bad_file"), (newer, "saved_by_newer")] {
        fs::write(&known.path, &bytes).unwrap();
        let answer = import(&known.home, &file);
        let (found, loc, hint) = detail(&answer);
        let to_be_deleted = code == "bad_file";
        assert_eq!(
            (found, loc, hint.contains('删')),
            (code, &json!(["path"]), to_be_deleted)
        );
        assert_eq!(fs::read(&known.path).unwrap(), bytes);
    }
    let answer = while_closed(&known.path, || import(&known.home, &file));
    let (code, _, hint) = detail(&answer);
    assert!(
        ["no_access", "file_in_use"].contains(&code) && !hint.contains('删'),
        "{answer}"
    );
}

/// Nobody else removes one that does not read; and it may be pinned, as it may read again.
#[test]
fn a_run_that_does_not_read_is_pinned_and_deleted_as_any_other() {
    let known = known("runs-delete-unread");
    let whole = fs::read(&known.path).unwrap();
    for (at, byte) in [(8, 0xff), (80, 0xff)] {
        let mut bytes = whole.clone();
        bytes[at] = byte;
        fs::write(&known.path, &bytes).unwrap();
        let settings = call(&context(&known.home), "runs_pin", &json!({"id": known.id}));
        assert!(
            settings["pinned_runs"].as_array().unwrap().contains(&json!(known.id)),
            "{settings}"
        );
        let deleted = call(&context(&known.home), "runs_delete", &json!({"id": known.id}));
        assert_eq!(deleted, json!({"id": known.id, "bytes": bytes.len()}));
        assert!(!known.path.exists());
        let settings = call(&context(&known.home), "settings_show", &json!({}));
        assert!(!settings["pinned_runs"].as_array().unwrap().contains(&json!(known.id)));
    }
}

/// The lock another program changing the settings holds (tests/storage.rs).
#[cfg(unix)]
fn hold(home: &Path) -> fs::File {
    let file = fs::File::create(home.join(".settings.lock")).unwrap();
    file.lock().unwrap();
    file
}

/// The user would not see that it is gone. A pin without its run does nothing.
#[cfg(unix)]
#[test]
fn a_deletion_is_told_though_the_pin_cannot_be_taken_off() {
    let known = known("runs-delete-busy");
    call(&context(&known.home), "runs_pin", &json!({"id": known.id}));
    let _held = hold(&known.home);
    let deleted = call(&context(&known.home), "runs_delete", &json!({"id": known.id}));
    assert_eq!((&deleted["id"], known.path.exists()), (&json!(known.id), false));
}

/// A clean-up holds the settings while it deletes runs: a run it takes meanwhile is not said to be kept.
#[cfg(unix)]
#[test]
fn a_run_deleted_while_the_settings_are_waited_for_is_not_pinned() {
    for pinned in [true, false] {
        let known = known(&format!("runs-pin-gone-{pinned}"));
        let settings = format!("{{\"pinned_runs\": [\"{}\"]}}", known.id);
        set(&known.home, &settings);
        let (held, path) = (hold(&known.home), known.path.clone());
        let clean_up = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            fs::remove_file(path).unwrap();
            drop(held);
        });
        let answer = call(
            &context(&known.home),
            "runs_pin",
            &json!({"id": known.id, "pinned": pinned}),
        );
        clean_up.join().unwrap();
        assert_eq!(
            (&answer["name"], &answer["detail"][0]["code"]),
            (&json!("NOT_FOUND"), &json!("unknown_run")),
            "{answer}"
        );
        assert_eq!(fs::read_to_string(known.home.join("settings.json")).unwrap(), settings);
    }
}

fn set(home: &Path, settings: &str) {
    fs::write(home.join("settings.json"), settings).unwrap();
}

/// Only a pin is taken off: a file written by hand keeps its form.
#[test]
fn deleting_a_run_that_is_not_pinned_leaves_the_settings_file_alone() {
    let known = known("runs-delete-unpinned");
    let settings = "{ \"runs_limit_gb\" : 3 }";
    set(&known.home, settings);
    let deleted = call(&context(&known.home), "runs_delete", &json!({"id": known.id}));
    assert_eq!(deleted["id"], json!(known.id));
    assert_eq!(fs::read_to_string(known.home.join("settings.json")).unwrap(), settings);
}

/// By its default runs would go that the user keeps: the older ones of 11, or one that was pinned.
#[test]
fn while_the_settings_do_not_say_which_runs_stay_none_is_cleaned_up_and_the_answer_says_why() {
    let known = known("runs-kept");
    let all = ids(&known.home);
    let id = &known.id;
    let ask = |operation: &str| call(&context(&known.home), operation, &json!({}));
    for settings in [
        "{\"runs_limit_gb\": 1e-9, \"pinned_",
        "{\"runs_limit_gb\": 1e-9, \"pinned_runs\": \"5\"}",
        &format!("{{\"runs_limit_gb\": 1e-9, \"pinned_runs\": [\"{id}\", \"x\"]}}"),
        "{\"runs_limit_gb\": \"1e-9\"}",
        "{\"runs_limit_gb\": 1e999}",
    ] {
        set(&known.home, settings);
        let hints = ask("settings_show")["problem_hints"].clone();
        let (usage, cleaned) = (ask("storage_usage"), ask("storage_cleanup"));
        assert_eq!(
            (&usage["free_runs"], &cleaned["runs_removed"]),
            (&json!(0), &json!([])),
            "{settings}"
        );
        assert_eq!(
            (&usage["runs_kept"], &cleaned["after"]["runs_kept"]),
            (&hints[0], &hints[0]),
            "{settings}"
        );
        assert_eq!(ids(&known.home), all, "{settings}");
    }
    let elsewhere = folder("runs-kept-none");
    write(&elsewhere.join("settings.json"), b"{");
    let usage = call(&context(&elsewhere), "storage_usage", &json!({}));
    assert_eq!(usage.get("runs_kept"), None, "there is no run to keep");
}

/// The list reads again then, so that a clean-up goes by it.
#[test]
fn a_pin_keeps_the_runs_that_a_list_which_does_not_read_does_name() {
    let known = known("runs-pins-kept");
    let all = ids(&known.home);
    let (named, id) = (&all[4], &known.id);
    set(
        &known.home,
        &format!("{{\"runs_limit_gb\": 1e-9, \"pinned_runs\": [\"{named}\", \"x\", 5]}}"),
    );
    let settings = call(&context(&known.home), "runs_pin", &json!({"id": id}));
    let mut pinned = [named.clone(), id.clone()];
    pinned.sort();
    assert_eq!(
        (&settings["pinned_runs"], &settings["problems"]),
        (&json!(pinned), &json!([]))
    );
    let cleaned = call(&context(&known.home), "storage_cleanup", &json!({}));
    assert_eq!(cleaned["runs_removed"].as_array().unwrap().len(), all.len() - 2);
    assert_eq!(ids(&known.home), [id.clone(), named.clone()]);
}

/// Which runs were pinned before is lost with the file: saving anything over it does not say that they may go.
#[test]
fn once_the_settings_were_damaged_no_run_is_cleaned_up_until_the_limit_is_set() {
    let known = known("runs-settings-lost");
    let all = ids(&known.home);
    let ask = |operation: &str, body: Value| call(&context(&known.home), operation, &body);
    let limit = || {
        let written = fs::read(known.home.join("settings.json")).unwrap();
        serde_json::from_slice::<Value>(&written).unwrap()["runs_limit_gb"].clone()
    };
    for (operation, body) in [
        ("settings_update", json!({})),
        ("runs_pin", json!({"id": known.id, "pinned": false})),
        ("runs_pin", json!({"id": known.id})),
    ] {
        set(&known.home, "{\"runs_limit_gb\": 9.0, \"pinned_");
        let hint = ask(operation, body)["problem_hints"][0].clone();
        assert!(hint.is_string(), "{operation}");
        ask("runs_pin", json!({"id": all[4]})); // over a file that reads by now
        assert_eq!(limit(), Value::Null, "{operation}");
        let cleaned = ask("storage_cleanup", json!({}));
        assert_eq!(
            (&cleaned["runs_removed"], &cleaned["after"]["runs_kept"]),
            (&json!([]), &hint),
            "{operation}"
        );
    }
    let settings = ask("settings_update", json!({"runs_limit_gb": 1e-9}));
    assert_eq!(settings["problems"], json!([]));
    let cleaned = ask("storage_cleanup", json!({}));
    assert_eq!(cleaned["runs_removed"].as_array().unwrap().len(), all.len() - 2);
}

/// No pin of it is known, so there is none to take off.
#[test]
fn deleting_a_run_leaves_damaged_settings_as_they_are() {
    let known = known("runs-delete-settings-lost");
    let damaged = format!("{{\"pinned_runs\": [\"{}\"", known.id);
    set(&known.home, &damaged);
    let deleted = call(&context(&known.home), "runs_delete", &json!({"id": known.id}));
    assert_eq!(deleted["id"], json!(known.id));
    assert_eq!(fs::read_to_string(known.home.join("settings.json")).unwrap(), damaged);
}

/// A run may be pinned just then.
#[cfg(unix)]
#[test]
fn a_clean_up_deletes_nothing_while_the_settings_are_being_saved() {
    let known = known("runs-clean-busy");
    set(&known.home, "{\"runs_limit_gb\": 1e-9}");
    write(&known.home.join("tmp/123-0-456.tmp"), b""); // what a clean-up of the data removes
    let _held = hold(&known.home);
    let before = files(&known.home);
    let answer = call(&context(&known.home), "storage_cleanup", &json!({}));
    assert_eq!(detail(&answer).0, "store_busy");
    assert_eq!(files(&known.home), before);
}

/// Another program's files may be there.
#[cfg(unix)]
#[test]
fn nothing_is_cleaned_up_where_the_runs_are_behind_a_link() {
    let known = known("runs-clean-link");
    set(&known.home, "{\"runs_limit_gb\": 1e-9}");
    write(&known.home.join("tmp/123-0-456.tmp"), b"");
    let elsewhere = folder("runs-clean-elsewhere");
    fs::rename(known.home.join("runs"), &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, known.home.join("runs")).unwrap();
    let before = files(&known.home);
    let answer = call(&context(&known.home), "storage_cleanup", &json!({}));
    assert_eq!(answer["detail"][0]["code"], "outside_data_root", "{answer}");
    assert_eq!(files(&known.home), before);
}

/// They stay when the data is built anew, or is not there yet.
#[test]
fn runs_are_counted_and_cleaned_up_without_data() {
    let known = known("runs-clean-from");
    let home = folder("runs-clean-alone");
    let bytes = write(&path_of(&home, &known.id), &fs::read(&known.path).unwrap());
    set(&home, "{\"runs_limit_gb\": 1e-9}");
    let cleaned = call(&context(&home), "storage_cleanup", &json!({}));
    let before = &cleaned["before"];
    for field in ["runs", "free_runs", "free"] {
        assert_eq!(before[field], json!(bytes), "{field}");
    }
    assert_eq!(cleaned["runs_removed"], json!([known.id]));
    assert!(!home.join(".lock").exists(), "no lock file of data that is not there");
}
