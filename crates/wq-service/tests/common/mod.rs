//! Folders the tests of the data-root operations make: fresh ones, files in them, and the App's data; and one
//! operation's answer.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use wq_service::{Context, call_body};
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
            days: 0,
            first: None,
            last: None,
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

/// Every file under home, each path from it with its bytes.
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
            let name: Vec<&str> = parts.map(|part| part.as_os_str().to_str().unwrap()).collect();
            found.insert(name.join("/"), fs::read(&path).unwrap());
        }
    }
    found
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
