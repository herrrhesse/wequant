//! A strategy's .lock between the App and the Python version (wequant/data/store.py exclusive), with a real Python
//! process: while one holds it, the other refuses to save, archive or import over it and says who holds it.
//! Python is the repository's environment (`uv sync`), or the one WQ_PYTHON names.

mod common;

use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use serde_json::{Value, json};
use wq_service::lock::Lock;
use wq_service::{Context, Exit, call_body};

/// Holds the lock file argv[1] names until its input ends; prints the holder first.
const HOLD: &str = "
import sys
from pathlib import Path
from wequant.data.store import exclusive
path = Path(sys.argv[1])
with exclusive(path):
    print(path.read_text('utf-8'), flush=True)
    sys.stdin.read()
";
/// Python's answer to the operation argv[1] of the request argv[2] in the home argv[3].
const ANSWER: &str = "
import json, sys
from pathlib import Path
from tools.diff.__main__ import python_answer
print(python_answer(sys.argv[1], json.loads(sys.argv[2]), Path(sys.argv[3])))
";

fn python(script: &str) -> Command {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let own = if cfg!(windows) {
        ".venv/Scripts/python.exe"
    } else {
        ".venv/bin/python"
    };
    let python = std::env::var_os("WQ_PYTHON").map_or_else(|| repo.join(own), PathBuf::from);
    assert!(
        python.exists(),
        "no Python at {}: run `uv sync` in the repository",
        python.display()
    );
    let mut command = Command::new(python);
    command.args(["-c", script]).current_dir(repo).env("PYTHONUTF8", "1");
    command
}

/// A home with the strategy s1, saved by the App.
fn home(name: &str) -> (PathBuf, Context) {
    let home = common::folder(name);
    fs::create_dir_all(&home).unwrap();
    let context = Context {
        home: Some(home.clone()),
        ..Context::default()
    };
    let (saved, exit) = app(&context, "strategy_save", &json!({"strategy": {}, "id": "s1"}));
    assert_eq!(exit, Exit::Ok, "{saved}");
    (home, context)
}

fn app(context: &Context, operation: &str, body: &Value) -> (Value, Exit) {
    let (answer, exit) = call_body(context, operation, body.to_string().as_bytes());
    (serde_json::from_str(&answer).unwrap(), exit)
}

fn python_answer(home: &Path, operation: &str, body: &Value) -> Value {
    let mut command = python(ANSWER);
    let done = command.args([operation, &body.to_string()]).arg(home).output().unwrap();
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    serde_json::from_slice(&done.stdout).unwrap()
}

/// StoreLocked's message: the holder the lock file names, as Python writes a dict.
fn held_by(lock: &Path, holder: &str) -> String {
    format!("{} is held by {}", lock.display(), holder.trim().replace('"', "'"))
}

fn requests() -> [(&'static str, Value); 2] {
    [
        ("strategy_save", json!({"strategy": {"max_weight": 0.5}, "id": "s1"})),
        ("strategy_archive", json!({"id": "s1"})),
    ]
}

#[test]
fn the_app_waits_for_no_python_process_and_names_it() {
    let (home, context) = home("lock-python");
    let folder = home.join("strategies").join("s1"); // its lock is named with the system's separators
    let lock = folder.join(".lock");
    let mut holding: Child = python(HOLD)
        .arg(&lock)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut holder = String::new();
    BufReader::new(holding.stdout.as_mut().unwrap())
        .read_line(&mut holder)
        .unwrap();
    assert!(holder.starts_with("{\"pid\": "), "{holder}");
    let meta = fs::read(folder.join("meta.json")).unwrap();
    for (operation, body) in requests() {
        let (answer, exit) = app(&context, operation, &body);
        assert_eq!(exit, Exit::Locked, "{answer}");
        assert_eq!(answer["message"], json!(held_by(&lock, &holder)));
        assert_eq!(
            answer,
            python_answer(&home, operation, &body),
            "as another Python process"
        );
    }
    assert_eq!(fs::read(folder.join("meta.json")).unwrap(), meta);
    assert!(!folder.join("2.json").exists());

    drop(holding.stdin.take());
    assert!(holding.wait().unwrap().success());
    for (operation, body) in requests() {
        let (answer, exit) = app(&context, operation, &body);
        assert_eq!(exit, Exit::Ok, "{answer}");
    }
}

#[test]
fn python_waits_for_no_app_and_names_it() {
    let (home, _) = home("lock-app");
    let lock = home.join("strategies").join("s1").join(".lock");
    let held = Lock::take(&lock, "2026-01-01T00:00:00+00:00").unwrap();
    let mut holder = String::new();
    fs::File::open(&lock).unwrap().read_to_string(&mut holder).unwrap();
    let written: Value = serde_json::from_str(&holder).unwrap();
    assert_eq!(written["pid"], json!(std::process::id()));
    assert_eq!(written["started"], json!("2026-01-01T00:00:00+00:00"));
    for (operation, body) in requests() {
        let answer = python_answer(&home, operation, &body);
        assert_eq!(answer["name"], json!("LOCKED"), "{answer}");
        assert_eq!(answer["message"], json!(held_by(&lock, &holder)));
    }

    drop(held);
    assert_eq!(
        fs::read_to_string(&lock).unwrap(),
        "",
        "it names nobody once it is free"
    );
    for (operation, body) in requests() {
        let answer = python_answer(&home, operation, &body);
        assert_eq!(answer["id"], json!("s1"), "{answer}");
    }
}
