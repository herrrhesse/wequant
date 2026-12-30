//! `wq op` with --settings and --protected answers as the App does: the App's code path is wq_service::call_in on its
//! context, and wq op only builds the same context from its arguments.

use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};
use wq_service::lock::Lock;
use wq_service::{Context, call_in};

/// A new empty folder for one test.
fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("wq-cli-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// `wq op name args` in base, for a user whose home folder is base/user, without $WEQUANT_HOME: exit code, answer.
fn wq(base: &Path, name: &str, args: &[&OsStr], request: &Value) -> (i32, Value) {
    answer(&mut command(base, name, args), request)
}

fn command(base: &Path, name: &str, args: &[&OsStr]) -> Command {
    let user = base.join("user");
    let mut command = Command::new(env!("CARGO_BIN_EXE_wq"));
    command
        .arg("op")
        .arg(name)
        .args(args)
        .current_dir(base)
        .env("HOME", &user)
        .env("USERPROFILE", &user)
        .env_remove("WEQUANT_HOME");
    command
}

fn answer(command: &mut Command, request: &Value) -> (i32, Value) {
    let piped = command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = piped.spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(request.to_string().as_bytes()).unwrap();
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    (
        output.status.code().unwrap(),
        serde_json::from_slice(&output.stdout).unwrap(),
    )
}

/// An answer without the setup's updated_at, which only says when it was saved.
fn unstamped(mut answer: Value) -> Value {
    answer["setup"].as_object_mut().unwrap().remove("updated_at");
    answer
}

#[test]
fn with_a_settings_file_the_setup_is_kept_as_the_app_keeps_it() {
    let base = folder("settings");
    let cli = base.join("cli.json");
    let app = Context {
        default_home: Some(base.join("user").join("WeQuant")),
        settings: Some(base.join("app.json")),
        ..Context::default()
    };
    let settings = ["--settings".as_ref(), cli.as_os_str()];
    let save = json!({"step": "build", "years": 3, "source": "baostock", "backfill": null});
    for (name, request) in [("setup_save", save), ("setup_status", json!({}))] {
        let (exit, found) = wq(&base, name, &settings, &request);
        assert_eq!(exit, 0, "{name}: {found}");
        assert_eq!(
            unstamped(found),
            unstamped(call_in(&app, name, request).unwrap()),
            "{name}"
        );
    }
}

#[test]
fn without_a_settings_file_nothing_is_remembered() {
    let base = folder("no-settings");
    let (exit, error) = wq(&base, "setup_save", &[], &json!({"step": "build"}));
    assert_eq!((exit, &error["name"]), (70, &json!("INTERNAL")));
    let (exit, found) = wq(&base, "setup_status", &[], &json!({}));
    assert_eq!(exit, 0);
    assert_eq!(found["home"], json!(base.join("user").join("WeQuant")));
    assert_eq!(found["home_source"], "default");
}

/// Else data_relocate would put the old data over what was saved (wq_store::relocate).
#[test]
fn a_copy_counts_as_used_whether_the_argument_or_the_environment_names_it() {
    for by_argument in [true, false] {
        let base = folder("copy");
        let copy = base.join("copy");
        let mark = copy.join("relocating.json");
        fs::create_dir_all(&copy).unwrap();
        fs::write(&mark, json!({"format": 1, "from": base.join("old")}).to_string()).unwrap();
        let mut saves = match by_argument {
            true => command(&base, "settings_update", &["--home".as_ref(), copy.as_os_str()]),
            false => command(&base, "settings_update", &[]),
        };
        if !by_argument {
            saves.env("WEQUANT_HOME", &copy);
        }
        let (exit, answered) = answer(&mut saves, &json!({"runs_limit_gb": 9.0}));
        assert_eq!((exit, copy.join("settings.json").exists()), (0, true), "{answered}");
        assert!(!mark.exists(), "by an argument: {by_argument}");
    }
}

#[test]
fn a_protected_folder_given_relative_or_absolute_is_refused_as_a_data_root() {
    let base = folder("protected");
    let inside = json!({"path": base.join("own").join("data")});
    for given in [base.join("own"), PathBuf::from("own")] {
        let protected = [
            "--protected".as_ref(),
            OsStr::new("elsewhere"),
            "--protected".as_ref(),
            given.as_os_str(),
        ];
        let (exit, error) = wq(&base, "folder_check", &protected, &inside);
        assert_eq!(
            (exit, &error["detail"][0]["code"]),
            (2, &json!("inside_app_folder")),
            "{given:?}"
        );
    }
}

/// The part is named, and nothing is made.
#[cfg(windows)]
#[test]
fn a_data_root_windows_takes_for_no_folder_is_refused() {
    let base = folder("bad-home");
    let path = format!(r"{}\data\c:x", base.display());
    let (exit, answer) = wq(
        &base,
        "strategy_save",
        &["--home".as_ref(), path.as_ref()],
        &json!({"strategy": {}}),
    );
    assert_eq!((exit, &answer["name"]), (2, &json!("USAGE")), "{answer}");
    assert!(
        answer["message"]
            .as_str()
            .unwrap()
            .contains(r#""c:x" cannot name a folder"#),
        "{answer}"
    );
    assert_eq!(fs::read_dir(&base).unwrap().count(), 0);
}

/// A second login would end the one of the job. Who asks a server on this computer takes none.
#[test]
fn what_asks_baostock_waits_for_the_jobs_of_an_open_wequant() {
    let base = folder("busy");
    let (home, settings) = (base.join("home"), base.join("settings.json"));
    fs::create_dir_all(base.join("jobs")).unwrap();
    let _jobs = Lock::take(&base.join("jobs").join(".lock"), "2026-01-05T11:00:00+00:00").unwrap();
    let app = [
        "--home".as_ref(),
        home.as_os_str(),
        "--settings".as_ref(),
        settings.as_os_str(),
    ];
    let list = json!({"text": "600519"}); // without data, its name is BaoStock's to say
    let (_, busy) = wq(&base, "pools_parse", &app, &list);
    assert_eq!(busy["detail"][0]["code"], "store_busy", "{busy}");
    let closed = ["--baostock".as_ref(), "127.0.0.1:9".as_ref()];
    let (_, unreachable) = wq(&base, "pools_parse", &[&app[..], &closed].concat(), &list);
    assert_eq!(
        unreachable["detail"][0]["code"], "source_no_connection",
        "{unreachable}"
    );
}
