//! data_use_home, setup_status and setup_save in the App: where the data root comes from, the setup's progress kept in
//! the App's settings file, and a folder taken or refused exactly as folder_check said beforehand (one test per kind).

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{app_data, folder, write};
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
