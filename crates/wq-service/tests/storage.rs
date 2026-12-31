//! settings_show | _update and storage_usage | _cleanup: what a clean-up deletes and what it never touches, when it is
//! refused, and who may write at the same time. What survives a clean-up cut short is in wq-store's tests.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::{broken_in_use, call, detail, files, homes, manifest_lost, write};
use serde_json::{Value, json};
use wq_service::Context;
use wq_store::WriteLock;

fn context(home: &Path) -> Context {
    Context {
        home: Some(home.to_path_buf()),
        ..Context::default()
    }
}

fn edit(path: &Path, change: impl FnOnce(&mut Value)) {
    let mut found = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    change(&mut found);
    fs::write(path, found.to_string()).unwrap();
}

/// Data the user, another program or WeQuant itself keeps in a data root, none of it a clean-up's.
const KEPT: [&str; 23] = [
    "strategies/s1/meta.json",
    "strategies/s1/1.json",
    "pools/p-00000001.json",
    "overrides/delisting.toml",
    "settings.json",
    "settings.damaged-1.json",
    "trading_days.json",
    "raw/baostock/bars/2024.parquet",
    "cache/panel/1.bin",
    "runs/0123456789abcdef/meta.json",
    "tables/bars/2024.parquet",
    "manifests/manifest.v1.json",
    "reports/我的报告.md",
    "备份/versions/2.json",
    "axis/calendar.bin",
    "axis/calendar.0123.bin",
    "grid/close/notes.txt",
    "meta/securities.json",
    "issues/list.jsonl",
    "versions/2.json.bak",
    "versions/02.json",
    "tmp/photo.jpg",
    "tmp/123-0.tmp",
];
/// What a clean-up removes beside version 2's own files: a half-written file, a check record, reader files.
const LEFT_BEHIND: [&str; 5] = [
    "tmp/123-0-456.tmp",
    "tmp/123-py-0a1b.tmp",
    "checks/2.json",
    "readers/2.lock",
    "readers/1.lock",
];

/// A data root of version 3 in use and version 2 before it; version 1 went when 3 came. Nothing has locked it yet.
fn three(test: &str) -> PathBuf {
    let home = homes::versions(test, 3);
    fs::remove_file(home.join(".lock")).unwrap();
    home
}

/// A data root of version 3 and a version 2 no role keeps any more, with every kind of file beside them.
fn littered(test: &str) -> PathBuf {
    let home = three(test);
    edit(&home.join("manifest.json"), |manifest| {
        manifest["previous"] = Value::Null
    });
    for name in KEPT {
        write(&home.join(name), format!("{name}: mine").as_bytes());
    }
    for name in LEFT_BEHIND {
        write(&home.join(name), b"");
    }
    write(
        &home.join("settings.json"),
        br#"{"keep_versions": 9, "pinned_versions": [2]}"#,
    );
    write(&home.join("readers/3.lock"), b""); // opening the version makes it
    home
}

fn sum(files: &BTreeMap<String, Vec<u8>>) -> i64 {
    files.values().map(|bytes| bytes.len() as i64).sum()
}

/// The data files of version id.
fn of_version(home: &Path, id: u64) -> Vec<String> {
    let doc = wq_store::read_version(home, id).unwrap();
    doc.all_files().iter().map(|file| file.0.to_string()).collect()
}

