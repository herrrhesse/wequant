//! Folders the tests of the data-root operations make: fresh ones, files in them, and the App's data; and one
//! operation's answer.

#![allow(dead_code)]

#[path = "../../../wq-core/tests/common/home.rs"]
#[allow(dead_code)]
pub mod home;
pub mod homes;
pub mod market;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use wq_core::record::{Frames, Tables};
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

pub fn call(context: &Context, operation: &str, body: &Value) -> Value {
    let (answer, _) = call_body(context, operation, body.to_string().as_bytes());
    serde_json::from_str(&answer).unwrap()
}

/// Stops the jobs of a test that ends, as closing WeQuant does. One that a failed test left would wait up to 12 hours
/// for its server, which is gone, and hold the one login of the process, which the file's other tests wait for.
pub fn stop_jobs(context: &Context) {
    if let Some(jobs) = &context.jobs {
        jobs.stop_all();
    }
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

/// What the user reads where only manifest.json of the data in use is lost, in words how.
pub fn manifest_lost(how: &str) -> String {
    format!(
        "manifest.json {how}，打不开数据：有备份的话，请先恢复 manifest.json；没有备份，可以在「数据」页根据留着的数据版本重建它"
    )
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
        picks: tables.picks(|_, _| true).unwrap(),
        funnel: tables.funnel().unwrap(),
        verdicts: tables.verdicts().unwrap(),
        decisions: tables.decisions(|_, _| true).unwrap(),
        anomalies: tables.anomalies().unwrap(),
        exits: tables.exits(|_, _| true).unwrap(),
        market: tables.market().unwrap(),
        dates: tables.dates,
        codes: tables.codes,
    }
}
