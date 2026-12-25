//! Folders the tests of the data-root operations make: fresh ones, files in them, and the App's data; and one
//! operation's answer.

#![allow(dead_code)]

pub mod market;

use std::collections::BTreeMap;
use std::fs;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};

use serde_json::Value;
use wq_core::record::{Frames, Tables};
use wq_service::json::JsonValue;
use wq_service::{Context, app_only, call_body};
use wq_store::version::{CalendarInfo, FileEntry, Manifest, Reason, VERSION_FORMAT, VersionDoc};

/// A fresh folder for one test, not made yet.
pub fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("wq-service-{name}"));
    let _ = fs::remove_dir_all(&dir);
    dir
}

pub fn write(path: &Path, bytes: &[u8]) -> u64 {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
    bytes.len() as u64
}

/// The App's data in dir: a manifest, version 1 listing files, and those of them written (b"data" each); the bytes
/// written.
pub fn app_data(dir: &Path, listed: &[&str], written: &[&str]) -> u64 {
    let entry = |path: &str| FileEntry {
        path: path.to_string(),
        sha256: String::new(),
        bytes: 4,
        rows: None,
    };
    let version = VersionDoc {
        format: VERSION_FORMAT,
        id: 1,
        name: "20261213.1".into(),
        parent: None,
        created_at: "2026-12-13T00:00:00+00:00".into(),
        reason: Reason {
            code: "export".into(),
            params: Value::Null,
        },
        source: Value::Null,
        derived: Value::Null,
        scope: None,
        calendar: CalendarInfo {
            days: 1,
            first: Some("2026-12-11".into()),
            last: Some("2026-12-11".into()),
        },
        codes: 0,
        files: listed.iter().map(|path| (path.to_string(), entry(path))).collect(),
        grid: BTreeMap::new(),
    };
    let manifest = serde_json::to_vec(&Manifest::new(1, None)).unwrap();
    let mut total = write(&dir.join("manifest.json"), &manifest);
    total += write(&dir.join("versions/1.json"), &serde_json::to_vec(&version).unwrap());
    total + written.iter().map(|path| write(&dir.join(path), b"data")).sum::<u64>()
}

/// A copy of a home of the library fixture for one test, its files as old as the fixture's: Windows copies the time
/// along, other systems do not.
pub fn copy(home: &str, test: &str) -> PathBuf {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/library-fixtures/homes")
        .join(home);
    let target = folder(test);
    let mut todo = vec![PathBuf::new()];
    while let Some(folder) = todo.pop() {
        fs::create_dir_all(target.join(&folder)).unwrap();
        let entries = fs::read_dir(source.join(&folder))
            .unwrap_or_else(|e| panic!("{}: {e}; run uv run python -m tools.fixtures library", source.display()));
        for entry in entries {
            let entry = entry.unwrap();
            let path = folder.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                todo.push(path);
                continue;
            }
            let time = entry.metadata().unwrap().modified().unwrap();
            fs::copy(entry.path(), target.join(&path)).unwrap();
            let copied = fs::File::options().write(true).open(target.join(&path)).unwrap();
            copied.set_modified(time).unwrap();
        }
    }
    target
}

/// Every file under home, each path from it with its bytes; of a lock file, which Windows lets nobody read while it is
/// held, zeros of its size.
pub fn files(home: &Path) -> BTreeMap<String, Vec<u8>> {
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
            let parts: Vec<&str> = parts.map(|part| part.as_os_str().to_str().unwrap()).collect();
            let name = parts.join("/");
            let bytes = match is_lock(&name) {
                true => vec![0; fs::metadata(&path).unwrap().len() as usize],
                false => fs::read(&path).unwrap(),
            };
            found.insert(name, bytes);
        }
    }
    found
}

fn is_lock(name: &str) -> bool {
    let of_a_reader = name
        .strip_prefix("readers/")
        .and_then(|name| name.strip_suffix(".lock"));
    matches!(name, ".lock" | ".settings.lock") || of_a_reader.is_some_and(|id| id.parse::<u64>().is_ok())
}

/// A data file named as WeQuant names one: the days of some version.
pub const A_DATA_FILE: &str = "axis/calendar.0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef.bin";

/// An operation's answer without the fields whose value is the App's own (app_only::DIFFERENT_FIELDS), everything else as
/// it was written; settings_update and runs_pin answer as settings_show, whose problem_hints only the App has.
pub fn shared(operation: &str, answer: &str) -> String {
    let operation = match operation {
        "settings_update" | "runs_pin" => "settings_show",
        other => other,
    };
    let listed = app_only::DIFFERENT_FIELDS.iter().filter(|(o, ..)| *o == operation);
    let mut fields: Vec<&str> = listed.map(|(_, field, _)| *field).collect();
    if operation == "settings_show" {
        fields.push("problem_hints");
    }
    let answer = app_only::python_part(operation, answer);
    if fields.is_empty() {
        return answer;
    }
    let mut value = JsonValue::parse(&answer).unwrap();
    for field in fields {
        value.as_object_mut().unwrap().shift_remove(field);
    }
    value.to_json()
}