#[test]
fn a_clean_up_removes_what_no_version_needs_and_nothing_else() {
    let home = littered("storage-clean");
    let context = context(&home);
    let before = files(&home);
    let needed = of_version(&home, 3);
    let mut going: Vec<String> = of_version(&home, 2)
        .into_iter()
        .filter(|file| !needed.contains(file))
        .collect();
    going.extend(LEFT_BEHIND.map(String::from));
    going.push("versions/2.json".to_string());
    let (going, staying): (BTreeMap<_, _>, BTreeMap<_, _>) =
        before.clone().into_iter().partition(|(name, _)| going.contains(name));
    let current: i64 = needed.iter().map(|name| before[name].len() as i64).sum();
    assert!(going.len() > LEFT_BEHIND.len() + 1, "version 2 has files of its own");

    let used = json!({
        "current": current, "versions": 0, "cache": 0, "runs": 0, "runs_limit": 2_i64 << 30, "keep_versions": null,
        "free_versions": sum(&going), "free_cache": 0, "free_runs": 0, "free": sum(&going),
    });
    let mut usage = call(&context, "storage_usage", &json!({}));
    let folder = usage.as_object_mut().unwrap().remove("folder");
    let passes = |name: &str| name.starts_with("readers/") || LEFT_BEHIND[..2].contains(&name);
    let goes_along: Vec<_> = before.iter().filter(|(name, _)| !passes(name)).collect();
    let bytes: usize = goes_along.iter().map(|(_, bytes)| bytes.len()).sum();
    assert_eq!(folder, Some(json!({"files": goes_along.len(), "bytes": bytes})));
    assert_eq!(usage, used);
    let nothing = json!({"before": used, "after": used, "files_removed": 0, "runs_removed": [], "panels_removed": 0});
    assert_eq!(call(&context, "storage_cleanup", &json!({"dry_run": true})), nothing);
    assert_eq!(files(&home), before, "neither writes anything");
    let mut listed = wq_store::removable(&home).unwrap();
    listed.sort();
    assert_eq!(listed, going.keys().cloned().collect::<Vec<_>>());

    let done = call(&context, "storage_cleanup", &json!({}));
    let mut after = files(&home);
    after.remove(".lock").expect("the lock of the data");
    assert_eq!(after, staying);
    assert_eq!((&done["before"], &done["files_removed"]), (&used, &json!(going.len())));
    let mut free_no_more = used.clone();
    free_no_more["free_versions"] = json!(0);
    free_no_more["free"] = json!(0);
    assert_eq!(done["after"], free_no_more);
    assert_eq!(call(&context, "storage_cleanup", &json!({}))["files_removed"], json!(0));
    assert_eq!(call(&context, "data_status", &json!({}))["data_version"], json!(3));
}

