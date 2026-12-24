//! data_use_home, setup_status and setup_save in the App: where the data root comes from, the setup's progress kept in
//! the App's settings file, and a folder taken or refused exactly as folder_check said beforehand (one test per kind).

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{A_DATA_FILE, app_data, folder, write};
use serde_json::{Value, json};
use wq_service::{Context, call_in};

/// The App's context in base: the default data root base/default, the settings file base/settings.json.
fn app(base: &Path) -> Context {
    Context {
        default_home: Some(base.join("default")),
        settings: Some(base.join("settings.json")),
        ..Context::default()
    }
}

fn call(context: &Context, name: &str, request: Value) -> Result<Value, Value> {
    call_in(context, name, request)
}

fn status(context: &Context) -> Value {
    call(context, "setup_status", json!({})).unwrap()
}

fn kind(context: &Context, path: &Path) -> Value {
    call(context, "folder_check", json!({"path": path})).unwrap()
}

fn use_home(context: &Context, path: &Path, empty_ok: bool) -> Result<Value, Value> {
    call(context, "data_use_home", json!({"path": path, "empty_ok": empty_ok}))
}

fn code(error: &Value) -> &str {
    error["detail"][0]["code"].as_str().unwrap()
}

#[test]
fn with_nothing_chosen_the_default_folder_is_used_and_needs_the_setup() {
    let base = folder("homes-default");
    let found = status(&app(&base));
    assert_eq!(found["home"], json!(base.join("default")));
    assert_eq!(found["home_source"], "default");
    assert_eq!(
        (&found["has_data"], &found["needs_setup"]),
        (&json!(false), &json!(true))
    );
    assert!(found["setup"].as_object().unwrap().values().all(Value::is_null));
}

#[test]
fn the_caller_s_folder_comes_first_and_says_where_it_came_from() {
    let base = folder("homes-source");
    let named = base.join("named");
    let argument = Context {
        home: Some(named.clone()),
        ..app(&base)
    };
    let environment = Context {
        home_from_environment: true,
        ..argument.clone()
    };
    assert_eq!(status(&argument)["home_source"], "argument");
    assert_eq!(status(&environment)["home_source"], "environment");
    write(
        &base.join("settings.json"),
        json!({"home": named}).to_string().as_bytes(),
    );
    assert_eq!(status(&argument)["home_source"], "config");
    assert_eq!(status(&app(&base))["home"], json!(named));
}

#[test]
fn settings_that_do_not_read_are_none() {
    let base = folder("homes-unreadable");
    write(&base.join("settings.json"), b"{not json");
    let found = status(&app(&base));
    assert_eq!(found["home_source"], "default");
    assert!(found["setup"].as_object().unwrap().values().all(Value::is_null));
}

#[test]
fn a_save_replaces_the_fields_given_keeps_the_rest_and_stamps_the_time() {
    let base = folder("homes-save");
    let context = app(&base);
    call(
        &context,
        "setup_save",
        json!({"step": "source", "years": 3, "backfill": true}),
    )
    .unwrap();
    let saved = call(&context, "setup_save", json!({"step": "build", "backfill": null})).unwrap()["setup"].clone();
    assert_eq!(
        (&saved["step"], &saved["years"], &saved["backfill"]),
        (&json!("build"), &json!(3), &Value::Null)
    );
    let stamp = saved["updated_at"].as_str().unwrap();
    assert!(stamp.len() == 25 && stamp.ends_with("+00:00"), "{stamp}");
}

#[test]
fn clear_forgets_the_setup_but_not_the_folder() {
    let base = folder("homes-clear");
    let context = app(&base);
    let chosen = base.join("chosen");
    use_home(&context, &chosen, true).unwrap();
    call(&context, "setup_save", json!({"step": "build"})).unwrap();
    let found = call(&context, "setup_save", json!({"clear": true})).unwrap();
    assert!(found["setup"].as_object().unwrap().values().all(Value::is_null));
    assert_eq!(found["home"], json!(chosen));
}