/// The changes of the runs in a copy of the demo home, one after another (tools/diff/run_fixtures.py, changes): each
/// request, the App's answer, and the one it must give, which is Python's or marked differs. And the copy after them,
/// with the text Python leaves in its settings.
pub fn changed(test: &str) -> (Vec<(Value, String, String)>, PathBuf, String) {
    let home = copy("demo", test);
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/library-fixtures/run-changes.json");
    let changes: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let text = |value: &Value| placed(value.as_str().unwrap(), &home, MAIN_SEPARATOR);
    let context = Context {
        home: Some(home.clone()),
        ..Context::default()
    };
    let steps = changes["steps"].as_array().unwrap().iter().map(|step| {
        let operation = step["operation"].as_str().unwrap();
        let (answer, _) = call_body(&context, operation, text(&step["body"]).as_bytes());
        (step.clone(), answer, text(&step["answer"]))
    });
    (
        steps.collect(),
        home.clone(),
        changes["settings"].as_str().unwrap().to_string(),
    )
}

/// text, JSON of a fixture, with home's path for each {home}, and separator for each `/` of the path that goes on from
/// it: the fixture writes `/` in the answers it makes itself. That path ends at a space, a quote or a colon; every other
/// `/` stays.
pub fn placed(text: &str, home: &Path, separator: char) -> String {
    let json = |text: &str| {
        let quoted = serde_json::to_string(text).unwrap();
        quoted[1..quoted.len() - 1].to_string()
    };
    let (home, separator) = (json(home.to_str().unwrap()), json(&separator.to_string()));
    let ends = |c: char| c.is_whitespace() || matches!(c, '"' | ':' | '：');
    let mut parts = text.split("{home}");
    let mut found = parts.next().unwrap().to_string();
    for part in parts {
        let (path, rest) = part.split_at(part.find(ends).unwrap_or(part.len()));
        found += &home;
        found += &path.replace('/', &separator);
        found += rest;
    }
    found
}

pub fn call(context: &Context, operation: &str, body: &Value) -> Value {
    let (answer, _) = call_body(context, operation, body.to_string().as_bytes());
    serde_json::from_str(&answer).unwrap()
}

/// What the user reads of the version in use whose file, its record or one of its data files, is broken.
pub fn broken_in_use(path: &str, gone: bool, another_can_be_used: bool) -> String {
    let what = match path.starts_with("versions/") {
        true => "记录",
        false => "数据文件",
    };
    let how = match gone {
        true => "不见了",
        false => "读不出来，或者不完整",
    };
    let way_out = match another_can_be_used {
        true => "可以在「数据」页退回到留着的另一版；有备份的话，也可以恢复这个文件",
        false => "请先从备份恢复这个文件；确定不要这些数据，就选一个空文件夹重新建库",
    };
    format!("正在使用的这一版的{what} {path} {how}：{way_out}")
}

/// The code, place and hint of a refusal's one detail.
pub fn detail(answer: &Value) -> (&str, &Value, &str) {
    let [detail] = &answer["detail"].as_array().unwrap()[..] else {
        panic!("one detail: {answer}");
    };
    assert_eq!(answer["complete"], Value::Bool(true), "{answer}");
    (
        detail["code"].as_str().unwrap(),
        &detail["loc"],
        detail["hint"].as_str().unwrap(),
    )
}

/// What then answers while no program can read the file: it may not or, on Windows, another one has it open.
pub fn while_closed<T>(file: &Path, then: impl FnOnce() -> T) -> T {
    #[cfg(unix)]
    let with_mode = |mode| fs::set_permissions(file, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
    #[cfg(unix)]
    with_mode(0o000);
    #[cfg(windows)]
    let _open = std::os::windows::fs::OpenOptionsExt::share_mode(fs::File::options().read(true), 0)
        .open(file)
        .unwrap();
    assert!(
        fs::read(file).is_err(),
        "permissions bind no root user: run the tests as another one"
    );
    let answer = then();
    #[cfg(unix)]
    with_mode(0o600);
    answer
}

/// Every table of a run.
pub fn frames(tables: Tables) -> Frames {
    Frames {
        ledger: tables.ledger().unwrap(),
        benchmark: tables.benchmark().unwrap(),
        picks: tables.picks().unwrap(),
        funnel: tables.funnel().unwrap(),
        verdicts: tables.verdicts().unwrap(),
        decisions: tables.decisions().unwrap(),
        anomalies: tables.anomalies().unwrap(),
        exits: tables.exits().unwrap(),
        dates: tables.dates,
        codes: tables.codes,
    }
}