/// The previous version stays whatever number of versions the settings of the Python version say.
#[test]
fn the_versions_the_roles_keep_stay_whatever_the_settings_say() {
    let home = three("storage-roles");
    write(&home.join("settings.json"), br#"{"keep_versions": 1}"#);
    let before = files(&home);
    let done = call(&context(&home), "storage_cleanup", &json!({}));
    assert_eq!(done["files_removed"], json!(0), "{done}");
    assert!(done["before"]["versions"].as_i64().unwrap() > 0);
    let mut after = files(&home);
    after.remove(".lock");
    assert_eq!(after, before);
}

/// No lock file either: the folder may be another program's.
#[test]
fn a_folder_without_data_stays_as_it_is() {
    for (test, exists) in [("storage-empty", true), ("storage-missing", false)] {
        let home = common::folder(test);
        if exists {
            write(&home.join("photo.jpg"), b"mine");
        }
        for body in [json!({}), json!({"dry_run": true})] {
            let done = call(&context(&home), "storage_cleanup", &body);
            assert_eq!(
                (&done["files_removed"], &done["after"]["current"]),
                (&json!(0), &json!(0))
            );
        }
        assert_eq!(home.exists(), exists);
        if exists {
            assert_eq!(files(&home).len(), 1);
        }
    }
}

/// Both a preview and a clean-up are refused, nothing deleted; hint is what the user reads.
fn refuses(home: &Path, name: &str, code: &str, hint: &str) {
    let before = files(home);
    for body in [json!({"dry_run": true}), json!({})] {
        let answer = call(&context(home), "storage_cleanup", &body);
        assert_eq!(answer["name"], json!(name), "{answer}");
        assert_eq!(detail(&answer), (code, &json!([]), hint), "{body}");
        let mut after = files(home);
        let is_lock = |name: &str| name == ".lock" || name.starts_with("readers/");
        after.retain(|name, _| before.contains_key(name) || !is_lock(name));
        assert_eq!(after, before, "{body}");
    }
}

/// Without its record nothing tells which files a version needs. The settings are another matter.
#[test]
fn an_older_version_that_does_not_read_stops_the_clean_up_and_is_named() {
    for lost in [true, false] {
        let home = three(&format!("storage-old-unread-{lost}"));
        write(&home.join("tmp/123-0-456.tmp"), b"x");
        let record = home.join("versions/2.json");
        match lost {
            true => fs::remove_file(&record).unwrap(),
            false => fs::write(&record, b"{").unwrap(),
        }
        let hint =
            |undone: &str| format!("数据版本 2 的记录读不出来，算不出哪些文件还要用，所以{undone}；当前数据照常能用");
        refuses(&home, "USAGE", "data_root_incomplete", &hint("没有清理"));
        let answer = call(&context(&home), "storage_usage", &json!({}));
        assert_eq!(
            detail(&answer),
            ("data_root_incomplete", &json!([]), hint("没有统计").as_str())
        );
        let set = call(&context(&home), "settings_update", &json!({"runs_limit_gb": 3}));
        assert_eq!(set["runs_limit_gb"], json!(3.0));
    }
}

/// It would be no comfort then that the current data still works.
#[test]
fn a_current_version_that_does_not_read_is_what_is_said_whatever_else_does_not() {
    for (broken, test, hint) in [
        (
            &["versions/3.json"][..],
            "one",
            broken_in_use("versions/3.json", false, true),
        ),
        (
            &["versions/2.json", "versions/3.json"],
            "two",
            broken_in_use("versions/3.json", false, false),
        ),
        (&["manifest.json"], "manifest", manifest_lost("坏了")),
    ] {
        let home = three(&format!("storage-current-unread-{test}"));
        for name in broken {
            fs::write(home.join(name), b"{").unwrap();
        }
        refuses(&home, "USAGE", "data_root_incomplete", &hint);
        let answer = call(&context(&home), "storage_usage", &json!({}));
        assert_eq!(detail(&answer), ("data_root_incomplete", &json!([]), hint.as_str()));
    }
}

/// A data file gone, or a folder of its name, and a folder in the place of manifest.json: whoever repairs the data may
/// need what a clean-up would remove.
#[test]
fn a_file_missing_from_a_version_that_stays_stops_the_clean_up() {
    let only = |home: &Path, id: u64, other: u64| {
        let others = of_version(home, other);
        let mut files = of_version(home, id).into_iter().filter(|rel| !others.contains(rel));
        files.next().unwrap()
    };
    for (id, folder) in [(3, false), (3, true), (2, false), (2, true)] {
        let home = three(&format!("storage-lost-{id}-{folder}"));
        write(&home.join("tmp/123-0-456.tmp"), b"x");
        let lost = only(&home, id, 5 - id);
        let path = home.join(&lost);
        fs::remove_file(&path).unwrap();
        if folder {
            write(&path.join("mine.txt"), b"x");
        }
        let hint = match id {
            3 => broken_in_use(&lost, !folder, true),
            _ => format!(
                "一个旧的数据版本缺了文件 {}，所以没有清理；当前数据照常能用",
                path.display()
            ),
        };
        refuses(&home, "USAGE", "data_root_incomplete", &hint);
    }
    let home = three("storage-manifest-folder");
    write(&home.join("tmp/123-0-456.tmp"), b"x");
    fs::remove_file(home.join("manifest.json")).unwrap();
    write(&home.join("manifest.json/mine.txt"), b"x");
    refuses(&home, "USAGE", "data_root_incomplete", &manifest_lost("不见了"));
}

/// Nor does anything tell which files are needed without any version: all of them would go. While a first build is at
/// work, its version is still to come.
#[test]
fn data_files_without_any_version_are_never_cleaned_up() {
    let home = three("storage-no-records");
    fs::remove_file(home.join("manifest.json")).unwrap();
    fs::remove_dir_all(home.join("versions")).unwrap();
    write(&home.join("tmp/123-0-456.tmp"), b"x");
    let hint = "这里有数据文件，但没有版本记录，看不出哪些还要用，所以没有清理：请先从备份恢复 manifest.json 和 versions 文件夹";
    refuses(&home, "USAGE", "data_root_incomplete", hint);
    let usage = call(&context(&home), "storage_usage", &json!({}));
    for key in ["current", "versions", "free_versions", "free"] {
        assert_eq!(usage[key], json!(0), "{key}: {usage}");
    }
    let _lock = WriteLock::acquire(&home, Duration::ZERO).unwrap();
    let hint = "正在更新数据，等它结束后再清理；没有删除任何文件";
    refuses(&home, "LOCKED", "store_busy", hint);
}

/// The answer is the same whether there would have been something to remove.
#[test]
fn a_clean_up_with_nothing_to_remove_is_refused_too_while_the_data_is_being_written() {
    let home = three("storage-busy-clean");
    let _lock = WriteLock::acquire(&home, Duration::ZERO).unwrap();
    let answer = call(&context(&home), "storage_cleanup", &json!({}));
    assert_eq!(detail(&answer).0, "store_busy", "{answer}");
}

/// An update may run for minutes: the clean-up answers at once, and settings are saved meanwhile.
#[test]
fn while_the_data_is_being_written_nothing_is_cleaned_up_and_settings_are_saved() {
    let home = littered("storage-busy");
    let lock = WriteLock::acquire(&home, Duration::ZERO).unwrap();
    let before = files(&home);
    let started = Instant::now();
    let answer = call(&context(&home), "storage_cleanup", &json!({}));
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(answer["name"], json!("LOCKED"));
    let hint = "正在更新数据，等它结束后再清理；没有删除任何文件";
    assert_eq!(detail(&answer), ("store_busy", &json!([]), hint));
    assert_eq!(files(&home), before);
    assert_eq!(
        call(&context(&home), "storage_cleanup", &json!({"dry_run": true}))["files_removed"],
        json!(0)
    );
    let set = call(&context(&home), "settings_update", &json!({"runs_limit_gb": 3}));
    assert_eq!(set["runs_limit_gb"], json!(3.0));
    drop(lock);
    assert!(
        call(&context(&home), "storage_cleanup", &json!({}))["files_removed"]
            .as_i64()
            .unwrap()
            > 0
    );
}

/// The lock another program changing the settings holds: Python's too (wequant/data/store.py exclusive).
#[cfg(unix)]
fn hold(home: &Path) -> fs::File {
    let file = fs::File::create(home.join(".settings.lock")).unwrap();
    file.lock().unwrap();
    file
}

#[cfg(unix)] // Windows locks one byte past the text, as Python does (tests/lock.rs)
#[test]
fn settings_being_saved_elsewhere_are_waited_for_a_little_then_refused() {
    let home = common::folder("storage-settings-busy");
    write(&home.join("settings.json"), br#"{"runs_limit_gb": 5}"#);
    let ask = || call(&context(&home), "settings_update", &json!({"runs_limit_gb": 3}));

    let held = hold(&home);
    let started = Instant::now();
    let answer = ask();
    let waited = started.elapsed();
    assert!(
        (Duration::from_secs(1)..Duration::from_secs(3)).contains(&waited),
        "{waited:?}"
    );
    assert_eq!(answer["name"], json!("LOCKED"));
    let hint = "另一个程序正在保存设置，请再试一次；设置没有改动";
    assert_eq!(detail(&answer), ("store_busy", &json!([]), hint));
    assert_eq!(
        fs::read(home.join("settings.json")).unwrap(),
        br#"{"runs_limit_gb": 5}"#
    );

    let soon = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        drop(held);
    });
    assert_eq!(ask()["runs_limit_gb"], json!(3.0));
    soon.join().unwrap();
}

