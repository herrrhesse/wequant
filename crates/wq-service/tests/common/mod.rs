//! Folders the tests of the data-root operations make: fresh ones, files in them, and the App's data.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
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
