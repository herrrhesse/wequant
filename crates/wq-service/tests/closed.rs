//! Strategies the system does not let the App read, for a permission or as another program has a file open: they may be
//! whole, so nothing says they are missing or damaged, and nothing is written over them. Python fails on each of them
//! (INTERNAL, app_only::DIFFERENT_ANSWERS).

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{call, detail, files};
use serde_json::{Value, json};
use wq_service::Context;

/// A home with the strategies s1 (two versions as code, a name, notes) and s2.
fn home(name: &str) -> (PathBuf, Context) {
    let home = common::folder(name);
    fs::create_dir_all(&home).unwrap();
    let context = Context {
        home: Some(home.clone()),
        ..Context::default()
    };
    for weight in [0.25, 0.5] {
        let code = json!({"max_weight": weight}).to_string();
        let saved = json!({"code": code, "id": "s1", "name": "动量", "note": format!("最多 {weight}")});
        assert_eq!(call(&context, "strategy_save", &saved)["created"], json!(true));
    }
    call(&context, "strategy_save", &json!({"strategy": {}, "id": "s2"}));
    (home, context)
}

/// What each operation that names s1 answers, and where it says so.
fn requests() -> Vec<(&'static str, Value, Value)> {
    vec![
        ("strategy_save", json!({"code": "{}", "id": "s1"}), json!(["id"])),
        ("strategy_archive", json!({"id": "s1"}), json!(["id"])),
        ("strategy_export", json!({"ids": ["s2", "s1"]}), json!(["ids", 1])),
        ("strategy_show", json!({"id": "s1"}), json!(["id"])),
        ("strategy_versions", json!({"id": "s1"}), json!(["id"])),
        (
            "strategy_validate",
            json!({"saved": {"id": "s1"}}),
            json!(["saved", "id"]),
        ),
        (
            "strategy_summary",
            json!({"saved": {"id": "s1"}}),
            json!(["saved", "id"]),
        ),
    ]
}

/// s1 as the App shows it when all of it reads.
fn whole(context: &Context) {
    let shown = call(context, "strategy_show", &json!({"id": "s1"}));
    assert_eq!((&shown["name"], &shown["n"]), (&json!("动量"), &json!(2)), "{shown}");
    assert_eq!((&shown["note"], &shown["warnings"]), (&json!("最多 0.5"), &json!([])));
    let versions = call(context, "strategy_versions", &json!({"id": "s1"}));
    assert_eq!(versions.get("meta_unreadable"), None, "{versions}");
}

