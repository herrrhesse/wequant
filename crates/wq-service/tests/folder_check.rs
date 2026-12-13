//! folder_check (App only): the kind of a folder, why data_use_home would refuse it, its disk's free space and its
//! size, on folders made here; refused as data_use_home refuses: a file, a folder in the App's own, one it cannot read.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use wq_service::{Context, call_in};
use wq_store::version::{CalendarInfo, FileEntry, MANIFEST_FORMAT, Manifest, Reason, VERSION_FORMAT, VersionDoc};

/// A fresh folder for one test, not made yet.
fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("wq-folder-check-{name}"));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn check(path: &Path) -> Result<Value, Value> {
    check_in(&Context::default(), path)
}

fn check_in(context: &Context, path: &Path) -> Result<Value, Value> {
    call_in(context, "folder_check", json!({"path": path}))
}

fn write(path: &Path, bytes: &[u8]) -> u64 {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
    bytes.len() as u64
}

/// The App's data in dir: a manifest, version 1 listing files, and those of them written (b"data" each); the bytes
/// written.
fn app_data(dir: &Path, listed: &[&str], written: &[&str]) -> u64 {
    let entry = |path: &str| FileEntry {
        path: path.to_string(),
        sha256: String::new(),
        bytes: 4,
        rows: None,
    };
    let version = VersionDoc {
        format: VERSION_FORMAT,
        id: 1,
        parent: None,
        created_at: "2026-12-13T00:00:00+00:00".into(),
        reason: Reason {
            code: "export".into(),
            params: Value::Null,
        },
        source: Value::Null,
        derived: Value::Null,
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

/// A JSON file's "format" changed to format.
fn set_format(path: &Path, format: u64) {
    let mut doc: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    doc["format"] = json!(format);
    fs::write(path, serde_json::to_vec(&doc).unwrap()).unwrap();
}

fn why(answer: &Value) -> &str {
    answer["why"].as_str().unwrap()
}

#[test]
fn a_folder_not_made_yet_is_missing_with_its_disk_s_free_space() {
    let path = folder("missing").join("deeper");
    let answer = check(&path).unwrap();
    assert_eq!(answer["kind"], "missing");
    assert!(answer["free_bytes"].as_i64().is_some_and(|free| free > 0));
    assert_eq!(
        (&answer["why"], &answer["data_bytes"], &answer["has_dirs"]),
        (&Value::Null, &Value::Null, &json!(false))
    );
}

#[test]
fn an_empty_folder_is_empty() {
    let path = folder("empty");
    fs::create_dir_all(&path).unwrap();
    let answer = check(&path).unwrap();
    assert_eq!((&answer["kind"], &answer["why"]), (&json!("empty"), &Value::Null));
}

#[test]
fn a_folder_of_other_files_is_other_and_says_so() {
    let path = folder("other");
    write(&path.join("notes.txt"), b"x");
    fs::create_dir_all(path.join("photos")).unwrap();
    let answer = check(&path).unwrap();
    assert_eq!((&answer["kind"], &answer["has_dirs"]), (&json!("other"), &json!(true)));
    assert!(why(&answer).contains("别的文件"));
}

#[test]
fn the_python_version_s_data_current_or_kept_is_python_data() {
    let current = folder("python-current");
    write(
        &current.join("manifest.json"),
        br#"{"version": 1, "name": "20240102.1", "tables": {}}"#,
    );
    let kept = folder("python-kept");
    write(&kept.join("manifests/manifest.v1.json"), b"{}");
    for path in [current, kept] {
        let answer = check(&path).unwrap();
        assert_eq!(answer["kind"], "python_data", "{}", path.display());
        assert!(why(&answer).contains("Python 版"));
    }
}

#[test]
fn the_app_s_complete_data_is_app_data_with_the_bytes_of_its_files() {
    let path = folder("app");
    let bytes = app_data(
        &path,
        &["axis/calendar.bin", "issues.jsonl"],
        &["axis/calendar.bin", "issues.jsonl"],
    );
    let answer = check(&path).unwrap();
    assert_eq!((&answer["kind"], &answer["why"]), (&json!("app_data"), &Value::Null));
    assert_eq!(answer["data_bytes"], json!(bytes));
}

#[test]
fn files_of_the_current_version_not_there_make_it_incomplete_and_are_counted() {
    let path = folder("app-missing");
    app_data(&path, &["axis/calendar.bin", "issues.jsonl"], &["issues.jsonl"]);
    let answer = check(&path).unwrap();
    assert_eq!(
        (&answer["kind"], &answer["data_bytes"]),
        (&json!("incomplete"), &Value::Null)
    );
    assert!(why(&answer).contains("缺了 1 个文件"), "{}", why(&answer));
}

#[test]
fn data_of_another_format_is_incomplete_and_says_whether_it_is_older_or_newer() {
    let cases = [
        ("manifest.json", u64::from(MANIFEST_FORMAT) - 1, "格式旧了"),
        ("manifest.json", u64::from(MANIFEST_FORMAT) + 1, "请先更新桌面版"),
        ("versions/1.json", u64::from(VERSION_FORMAT) - 1, "格式旧了"),
        ("versions/1.json", u64::from(VERSION_FORMAT) + 1, "请先更新桌面版"),
    ];
    for (i, (file, format, words)) in cases.into_iter().enumerate() {
        let path = folder(&format!("app-format-{i}"));
        app_data(&path, &[], &[]);
        set_format(&path.join(file), format);
        let answer = check(&path).unwrap();
        assert_eq!(answer["kind"], "incomplete", "{file} of format {format}");
        assert!(
            why(&answer).contains(words),
            "{file} of format {format}: {}",
            why(&answer)
        );
    }
}

#[test]
fn a_manifest_that_cannot_be_read_makes_the_data_incomplete() {
    let path = folder("app-unreadable");
    write(&path.join("manifest.json"), b"not json");
    let answer = check(&path).unwrap();
    assert_eq!(answer["kind"], "incomplete");
    assert!(why(&answer).contains("读不出来"));
}

#[test]
fn the_path_is_written_as_a_data_root_is() {
    let path = folder("normalized");
    fs::create_dir_all(path.join("sub")).unwrap();
    let given = format!("{}/./sub/../", path.display());
    let answer = call_in(&Context::default(), "folder_check", json!({"path": given})).unwrap();
    assert_eq!(answer["path"], json!(path));
    let home = call_in(&Context::default(), "folder_check", json!({"path": "~"})).unwrap();
    assert_eq!(home["path"], json!(std::env::home_dir().unwrap()));
}

#[test]
fn a_file_is_refused_as_no_folder() {
    let path = folder("file");
    write(&path, b"x");
    let error = check(&path).unwrap_err();
    assert_eq!(
        (&error["name"], &error["detail"][0]["code"]),
        (&json!("NOT_FOUND"), &json!("no_directory"))
    );
}

#[test]
fn a_folder_in_the_app_s_own_is_refused_but_not_a_sibling_whose_name_starts_alike() {
    let root = folder("protected");
    let context = Context {
        protected_dirs: vec![root.join("io.x")],
        ..Context::default()
    };
    let error = check_in(&context, &root.join("io.x").join("data")).unwrap_err();
    assert_eq!(
        (&error["name"], &error["detail"][0]["code"]),
        (&json!("USAGE"), &json!("inside_app_folder"))
    );
    assert_eq!(check_in(&context, &root.join("io.x2")).unwrap()["kind"], "missing");
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_read_is_refused_as_no_access() {
    use std::os::unix::fs::PermissionsExt;
    let path = folder("locked");
    write(&path.join("a.txt"), b"x");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    let answer = check(&path);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    let error = answer.unwrap_err();
    assert_eq!(
        (&error["name"], &error["detail"][0]["code"]),
        (&json!("USAGE"), &json!("no_access"))
    );
}

#[cfg(unix)]
#[test]
fn the_size_does_not_follow_symbolic_links() {
    let path = folder("app-link");
    let bytes = app_data(&path, &[], &[]);
    let outside = folder("app-link-target");
    write(&outside.join("big.bin"), &[0; 4096]);
    std::os::unix::fs::symlink(&outside, path.join("elsewhere")).unwrap();
    assert_eq!(check(&path).unwrap()["data_bytes"], json!(bytes));
}
