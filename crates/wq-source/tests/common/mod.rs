//! Shared by the integration tests: running the Python client against a fake server.

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};
use wq_source::fake::FakeServer;
use wq_source::{Error, Query, Table};

/// What a client made of one query: its rows, or its error (the server's code and the error's text, which both
/// clients write as "{method}: {code} {message}").
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Rows(Table),
    Failed { code: String, text: String },
}

impl Outcome {
    pub fn of(result: Result<Table, Error>) -> Outcome {
        match result {
            Ok(table) => Outcome::Rows(table),
            Err(error) => Outcome::Failed {
                code: error.code().unwrap_or("none").into(),
                text: error.to_string(),
            },
        }
    }
}

pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

/// The Python client's outcomes for `queries` against `server` (tools/baostock_parity.py run by `python`).
pub fn python_run(python: &str, server: &FakeServer, queries: &[Query]) -> Vec<Outcome> {
    let dir = std::env::temp_dir().join(format!(
        "wq-source-python-{}-{}",
        std::process::id(),
        server.address().replace(':', "-")
    ));
    fs::create_dir_all(&dir).unwrap();
    let asked: Vec<Value> = queries
        .iter()
        .map(|q| {
            let params: serde_json::Map<String, Value> = q
                .params()
                .into_iter()
                .map(|(name, value)| (name.to_string(), json!(value)))
                .collect();
            json!({"method": q.method(), "params": params})
        })
        .collect();
    let (asked_path, answered_path) = (dir.join("queries.json"), dir.join("answers.json"));
    fs::write(&asked_path, serde_json::to_vec(&asked).unwrap()).unwrap();
    let root = repo_root();
    let output = Command::new(python)
        .arg(root.join("tools").join("baostock_parity.py"))
        .arg(server.address())
        .arg(&asked_path)
        .arg(&answered_path)
        .env("PYTHONPATH", &root)
        .current_dir(&root)
        .output()
        .expect("run WQ_SOURCE_PYTHON");
    assert!(
        output.status.success(),
        "python failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let answers: Value = serde_json::from_slice(&fs::read(&answered_path).unwrap()).unwrap();
    let _ = fs::remove_dir_all(&dir);
    let text = |v: &Value| v.as_str().unwrap().to_string();
    answers
        .as_array()
        .unwrap()
        .iter()
        .map(|answer| match answer.get("error") {
            Some(error) => Outcome::Failed {
                code: text(&error["code"]),
                text: text(&error["text"]),
            },
            None => Outcome::Rows(Table {
                fields: answer["fields"].as_array().unwrap().iter().map(text).collect(),
                rows: answer["rows"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|row| row.as_array().unwrap().iter().map(text).collect())
                    .collect(),
            }),
        })
        .collect()
}