/// While s1's meta.json cannot be read for reason, each operation that shows s1 says so, in one text: its name is its
/// id, and its notes and whether it is archived are not known.
fn says_why(context: &Context, reason: &str) {
    let shown = call(context, "strategy_show", &json!({"id": "s1"}));
    assert_eq!((&shown["name"], &shown["n"]), (&json!("s1"), &json!(2)), "{shown}");
    let [warning] = shown["warnings"].as_array().unwrap().as_slice() else {
        panic!("one warning: {shown}");
    };
    assert_eq!(warning["code"], json!("meta_unreadable"));
    let labels = call(context, "labels", &json!({}));
    let mut texts = labels["warnings"].as_array().unwrap().iter();
    let text = texts.find(|row| row["code"] == warning["code"]).unwrap();
    let reads = text["template"]
        .as_str()
        .unwrap()
        .replace("{reason}", warning["params"]["reason"].as_str().unwrap());
    assert_eq!(
        reads,
        format!(
            "meta.json 现在读不了（{reason}）：名称先显示为编号，备注和归档状态看不到，保存时间取自版本文件。\
             这个文件本身可能没有问题，请检查它的权限，或者关掉正在使用它的程序"
        )
    );
    let listed = call(context, "strategy_list", &json!({}));
    let rows = listed["rows"].as_array().unwrap();
    assert_eq!(
        (&rows[0]["id"], &rows[0]["name"]),
        (&json!("s1"), &json!("s1")),
        "{listed}"
    );
    assert_eq!(&rows[0]["meta_unreadable"], warning);
    assert_eq!(rows[1].get("meta_unreadable"), None, "s2's reads: {listed}");
    let versions = call(context, "strategy_versions", &json!({"id": "s1"}));
    assert_eq!(&versions["meta_unreadable"], warning, "{versions}");
    assert_eq!(versions["rows"][0]["note"], json!(null));
}

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;

    /// A file or folder with other permissions, until it is dropped: a test that fails leaves none behind.
    struct Closed<'p>(&'p Path, u32);

    impl Closed<'_> {
        /// Refuses to go on where the permission changes nothing (for root): the test would check nothing.
        fn new(path: &Path, mode: u32) -> Closed<'_> {
            let before = fs::metadata(path).unwrap().permissions().mode();
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
            let closed = Closed(path, before);
            let refused = match (path.is_dir(), mode & 0o400 == 0) {
                (true, true) => fs::read_dir(path).is_err(),
                (true, false) => fs::write(path.join("probe"), "").is_err(),
                (false, _) => fs::read(path).is_err(),
            };
            assert!(refused, "permissions bind no root user: run the tests as another one");
            closed
        }
    }

    impl Drop for Closed<'_> {
        fn drop(&mut self) {
            fs::set_permissions(self.0, fs::Permissions::from_mode(self.1)).unwrap();
        }
    }

    /// Its versions are not known: a save that took the folder for an empty one would write over version 1.
    #[test]
    fn a_strategy_whose_folder_is_not_listed_is_refused_and_keeps_every_file() {
        let (home, context) = home("closed-folder");
        let folder = home.join("strategies/s1");
        let before = files(&home);
        let closed = Closed::new(&folder, 0o300);
        let hint = format!("没有权限打开 {}，请检查这个文件夹的权限", folder.display());
        for (operation, body, loc) in requests() {
            let answer = call(&context, operation, &body);
            assert_eq!(detail(&answer), ("no_access", &loc, hint.as_str()), "{operation}");
        }
        let listed = call(&context, "strategy_list", &json!({}));
        assert_eq!(listed["rows"].as_array().unwrap().len(), 1, "{listed}");
        assert_eq!(listed["rows"][0]["id"], json!("s2"));
        let s1 = json!([{"id": "s1", "name": "动量", "code": "no_access", "hint": hint}]);
        assert_eq!(listed["unreadable"], s1);
        drop(closed);
        assert_eq!(files(&home), before);
        whole(&context);
    }

    /// Inside a folder that may not be entered, the system does not even say what is a folder.
    #[test]
    fn a_strategy_in_a_library_that_cannot_be_entered_is_refused_as_a_folder() {
        let (home, context) = home("closed-to-enter");
        let library = home.join("strategies");
        let closed = Closed::new(&library, 0o000);
        let folder = library.join("s1");
        let hint = format!("没有权限打开 {}，请检查这个文件夹的权限", folder.display());
        for (operation, body, loc) in &requests()[3..] {
            let answer = call(&context, operation, body);
            assert_eq!(detail(&answer), ("no_access", loc, hint.as_str()), "{operation}");
        }
        drop(closed);
        whole(&context);
    }

    #[test]
    fn a_library_that_is_not_listed_is_no_empty_one() {
        let (home, context) = home("closed-library");
        let library = home.join("strategies");
        let before = files(&home);
        let closed = Closed::new(&library, 0o300);
        let hint = format!("没有权限打开 {}，请检查这个文件夹的权限", library.display());
        let file = json!({"text": r#"{"max_weight": 0.5}"#, "file_name": "a.json"});
        for (operation, body) in [("strategy_list", json!({})), ("strategy_import", file.clone())] {
            let answer = call(&context, operation, &body);
            assert_eq!(detail(&answer), ("no_access", &json!([]), hint.as_str()), "{operation}");
        }
        // these only add to their answer from the library
        let code = json!({"code": r#"{"max_weight": 0.5}"#, "trial": false});
        for (operation, body) in [
            ("strategy_validate", json!({"strategy": {"max_weight": 0.5}})),
            ("strategy_code_check", code),
        ] {
            assert_eq!(call(&context, operation, &body)["saved_as"], json!([]), "{operation}");
        }
        let preview = call(&context, "strategy_import_preview", &file);
        assert_eq!(preview["items"][0]["saved_as"], json!([]), "{preview}");
        whole(&context);
        // a new strategy needs no list
        let saved = call(&context, "strategy_save", &json!({"strategy": {}, "name": "新"}));
        assert_eq!(saved["n"], json!(1), "{saved}");
        drop(closed);
        let mut after = files(&home);
        after.retain(|name, _| !name.starts_with(&format!("strategies/{}/", saved["id"].as_str().unwrap())));
        assert_eq!(after, before);
    }

    /// Its names and notes may be whole: it is neither rebuilt nor called damaged.
    #[test]
    fn a_meta_json_that_cannot_be_read_is_never_replaced() {
        let (home, context) = home("closed-meta");
        let meta = home.join("strategies/s1/meta.json");
        let before = files(&home);
        let closed = Closed::new(&meta, 0o000);
        let hint = format!("没有权限打开 {}，请检查这个文件的权限", meta.display());
        let (writes, reads) = (&requests()[..3], &requests()[3..]);
        for (operation, body, loc) in writes {
            let answer = call(&context, operation, body);
            assert_eq!(detail(&answer), ("no_access", loc, hint.as_str()), "{operation}");
        }
        for (operation, body, _) in reads {
            let answer = call(&context, operation, body);
            assert_eq!(answer.get("exit"), None, "{operation}: {answer}");
        }
        says_why(&context, "没有权限");
        drop(closed);
        assert_eq!(files(&home), before);
        whole(&context);
    }

    /// Its version files are gone, not its name and notes.
    #[test]
    fn a_meta_json_left_alone_that_cannot_be_read_is_not_replaced() {
        let (home, context) = home("closed-meta-alone");
        let folder = home.join("strategies/s1");
        for name in ["1.json", "1.code.json", "2.json", "2.code.json"] {
            fs::remove_file(folder.join(name)).unwrap();
        }
        let before = files(&home);
        let meta = folder.join("meta.json");
        let closed = Closed::new(&meta, 0o000);
        let answer = call(&context, "strategy_save", &requests()[0].1);
        let hint = format!("没有权限打开 {}，请检查这个文件的权限", meta.display());
        assert_eq!(detail(&answer), ("no_access", &json!(["id"]), hint.as_str()));
        drop(closed);
        assert_eq!(files(&home), before);
    }

    /// A link that leads to itself: no permission is missing, the system gives another reason.
    #[test]
    fn what_the_system_cannot_read_is_refused_with_its_reason() {
        let (home, context) = home("broken-disk");
        let folder = home.join("strategies/s1");
        fs::remove_dir_all(&folder).unwrap();
        symlink(&folder, &folder).unwrap();
        let reason = fs::read_dir(&folder).unwrap_err();
        let hint = format!("读不出 {}（{reason}），请检查它所在的磁盘", folder.display());
        for (operation, body, loc) in requests() {
            let answer = call(&context, operation, &body);
            assert_eq!(detail(&answer), ("hash_mismatch", &loc, hint.as_str()), "{operation}");
        }
        let listed = call(&context, "strategy_list", &json!({}));
        assert_eq!(listed["unreadable"][0]["hint"], json!(hint), "{listed}");
    }

    /// A folder that takes files but is not listed cannot be fsynced either: the file has its name all the same.
    #[test]
    fn an_export_into_a_folder_that_is_not_listed_is_written() {
        let (home, context) = home("closed-target");
        let target = home.join("target");
        fs::create_dir(&target).unwrap();
        let path = target.join("x.json");
        let body = json!({"ids": ["s1"], "path": path});
        let closed = Closed::new(&target, 0o300);
        let exported = call(&context, "strategy_export", &body);
        drop(closed);
        assert_eq!(exported["path"], json!(path), "{exported}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "{\"max_weight\":0.5}\n");
        assert_eq!(fs::read_dir(&target).unwrap().count(), 1, "no temporary file is left");
    }

    /// Refused by name, nothing changed and no temporary file left.
    #[test]
    fn a_folder_the_user_may_not_write_to_is_refused() {
        let (home, context) = home("read-only");
        let (folder, target) = (home.join("strategies/s1"), home.join("target"));
        fs::create_dir(&target).unwrap();
        fs::write(target.join("x.json"), "old").unwrap();
        let before = files(&home);
        let closed = [Closed::new(&folder, 0o500), Closed::new(&target, 0o500)];
        let refused = |path: &Path| format!("没有权限写入 {}，请检查这个文件夹的权限", path.display());

        let path = target.join("x.json");
        let exported = call(&context, "strategy_export", &json!({"ids": ["s1"], "path": path}));
        assert_eq!(
            detail(&exported),
            ("no_access", &json!(["path"]), refused(&path).as_str())
        );

        let saved = call(&context, "strategy_save", &json!({"code": "{}", "id": "s1"}));
        let hint = refused(&folder.join("3.code.json"));
        assert_eq!(detail(&saved), ("no_access", &json!([]), hint.as_str()));

        drop(closed);
        assert_eq!(files(&home), before);
    }
}

#[cfg(windows)]
mod windows {
    use std::fs::File;
    use std::os::windows::fs::OpenOptionsExt;

    use super::*;

    const SHARE_READ_AND_WRITE: u32 = 3;

    /// path open as another program has it that shares it so (0: with none).
    fn open(path: &Path, share: u32) -> File {
        File::options().read(true).share_mode(share).open(path).unwrap()
    }

    #[test]
    fn a_meta_json_another_program_has_open_is_never_replaced() {
        let (home, context) = home("open-meta");
        let meta = home.join("strategies").join("s1").join("meta.json");
        let before = files(&home);

        let held = open(&meta, 0);
        let hint = format!("{} 正被别的程序打开，关掉那个程序后再试", meta.display());
        for (operation, body, loc) in &requests()[..3] {
            let answer = call(&context, operation, body);
            assert_eq!(answer["name"], json!("LOCKED"), "{answer}");
            assert_eq!(detail(&answer), ("file_in_use", loc, hint.as_str()), "{operation}");
        }
        says_why(&context, "正被别的程序打开");
        drop(held);
        assert_eq!(files(&home), before);

        // it may be read, but not replaced: the version's files were put and go again
        let held = open(&meta, SHARE_READ_AND_WRITE);
        let saved = call(&context, "strategy_save", &requests()[0].1);
        assert_eq!(
            (&saved["name"], &saved["exit"]),
            (&json!("LOCKED"), &json!(5)),
            "{saved}"
        );
        drop(held);
        assert_eq!(files(&home), before);
        whole(&context);
    }

    /// A program that lets go of it within the tries is waited for.
    #[test]
    fn a_meta_json_open_for_a_moment_is_waited_for() {
        let (home, context) = home("open-moment");
        let held = open(&home.join("strategies").join("s1").join("meta.json"), 0);
        let closing = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            drop(held);
        });
        whole(&context);
        closing.join().unwrap();
    }
}
