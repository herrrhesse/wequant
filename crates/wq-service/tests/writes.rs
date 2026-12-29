//! What the App writes under <home>/strategies and <home>/pools, in <home>/settings.json and where strategy_export writes: the sequences of requests in
//! tests/library-fixtures/writes.json (tools/diff/library_writes.py), each in a fresh home, get Python's answers and
//! leave Python's files, byte for byte; where a step differs from Python, its code is one
//! app_only::DIFFERENT_ANSWERS lists. And what a write that fails leaves behind.
//! The fixture is generated, not committed (D20): `uv run python -m tools.fixtures library`.

mod common;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{MAIN_SEPARATOR, Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use common::{call, files, placed, shared};
use serde_json::{Value, json};
use wq_service::{Context, Fresh, app_only, call_body};

/// When version file n was written: n minutes after it (library_writes.WRITTEN).
const WRITTEN: u64 = 1_767_312_000;

thread_local! {
    static NOW: RefCell<String> = const { RefCell::new(String::new()) };
    static IDS: Cell<u32> = const { Cell::new(0) };
}

/// The fixture's clock and ids: fixed, and counted from s-00000001.
fn fresh(now: &str) -> Fresh {
    NOW.set(now.to_string());
    IDS.set(0);
    Fresh {
        now: || NOW.with_borrow(String::clone),
        token: || {
            IDS.set(IDS.get() + 1);
            format!("{:08x}", IDS.get())
        },
    }
}

fn context(home: &Path, fresh: Fresh) -> Context {
    Context {
        home: Some(home.to_path_buf()),
        fresh,
        ..Context::default()
    }
}

fn sequences() -> Vec<Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/library-fixtures/writes.json");
    let text = fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "cannot read {}: {error}\nthe fixture is generated, not committed (D20); write it with\n    \
             uv run python -m tools.fixtures library",
            path.display()
        )
    });
    serde_json::from_str(&text).unwrap()
}

/// A file as the fixture gives it: its text, or its bytes in hexadecimal.
fn bytes(file: &Value) -> Vec<u8> {
    let Some(hex) = file.get("hex") else {
        return file.as_str().unwrap().as_bytes().to_vec();
    };
    let hex = hex.as_str().unwrap();
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).unwrap();
    (0..hex.len()).step_by(2).map(byte).collect()
}

/// A sequence's before or after: each path from the home with its bytes.
fn listed(files: &Value) -> BTreeMap<String, Vec<u8>> {
    let files = files.as_object().unwrap().iter();
    files.map(|(path, file)| (path.clone(), bytes(file))).collect()
}

/// A fresh home holding files.
fn home(name: &str, files: &BTreeMap<String, Vec<u8>>) -> PathBuf {
    let home = common::folder(name);
    fs::create_dir_all(&home).unwrap();
    for (name, bytes) in files {
        let path = home.join(name);
        common::write(&path, bytes);
        let stem = path.file_stem().unwrap().to_str().unwrap();
        if let Some(n) = stem.parse::<u64>().ok().filter(|&n| n < 100) {
            let written = UNIX_EPOCH + Duration::from_secs(WRITTEN + 60 * n);
            let file = File::options().write(true).open(&path).unwrap();
            file.set_modified(written).unwrap();
        }
    }
    home
}

#[test]
fn every_sequence_gets_its_answers_and_leaves_its_files() {
    let mut differ = Vec::new();
    for (k, sequence) in sequences().iter().enumerate() {
        let home = home(&format!("writes-{k}"), &listed(&sequence["before"]));
        let context = context(&home, fresh(sequence["now"].as_str().unwrap()));
        for step in sequence["steps"].as_array().unwrap() {
            let text = |field: &str| step[field].as_str().unwrap();
            let operation = text("operation");
            let body = placed(text("body"), &home, '/'); // as asked: a path may be typed with `/` on Windows too
            let answer = placed(text("answer"), &home, MAIN_SEPARATOR);
            let (rust, _) = call_body(&context, operation, body.as_bytes());
            let (rust, answer) = (shared(operation, &rust), shared(operation, &answer));
            if rust != answer {
                differ.push(format!(
                    "{}: {operation} {body}\n  answer: {answer}\n  rust:   {rust}",
                    sequence["name"]
                ));
            }
        }
        let (after, found) = (listed(&sequence["after"]), files(&home));
        let names: Vec<&String> = after.keys().chain(found.keys()).collect();
        for name in names.into_iter().filter(|name| after.get(*name) != found.get(*name)) {
            let shown = |files: &BTreeMap<String, Vec<u8>>| {
                files.get(name).map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            };
            differ.push(format!(
                "{}: {name}\n  after: {:?}\n  rust:  {:?}",
                sequence["name"],
                shown(&after),
                shown(&found)
            ));
        }
    }
    assert!(differ.is_empty(), "{} differ:\n{}", differ.len(), differ.join("\n"));
}

