//! What the App writes under <home>/strategies and where strategy_export writes: the sequences of requests in
//! tests/library-fixtures/writes.json (tools/diff/library_writes.py), each in a fresh home, get Python's answers and
//! leave Python's files, byte for byte; where a step differs from Python, its code is one
//! app_only::DIFFERENT_ANSWERS lists. And what a write that fails leaves behind.
//! The fixture is generated, not committed (D20): `uv run python -m tools.fixtures library`.

mod common;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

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

/// Every file under home, as listed gives them.
fn files(home: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut todo = vec![home.to_path_buf()];
    while let Some(dir) = todo.pop() {
        for item in fs::read_dir(&dir).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                todo.push(path);
                continue;
            }
            let parts = path.strip_prefix(home).unwrap().components();
            let name: Vec<&str> = parts.map(|part| part.as_os_str().to_str().unwrap()).collect();
            found.insert(name.join("/"), fs::read(&path).unwrap());
        }
    }
    found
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

/// text with the home's path for {home}, as JSON writes it.
fn placed(text: &Value, home: &Path) -> String {
    let path = serde_json::to_string(home.to_str().unwrap()).unwrap();
    text.as_str().unwrap().replace("{home}", path.trim_matches('"'))
}

#[test]
fn every_sequence_gets_its_answers_and_leaves_its_files() {
    let mut differ = Vec::new();
    for (k, sequence) in sequences().iter().enumerate() {
        let home = home(&format!("writes-{k}"), &listed(&sequence["before"]));
        let context = context(&home, fresh(sequence["now"].as_str().unwrap()));
        for step in sequence["steps"].as_array().unwrap() {
            let (operation, body) = (step["operation"].as_str().unwrap(), placed(&step["body"], &home));
            let answer = placed(&step["answer"], &home);
            let (rust, _) = call_body(&context, operation, body.as_bytes());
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
    let known: Vec<&str> = app_only::DIFFERENT_ANSWERS.iter().map(|(code, _)| *code).collect();
    for sequence in sequences() {
        for step in sequence["steps"].as_array().unwrap() {
            if let Some(code) = step.get("differs").and_then(Value::as_str) {
                assert!(known.contains(&code), "{code}: {}", sequence["name"]);
            }
        }
    }
}

const NOW_TEXT: &str = "2026-01-01T00:00:00+00:00";

fn call(context: &Context, operation: &str, body: &Value) -> Value {
    let (answer, _) = call_body(context, operation, body.to_string().as_bytes());
    serde_json::from_str(&answer).unwrap()
}

/// The code, place and hint of a refusal's one detail.
fn detail(answer: &Value) -> (&str, &Value, &str) {
    let [detail] = &answer["detail"].as_array().unwrap()[..] else {
        panic!("one detail: {answer}");
    };
    (
        detail["code"].as_str().unwrap(),
        &detail["loc"],
        detail["hint"].as_str().unwrap(),
    )
}

/// Python cannot export these (INTERNAL), so what the App writes is held to what it reads back: every version, with the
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

/// A folder the user may not write to: refused by name, nothing changed and no temporary file left.
#[cfg(unix)]
#[test]
fn a_folder_without_permission_is_refused() {
    use std::os::unix::fs::PermissionsExt;

    let home = home("no-access", &BTreeMap::new());
    let context = context(&home, fresh(NOW_TEXT));
    let allow = |path: &Path, mode: u32| fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    call(&context, "strategy_save", &json!({"strategy": {}, "id": "s1"}));
    let (strategy, target) = (home.join("strategies/s1"), home.join("locked"));
    fs::create_dir(&target).unwrap();
    fs::write(target.join("x.json"), "old").unwrap();
    let before = files(&home);
    allow(&strategy, 0o500);
    allow(&target, 0o500);

    let path = target.join("x.json");
    let export = json!({"ids": ["s1"], "path": path});
    let exported = call(&context, "strategy_export", &export);
    let hint = format!("没有权限写入 {}，请检查这个文件夹的权限", path.display());
    assert_eq!(detail(&exported), ("no_access", &json!(["path"]), hint.as_str()));

    let body = json!({"strategy": {"max_weight": 0.5}, "id": "s1"});
    let saved = call(&context, "strategy_save", &body);
    let hint = format!(
        "没有权限写入 {}，请检查这个文件夹的权限",
        strategy.join("2.json").display()
    );
    assert_eq!(detail(&saved), ("no_access", &json!([]), hint.as_str()));

    allow(&strategy, 0o700);
    allow(&target, 0o700);
    assert_eq!(files(&home), before);
}

/// Windows writes a:b into a stream of a, and NUL nowhere.
#[cfg(windows)]
#[test]
fn a_name_windows_does_not_keep_is_refused() {
    let home = home("bad-names", &BTreeMap::new());
    let context = context(&home, fresh(NOW_TEXT));
    call(&context, "strategy_save", &json!({"strategy": {}, "id": "s1"}));
    let before = files(&home);
    for name in ["a:b.json", "NUL.json", "com1", "a?.json", "a."] {
        let body = json!({"ids": ["s1"], "path": home.join(name)});
        let answer = call(&context, "strategy_export", &body);
        let (code, loc, _) = detail(&answer);
        assert_eq!((code, loc), ("bad_name", &json!(["path"])), "{name}");
    }
    assert_eq!(files(&home), before);
}
