//! Saving strategies: what comes back from an export, what a save that fails leaves behind, and the names and sizes of
//! files. The answers to the usual saves, and the files they write, are in answers.rs.

mod common;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use common::{call, files};
use serde_json::{Value, json};
use wq_service::{Context, Fresh};

thread_local!(static IDS: Cell<u32> = const { Cell::new(0) });

/// A fixed time, and ids counted from s-00000001.
fn fresh() -> Fresh {
    IDS.set(0);
    Fresh {
        now: now_text,
        token: || {
            IDS.set(IDS.get() + 1);
            format!("{:08x}", IDS.get())
        },
    }
}

fn now_text() -> String {
    "2026-01-01T00:00:00+00:00".into()
}

fn context(home: &Path, fresh: Fresh) -> Context {
    Context {
        home: Some(home.to_path_buf()),
        fresh,
        ..Context::default()
    }
}

/// A fresh home holding files.
fn home(name: &str, files: &BTreeMap<String, Vec<u8>>) -> PathBuf {
    let home = common::folder(name);
    fs::create_dir_all(&home).unwrap();
    for (name, bytes) in files {
        common::write(&home.join(name), bytes);
    }
    home
}

/// Each strategy's own text has a limit, of 200,000 characters; the file may hold many.
#[test]
fn a_file_of_many_strategies_may_be_longer_than_one_strategy() {
    let home = common::folder("import-long");
    let strategies: Vec<Value> = (0..400)
        .map(|n| json!({"name": format!("s{n}"), "note": "长".repeat(1_000), "strategy": {"max_weight": 0.5}}))
        .collect();
    let file = json!({"text": Value::from(strategies).to_string(), "file_name": "many.json"});
    let imported = call(&context(&home, fresh()), "strategy_import", &file);
    assert_eq!(imported["strategies"].as_array().map(Vec::len), Some(400), "{imported}");
}

/// Every version comes back with the hash it was saved with.
#[test]
fn code_after_a_byte_order_mark_comes_back_from_an_export_with_its_history() {
    let home = home("marked-code", &BTreeMap::new());
    let context = context(&home, fresh());
    for (id, tops) in [("marked", [3, 4, 5]), ("other", [6, 7, 8])] {
        for top_n in tops {
            let factor = json!({"name": "涨幅", "expr": {"text": "C / REF(C, 20)"}});
            let code = format!("\u{feff}{}\n", json!({"factors": [factor], "top_n": top_n}));
            let saved = call(&context, "strategy_save", &json!({"code": code, "id": id, "name": id}));
            assert_eq!(saved["created"], json!(true), "{saved}");
        }
    }
    let hashes = |id: &str| -> Vec<Value> {
        let listed = call(&context, "strategy_versions", &json!({"id": id}));
        let rows = listed["rows"].as_array().unwrap().iter();
        rows.map(|row| row["strategy_hash"].clone()).collect()
    };
    let saved = [hashes("marked"), hashes("other")];
    assert_eq!(saved[0].len(), 3);

    let body = json!({"ids": ["marked", "other"], "history": true});
    let exported = call(&context, "strategy_export", &body);
    let text = fs::read_to_string(exported["path"].as_str().unwrap()).unwrap();
    let file = json!({"text": text, "file_name": "a.json"});
    let preview = call(&context, "strategy_import_preview", &file);
    let imported = call(&context, "strategy_import", &file);
    for (k, id) in ["marked", "other"].into_iter().enumerate() {
        let item = &preview["items"][k];
        assert_eq!(item["ok"], json!(true), "{item}");
        assert_eq!(
            (&item["name"], &item["versions"]),
            (&json!(format!("{id} (2)")), &json!(3))
        );
        assert!(saved[k].contains(&item["strategy_hash"]), "{item}");
        let id = imported["strategies"][k]["id"].as_str().unwrap();
        assert_eq!(hashes(id), saved[k]);
    }
}

/// Exported alone, a strategy made in the form comes back under its name and opens in the form; one written as code
/// comes back as its own text, named after the file.
#[test]
fn a_strategy_exported_alone_comes_back_as_it_was_made() {
    let home = home("alone", &BTreeMap::new());
    let context = context(&home, fresh());
    let strategy = json!({"factors": [{"name": "涨幅", "expr": {"text": "C / REF(C, 20)"}}], "top_n": 7});
    let code = "{\"top_n\": 7,\n   \"factors\": [{\"name\": \"涨幅\", \"expr\": {\"text\": \"C / REF(C, 20)\"}}]}\n";
    let saves = [
        ("form", "动量: 7 只", json!({"strategy": strategy, "note": "第一版"})),
        ("code", "手写的", json!({"code": code})),
    ];
    for (mode, name, mut body) in saves {
        body["name"] = json!(name);
        let saved = call(&context, "strategy_save", &body);
        let exported = call(&context, "strategy_export", &json!({"ids": [saved["id"]]}));
        let text = fs::read_to_string(exported["path"].as_str().unwrap()).unwrap();
        match mode {
            "code" => assert_eq!(text, code),
            _ => {
                let wrapper: Value = serde_json::from_str(&text).unwrap();
                assert_eq!(
                    (&wrapper["name"], &wrapper["mode"], &wrapper["note"]),
                    (&json!(name), &json!("form"), &json!("第一版"))
                );
            }
        }
        let before = call(&context, "strategy_show", &json!({"id": saved["id"]}));
        fs::remove_dir_all(home.join("strategies")).unwrap(); // another computer's library
        let file = json!({"text": text, "file_name": "手写的.json"});
        let imported = call(&context, "strategy_import", &file);
        let after = call(
            &context,
            "strategy_show",
            &json!({"id": imported["strategies"][0]["id"]}),
        );
        for key in ["name", "mode", "strategy_hash", "note"] {
            assert_eq!(after[key], before[key], "{key}: {after}");
        }
        assert_eq!(after["mode"], json!(mode));
    }
}