#[test]
fn a_folder_taken_is_the_data_root_from_then_on() {
    let base = folder("homes-switch");
    let context = app(&base);
    let chosen = base.join("chosen");
    let switched = use_home(&context, &chosen, true).unwrap();
    assert_eq!(switched, json!({"home": chosen, "previous": base.join("default")}));
    let found = status(&context);
    assert_eq!(
        (&found["home"], &found["home_source"]),
        (&json!(chosen), &json!("config"))
    );
}

#[test]
fn a_missing_folder_is_taken_and_made_with_empty_ok_only() {
    let base = folder("homes-missing");
    let context = app(&base);
    let path = base.join("new");
    assert_eq!(kind(&context, &path)["kind"], "missing");
    assert_eq!(code(&use_home(&context, &path, false).unwrap_err()), "no_directory");
    use_home(&context, &path, true).unwrap();
    assert!(path.is_dir());
}

#[test]
fn an_empty_folder_is_taken_with_empty_ok_only() {
    let base = folder("homes-empty");
    let context = app(&base);
    let path = base.join("empty");
    fs::create_dir_all(&path).unwrap();
    assert_eq!(kind(&context, &path)["kind"], "empty");
    assert_eq!(code(&use_home(&context, &path, false).unwrap_err()), "not_a_data_root");
    use_home(&context, &path, true).unwrap();
}

#[test]
fn the_app_s_data_is_taken_and_then_counts_as_data() {
    let base = folder("homes-app");
    let context = app(&base);
    let path = base.join("data");
    app_data(&path, &["issues.jsonl"], &["issues.jsonl"]);
    assert_eq!(kind(&context, &path)["kind"], "app_data");
    use_home(&context, &path, false).unwrap();
    let found = status(&context);
    assert_eq!(
        (&found["has_data"], &found["needs_setup"]),
        (&json!(true), &json!(false))
    );
}

/// A newer App's data is there and sound: the pages open and ask for an update, not for a new build. Nothing here reads
/// an older one's any more, so the setup opens.
#[test]
fn a_manifest_of_a_newer_app_counts_as_data_and_an_older_one_s_does_not() {
    for (step, newer) in [(1, true), (-1, false)] {
        let base = folder(&format!("homes-manifest-format-{newer}"));
        let context = app(&base);
        let manifest = base.join("default/manifest.json");
        app_data(&base.join("default"), &[], &[]);
        let mut doc: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
        doc["format"] = json!(doc["format"].as_i64().unwrap() + step);
        fs::write(&manifest, doc.to_string()).unwrap();
        let found = status(&context);
        assert_eq!(
            (&found["has_data"], &found["needs_setup"]),
            (&json!(newer), &json!(!newer))
        );
        let error = call(&context, "data_status", json!({})).unwrap_err();
        let hint = error["detail"][0]["hint"].as_str().unwrap();
        assert_eq!(hint.contains("请先更新"), newer, "{hint}");
    }
}

/// A folder of kind refused by data_use_home with code (with and without empty_ok, unless only), its hint
/// folder_check's why.
fn refused_as_said(base: &Path, path: &Path, kind_said: &str, code_with_empty_ok: &str, code_without: &str) {
    let context = app(base);
    let checked = kind(&context, path);
    assert_eq!(checked["kind"], kind_said);
    for (empty_ok, expected) in [(true, code_with_empty_ok), (false, code_without)] {
        let error = use_home(&context, path, empty_ok).unwrap_err();
        assert_eq!(code(&error), expected, "empty_ok {empty_ok}");
        assert_eq!(error["detail"][0]["hint"], checked["why"], "empty_ok {empty_ok}");
    }
    assert!(!base.join("settings.json").exists(), "a refusal records nothing");
}