#[test]
fn every_step_that_differs_from_python_is_listed() {
    let listed = app_only::DIFFERENT_ANSWERS.iter().chain(app_only::ERROR_CODES);
    let known: Vec<&str> = listed.map(|(code, _)| *code).collect();
    for sequence in sequences() {
        for step in sequence["steps"].as_array().unwrap() {
            if let Some(code) = step.get("differs").and_then(Value::as_str) {
                assert!(known.contains(&code), "{code}: {}", sequence["name"]);
            }
        }
    }
}

const NOW_TEXT: &str = "2026-01-01T00:00:00+00:00";

/// Python cannot export these (INTERNAL), so what the App writes is held to what it reads back: every version, with the
/// Each strategy's own text has a limit, of 200,000 characters; the file may hold many.
#[test]
fn a_file_of_many_strategies_may_be_longer_than_one_strategy() {
    let home = common::folder("import-long");
    let strategies: Vec<Value> = (0..400)
        .map(|n| json!({"name": format!("s{n}"), "note": "长".repeat(1_000), "strategy": {"max_weight": 0.5}}))
        .collect();
    let file = json!({"text": Value::from(strategies).to_string(), "file_name": "many.json"});
    let imported = call(&context(&home, fresh(NOW_TEXT)), "strategy_import", &file);
    assert_eq!(imported["strategies"].as_array().map(Vec::len), Some(400), "{imported}");
}

/// hash it was saved with.
#[test]
fn code_after_a_byte_order_mark_comes_back_from_an_export_with_its_history() {
    let home = home("marked-code", &BTreeMap::new());
    let context = context(&home, fresh(NOW_TEXT));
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
            NOW_TEXT.to_string()
        },
        ..fresh(NOW_TEXT)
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
    let counted = fresh(NOW_TEXT);
    let blocking = Fresh {
        // before the second version of the second strategy: a folder where its lock file is
        now: || {
            LOCKS.with_borrow(|lock| {
                if lock.exists() {
                    fs::remove_file(lock).unwrap();
                    fs::create_dir(lock).unwrap();
                }
            });
            NOW_TEXT.to_string()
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
    let again = call(&context(&home, fresh(NOW_TEXT)), "strategy_import", &body);
    assert_eq!(again["strategies"].as_array().map(Vec::len), Some(2), "{again}");
}

/// Linux takes the names Windows does not.
#[cfg(unix)]
#[test]
fn a_name_only_windows_refuses_is_written() {
    let home = home("odd-names", &BTreeMap::new());
    let context = context(&home, fresh(NOW_TEXT));
    call(&context, "strategy_save", &json!({"strategy": {}, "id": "s1"}));
    for name in ["a:b.json", "NUL.json", "a."] {
        let body = json!({"ids": ["s1"], "path": home.join(name)});
        let answer = call(&context, "strategy_export", &body);
        assert_eq!(answer["path"], json!(home.join(name)), "{answer}");
        assert_eq!(fs::read_to_string(home.join(name)).unwrap(), "{}\n");
    }
}

/// Windows writes a:b into a stream of a, and NUL nowhere. Alone, a:b.json is b.json on the drive A, which no machine
/// here has.
#[cfg(windows)]
#[test]
fn a_name_windows_does_not_keep_is_refused() {
    let home = home("bad-names", &BTreeMap::new());
    let context = context(&home, fresh(NOW_TEXT));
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
    let context = context(&home("largest", &BTreeMap::new()), fresh(NOW_TEXT));
    for (size, code) in [
        (2 * 1024 * 1024, "file_has_errors"),
        (2 * 1024 * 1024 + 1, "file_too_large"),
    ] {
        let body = json!({"text": " ".repeat(size), "file_name": "a.json"});
        let answer = call(&context, "strategy_import", &body);
        assert_eq!(common::detail(&answer).0, code, "{size}");
    }
}