/// A folder is in the way of its lock file: the folder made for it goes again.
#[test]
fn a_new_strategy_that_cannot_be_saved_leaves_nothing() {
    let before = BTreeMap::from([("strategies/mine/1.json".to_string(), b"{}\n".to_vec())]);
    let home = home("new-fails", &before);
    thread_local!(static LOCK: RefCell<PathBuf> = const { RefCell::new(PathBuf::new()) });
    LOCK.set(home.join("strategies/s-00000001/.lock"));
    let blocking = Fresh {
        now: || {
            LOCK.with_borrow(|lock| fs::create_dir(lock).unwrap()); // its folder is made by now
            now_text()
        },
        ..fresh()
    };
    let body = json!({"strategy": {}, "name": "新"});
    let answer = call(&context(&home, blocking), "strategy_save", &body);
    assert_eq!(answer["exit"].as_i64().map(|exit| exit > 0), Some(true), "{answer}");
    assert_eq!(files(&home), before);
    assert_eq!(fs::read_dir(home.join("strategies")).unwrap().count(), 1);
}

/// The second strategy's second version cannot be saved: every folder the import made goes, and nothing else changes.
#[test]
fn an_import_that_fails_half_way_leaves_the_library_as_it_was() {
    let before = BTreeMap::from([
        ("strategies/mine/1.json".to_string(), b"{}\n".to_vec()),
        ("strategies/s-00000001/notes.txt".to_string(), b"mine too".to_vec()),
        ("strategies/s-broken/1.json".to_string(), b"\xff".to_vec()),
    ]);
    let home = home("half-import", &before);
    thread_local!(static LOCKS: RefCell<PathBuf> = const { RefCell::new(PathBuf::new()) });
    LOCKS.set(home.join("strategies/s-00000003/.lock"));
    let counted = fresh();
    let blocking = Fresh {
        // before the second version of the second strategy: a folder where its lock file is
        now: || {
            LOCKS.with_borrow(|lock| {
                if lock.exists() {
                    fs::remove_file(lock).unwrap();
                    fs::create_dir(lock).unwrap();
                }
            });
            now_text()
        },
        ..counted
    };
    let version = |n: u32| json!({"strategy": {"max_weight": 1.0 / f64::from(n)}});
    let strategy = |n: u32| json!({"strategy": version(n)["strategy"], "history": [version(n + 1)]});
    let text = json!([strategy(2), strategy(4)]).to_string();
    let body = json!({"text": text, "file_name": "a.json"});
    let answer = call(&context(&home, blocking), "strategy_import", &body);
    assert_eq!(answer["exit"].as_i64().map(|exit| exit > 0), Some(true), "{answer}");
    assert_eq!(files(&home), before);
    assert_eq!(fs::read_dir(home.join("strategies")).unwrap().count(), 3);
    let again = call(&context(&home, fresh()), "strategy_import", &body);
    assert_eq!(again["strategies"].as_array().map(Vec::len), Some(2), "{again}");
}

/// Linux takes the names Windows does not.
#[cfg(unix)]
#[test]
fn a_name_only_windows_refuses_is_written() {
    let home = home("odd-names", &BTreeMap::new());
    let context = context(&home, fresh());
    call(&context, "strategy_save", &json!({"strategy": {}, "id": "s1"}));
    for name in ["a:b.json", "NUL.json", "a."] {
        let body = json!({"ids": ["s1"], "path": home.join(name)});
        let answer = call(&context, "strategy_export", &body);
        assert_eq!(answer["path"], json!(home.join(name)), "{answer}");
        let written: Value = serde_json::from_str(&fs::read_to_string(home.join(name)).unwrap()).unwrap();
        assert_eq!(written["strategy"], json!({}));
    }
}

/// Windows writes a:b into a stream of a, and NUL nowhere. Alone, a:b.json is b.json on the drive A, which no machine
/// here has.
#[cfg(windows)]
#[test]
fn a_name_windows_does_not_keep_is_refused() {
    let home = home("bad-names", &BTreeMap::new());
    let context = context(&home, fresh());
    call(&context, "strategy_save", &json!({"strategy": {}, "id": "s1"}));
    let before = files(&home);
    // as text: home.join("a:b.json") is "a:b.json"
    let inside = |name: &str| (format!("{}\\{name}", home.display()), "bad_name");
    let mut paths = ["a:b.json", "NUL.json", "com1", "a?.json", "a."].map(inside).to_vec();
    paths.push(("a:b.json".to_string(), "no_directory"));
    for (path, expected) in paths {
        let body = json!({"ids": ["s1"], "path": path});
        let answer = call(&context, "strategy_export", &body);
        let (code, loc, _) = common::detail(&answer);
        assert_eq!((code, loc), (expected, &json!(["path"])), "{path}");
    }
    assert_eq!(files(&home), before);
}

/// 2 MB of text are read (and here refused for the next limit), one byte more is not.
#[test]
fn a_file_of_the_largest_size_is_read() {
    let context = context(&home("largest", &BTreeMap::new()), fresh());
    for (size, code) in [
        (2 * 1024 * 1024, "file_has_errors"),
        (2 * 1024 * 1024 + 1, "file_too_large"),
    ] {
        let body = json!({"text": " ".repeat(size), "file_name": "a.json"});
        let answer = call(&context, "strategy_import", &body);
        assert_eq!(common::detail(&answer).0, code, "{size}");
    }
}