#[test]
fn the_python_version_s_data_is_refused_as_python_data_root() {
    let base = folder("homes-python");
    let path = base.join("python");
    write(&path.join("manifest.json"), br#"{"version": 1, "tables": {}}"#);
    refused_as_said(&base, &path, "python_data", "python_data_root", "python_data_root");
}

#[test]
fn incomplete_data_is_refused_as_data_root_incomplete() {
    let base = folder("homes-incomplete");
    let path = base.join("incomplete");
    app_data(&path, &["issues.jsonl"], &[]);
    refused_as_said(
        &base,
        &path,
        "incomplete",
        "data_root_incomplete",
        "data_root_incomplete",
    );
}

#[test]
fn data_files_without_any_record_are_refused_as_data_root_incomplete() {
    let base = folder("homes-no-records");
    let path = base.join("no-records");
    write(&path.join(A_DATA_FILE), b"x");
    refused_as_said(
        &base,
        &path,
        "incomplete",
        "data_root_incomplete",
        "data_root_incomplete",
    );
}

/// The first build writes its data files before its version: the setup goes on, and no other folder is taken meanwhile.
#[test]
fn a_first_build_at_work_still_needs_the_setup_and_keeps_its_folder() {
    let base = folder("homes-first-build");
    let context = app(&base);
    let current = base.join("default");
    write(&current.join(A_DATA_FILE), b"x");
    write(&current.join("raw/baostock/meta/stock_basic/all.bsr"), b"x");
    write(&current.join(wq_store::BUILD), b"{");
    assert_eq!(kind(&context, &current)["kind"], "unfinished_build");
    let writer = wq_store::WriteLock::acquire(&current, Duration::ZERO).unwrap();
    let found = status(&context);
    assert_eq!(
        (&found["has_data"], &found["needs_setup"]),
        (&json!(false), &json!(true))
    );
    let error = use_home(&context, &base.join("new"), true).unwrap_err();
    assert_eq!((&error["name"], code(&error)), (&json!("LOCKED"), "store_busy"));
    drop(writer);
    use_home(&context, &base.join("new"), true).unwrap();
}

#[test]
fn a_folder_of_other_files_is_refused_as_not_empty() {
    let base = folder("homes-other");
    let path = base.join("other");
    write(&path.join("notes.txt"), b"x");
    refused_as_said(&base, &path, "other", "not_empty", "not_a_data_root");
}

#[test]
fn a_folder_in_the_app_s_own_is_refused_by_both() {
    let base = folder("homes-own");
    let context = Context {
        protected_dirs: vec![base.join("own")],
        ..app(&base)
    };
    let path = base.join("own").join("data");
    assert_eq!(
        code(&call(&context, "folder_check", json!({"path": path})).unwrap_err()),
        "inside_app_folder"
    );
    assert_eq!(code(&use_home(&context, &path, true).unwrap_err()), "inside_app_folder");
}

#[test]
fn no_switch_while_another_writer_holds_the_data_root_in_use() {
    let base = folder("homes-busy");
    let current: PathBuf = base.join("default");
    app_data(&current, &[], &[]);
    let _writer = wq_store::WriteLock::acquire(&current, Duration::ZERO).unwrap();
    let error = use_home(&app(&base), &base.join("new"), true).unwrap_err();
    assert_eq!((&error["name"], code(&error)), (&json!("LOCKED"), "store_busy"));
    assert!(!base.join("new").exists() && !base.join("settings.json").exists());
}

/// Linux takes the names Windows does not.
#[cfg(unix)]
#[test]
fn a_name_only_windows_refuses_is_taken() {
    let base = folder("homes-odd-names");
    let context = app(&base);
    for name in ["c:x", "NUL", "a?"] {
        let path = base.join(name);
        assert_eq!(kind(&context, &path)["kind"], "missing", "{name}");
        use_home(&context, &path, true).unwrap();
        assert_eq!(status(&context)["home"], json!(path));
    }
}

#[cfg(windows)]
mod windows {
    use super::*;

    const FORBIDDEN: &str = "不能用作文件夹名：含有系统不许用的字符。请换一个文件夹";
    const DEVICE: &str = "是系统保留的名字，不能用作文件夹名。请换一个文件夹";

    /// The names in dir, in order.
    fn names(dir: &Path) -> Vec<String> {
        let items = fs::read_dir(dir).unwrap();
        let mut names: Vec<String> = items.map(|i| i.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    /// Paths with a part Windows takes for no folder, below base: the part, and why.
    fn refused(base: &Path) -> Vec<(String, &'static str, &'static str)> {
        let below = |rest: &str| format!(r"{}\{rest}", base.display()); // as text: join would drop base
        vec![
            (below(r"data\c:x"), "c:x", FORBIDDEN),
            (below(r"c:x\data"), "c:x", FORBIDDEN),
            (r"~\c:x".to_string(), "c:x", FORBIDDEN),
            (below("a?"), "a?", FORBIDDEN),
            (below(r"own\c:x"), "c:x", FORBIDDEN),
            // another way to write base\own itself, the App's own folder
            (below("own::$INDEX_ALLOCATION"), "own::$INDEX_ALLOCATION", FORBIDDEN),
            (below("NUL"), "NUL", DEVICE),
            (below(r"com1.old\data"), "com1.old", DEVICE),
        ]
    }

    #[test]
    fn a_path_with_a_part_windows_takes_for_no_folder_is_refused_and_nothing_made() {
        let base = folder("homes-bad-names");
        fs::create_dir_all(base.join("own")).unwrap();
        let context = Context {
            protected_dirs: vec![base.join("own")],
            ..app(&base)
        };
        let here = names(Path::new("."));
        for (path, part, why) in refused(&base) {
            let asked = [
                call(&context, "folder_check", json!({"path": path})),
                call(&context, "data_use_home", json!({"path": path, "empty_ok": true})),
            ];
            for error in asked.map(Result::unwrap_err) {
                let detail = &error["detail"][0];
                assert_eq!((&error["name"], code(&error)), (&json!("USAGE"), "bad_name"), "{path}");
                assert_eq!(detail["loc"], json!(["path"]), "{path}");
                assert_eq!(detail["hint"], json!(format!("“{part}” {why}")), "{path}");
            }
            for field in ["home", "import_path"] {
                let error = call(&context, "setup_save", json!({field: path})).unwrap_err();
                assert_eq!(
                    (code(&error), &error["detail"][0]["loc"]),
                    ("bad_name", &json!([field]))
                );
            }
            assert_eq!(names(&base), ["own"], "{path}");
        }
        assert_eq!(names(&base.join("own")), Vec::<String>::new());
        assert_eq!(names(Path::new(".")), here, "nothing is made in the current folder");
    }

    /// Python's abspath cuts a name's dots and blanks at its end: the folder is the one without them.
    #[test]
    fn a_dot_or_a_blank_at_the_end_is_cut_off() {
        let base = folder("homes-dot-end");
        let data = base.join("data");
        app_data(&data, &[], &[]);
        for end in [".", " ", ".. "] {
            let path = format!("{}{end}", data.display());
            let answer = call(&app(&base), "folder_check", json!({"path": path})).unwrap();
            assert_eq!(
                (&answer["path"], &answer["kind"]),
                (&json!(data), &json!("app_data")),
                "{end:?}"
            );
        }
    }

    #[test]
    fn a_path_with_the_long_prefix_is_taken() {
        let base = folder("homes-long-prefix");
        let data = std::path::absolute(base.join("data")).unwrap();
        app_data(&data, &[], &[]);
        let path = format!(r"\\?\{}", data.display());
        let answer = call(&app(&base), "folder_check", json!({"path": path})).unwrap();
        assert_eq!((&answer["path"], &answer["kind"]), (&json!(path), &json!("app_data")));
    }

    /// Changed by hand: the App opens its setup, where another folder is chosen; nothing else uses the path.
    #[test]
    fn settings_that_name_such_a_folder_open_the_setup() {
        let base = folder("homes-saved-bad-name");
        let data = base.join("data");
        app_data(&data, &[], &[]);
        let bad = format!("{}::$INDEX_ALLOCATION", data.display());
        write(&base.join("settings.json"), json!({"home": bad}).to_string().as_bytes());
        let context = app(&base);
        let found = status(&context);
        assert_eq!((&found["home"], &found["home_source"]), (&json!(bad), &json!("config")));
        assert_eq!(
            (&found["has_data"], &found["needs_setup"]),
            (&json!(false), &json!(true))
        );
        for (name, request) in [("data_status", json!({})), ("strategy_save", json!({"strategy": {}}))] {
            let error = call(&context, name, request).unwrap_err();
            assert_eq!((&error["name"], code(&error)), (&json!("USAGE"), "bad_name"), "{name}");
        }
        assert_eq!(names(&base), ["data", "settings.json"]);
        assert_eq!(
            use_home(&context, &data, false).unwrap(),
            json!({"home": data, "previous": bad})
        );
        assert_eq!(status(&context)["has_data"], json!(true));
    }
}