/// Kept in the file as they are, and used by nothing here.
#[test]
fn the_settings_only_python_uses_are_null_or_empty() {
    let home = common::folder("storage-null");
    let settings = br#"{"runs_limit_gb": 0.5, "pinned_runs": ["0123456789abcdef"], "colour": "red", "keep_versions": 7,
        "version_in_use": 2, "pinned_versions": [1, 2]}"#;
    write(&home.join("settings.json"), settings);
    let expected = |limit: f64| {
        json!({
            "runs_limit_gb": limit, "keep_versions": null, "version_in_use": null, "pinned_versions": [],
            "pinned_runs": ["0123456789abcdef"], "auto_update": false,
            "problems": ["colour is not a setting; it is ignored"],
            "problem_hints": ["settings.json 里的“colour”不是设置项，没有用到；保存设置时会原样留着"],
        })
    };
    assert_eq!(call(&context(&home), "settings_show", &json!({})), expected(0.5));
    assert_eq!(
        call(&context(&home), "settings_update", &json!({"runs_limit_gb": 4})),
        expected(4.0)
    );
}

/// One Chinese sentence for each problem, in their order; no field where there is none.
#[test]
fn every_problem_of_the_settings_is_said_in_chinese_too() {
    let small = "回测记录上限（runs_limit_gb）不是大于 0 的数，现在按 2 GB 算，也不清理回测记录：请重新设置上限";
    let large = "回测记录上限（runs_limit_gb）太大了，现在按 2 GB 算，也不清理回测记录：请重新设置上限";
    let pinned = "保留的回测记录（pinned_runs）写得不对，现在当作一个都没有保留，也不清理回测记录；原来写的内容还在 settings.json 里";
    let switch = "自动更新的开关（auto_update）写得不对，现在当作关着：要自动更新的话，请重新打开";
    let later = "settings.json 里的“later”不是设置项，没有用到；保存设置时会原样留着";
    let damaged = "settings.json 读不出来，现在每一项都按默认值，也不清理回测记录；下次保存设置时，原来的文件会改名保留，上限和保留的回测记录都要重新设置";
    let home = common::folder("storage-hints");
    for (text, expected) in [
        ("{}", &[][..]),
        (r#"{"runs_limit_gb": 0}"#, &[small]),
        (r#"{"runs_limit_gb": 1e999}"#, &[large]),
        (r#"{"auto_update": "yes"}"#, &[switch]),
        (
            r#"{"later": 1, "pinned_runs": 5, "keep_versions": 0, "runs_limit_gb": "3"}"#,
            &[later, pinned, small],
        ),
        ("{", &[damaged]),
        ("[]", &[damaged]),
    ] {
        write(&home.join("settings.json"), text.as_bytes());
        let answer = call(&context(&home), "settings_show", &json!({}));
        let hints = answer.get("problem_hints").cloned();
        assert_eq!(hints, (!expected.is_empty()).then(|| json!(expected)), "{text}");
        assert_eq!(answer["problems"].as_array().unwrap().len(), expected.len(), "{text}");
    }
}

#[test]
fn a_limit_of_more_bytes_than_64_bits_count_is_the_most_they_do() {
    let home = common::folder("storage-most");
    write(&home.join("settings.json"), br#"{"runs_limit_gb": 1e300}"#);
    assert_eq!(
        call(&context(&home), "storage_usage", &json!({}))["runs_limit"],
        json!(i64::MAX)
    );
}

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;

    #[test]
    fn data_behind_a_link_is_counted_and_never_cleaned_up() {
        for name in [
            "manifest.json",
            "versions",
            "checks",
            "readers",
            "tmp",
            "axis",
            "grid",
            "meta",
            "issues",
        ] {
            let home = littered(&format!("storage-link-{name}"));
            let whole = call(&context(&home), "storage_usage", &json!({}));
            let outside = common::folder(&format!("storage-outside-{name}"));
            fs::create_dir_all(&outside).unwrap();
            fs::rename(home.join(name), outside.join(name)).unwrap();
            symlink(outside.join(name), home.join(name)).unwrap();
            let behind = files(&outside);
            let hint = format!(
                "{} 是指向别处的链接，这样的数据文件夹只能读，不能清理，以免删掉别处的文件：请把链接换成它指向的文件或文件夹本身；没有删除任何文件",
                home.join(name).display()
            );
            refuses(&home, "USAGE", "outside_data_root", &hint);
            assert_eq!(files(&outside), behind, "{name}");
            let found = call(&context(&home), "storage_usage", &json!({}));
            assert_eq!(
                (&found["current"], &found["versions"]),
                (&whole["current"], &whole["versions"]),
                "{name}"
            );
            assert_eq!(
                (&found["free_versions"], &found["free"]),
                (&json!(0), &json!(0)),
                "{name}"
            );
        }
    }

    #[test]
    fn a_data_root_that_is_itself_a_link_is_cleaned_up() {
        let (home, at) = (littered("storage-root"), common::folder("storage-root-link"));
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        let _ = fs::remove_file(&at);
        symlink(&home, &at).unwrap();
        assert!(
            call(&context(&at), "storage_cleanup", &json!({}))["files_removed"]
                .as_i64()
                .unwrap()
                > 0
        );
        assert!(!home.join("versions/2.json").exists());
    }

    #[test]
    fn settings_the_user_may_not_read_are_refused_and_never_written_over() {
        let home = three("storage-closed");
        let path = home.join("settings.json");
        let before = br#"{"runs_limit_gb": 5}"#;
        write(&path, before);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read(&path).is_ok() {
            return; // root reads everything
        }
        let hint = format!("没有权限打开 {}，请检查这个文件的权限", path.display());
        for operation in ["settings_show", "settings_update", "storage_usage", "storage_cleanup"] {
            let answer = call(&context(&home), operation, &json!({}));
            assert_eq!(detail(&answer), ("no_access", &json!([]), hint.as_str()), "{operation}");
        }
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), before);
        assert!(!home.join(".settings.lock").exists() && !home.join(".lock").exists());
    }

    /// What cannot be looked through may hold files still needed.
    #[test]
    fn a_folder_or_reader_file_that_does_not_open_stops_the_clean_up_and_is_named() {
        for (name, hint) in [
            ("grid", "没有权限打开 {}，请检查这个文件夹的权限"),
            ("readers/2.lock", "没有权限打开 {}，请检查这个文件的权限"),
        ] {
            let home = littered(&format!("storage-unopened-{}", name.replace('/', "-")));
            let path = home.join(name);
            let before = files(&home);
            fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
            let closed = fs::read_dir(&path).is_err() && fs::read(&path).is_err();
            let answers = ["storage_usage", "storage_cleanup"].map(|o| call(&context(&home), o, &json!({})));
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            let hint = hint.replace("{}", &path.display().to_string());
            for answer in answers.iter().filter(|_| closed) {
                assert_eq!(detail(answer), ("no_access", &json!([]), hint.as_str()), "{name}");
                assert_eq!(files(&home), before, "{name}");
            }
        }
    }

    /// The damaged file could not be kept, so nothing is written over it.
    #[test]
    fn settings_whose_damaged_file_cannot_be_renamed_are_not_saved() {
        let home = common::folder("storage-not-renamed");
        write(&home.join("settings.json"), b"{");
        write(&home.join(".settings.lock"), b"");
        fs::set_permissions(&home, fs::Permissions::from_mode(0o555)).unwrap();
        let refused = fs::write(home.join("probe"), b"").is_err();
        let answer = call(&context(&home), "settings_update", &json!({"runs_limit_gb": 3}));
        fs::set_permissions(&home, fs::Permissions::from_mode(0o755)).unwrap();
        if refused {
            assert_eq!(detail(&answer).0, "no_access", "{answer}");
            assert_eq!(fs::read(home.join("settings.json")).unwrap(), b"{");
            assert_eq!(files(&home).len(), 2);
        }
    }
}
