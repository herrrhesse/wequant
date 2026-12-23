//! `wq op` hands out the answer's text as wq-service writes it, nothing rewritten: for every request body of the
//! service fixture (tools/diff/service_types.py), the wq binary's stdout is call_body's text byte for byte and its
//! exit call_body's; where wq-service's tests/validation.rs holds call_body to Python's bytes, so is stdout, but for
//! the job queue, which wq op has not. The fixture is generated, not committed (D20): `uv run python -m tools.fixtures
//! service`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;
use wq_service::{Context, app_only, call_body};

fn fixture() -> Vec<Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../wq-service/tests/fixtures/service_cases.json");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "cannot read {}: {error}\nthe fixture is generated, not committed (D20); write it with\n    \
             uv run python -m tools.fixtures service",
            path.display()
        )
    });
    serde_json::from_str(&text).expect("the fixture is JSON")
}

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

/// `wq op name --home home` on body: its stdout and exit code.
fn wq_op(name: &str, body: &[u8], home: &Path) -> (Vec<u8>, i32) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_wq"))
        .args(["op", name, "--home"])
        .arg(home)
        .env_remove("WEQUANT_HOME")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("wq starts");
    // wq op reads all of stdin before it writes, so the body goes in whole first
    child.stdin.take().unwrap().write_all(body).expect("wq reads stdin");
    let done = child.wait_with_output().expect("wq ends");
    (done.stdout, done.status.code().expect("wq exits"))
}

#[test]
fn wq_op_prints_call_body_s_bytes_for_every_fixture_case() {
    let cases = fixture();
    let home: PathBuf = std::env::temp_dir().join(format!("wq-op-bytes-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let context = Context {
        home: Some(home.clone()),
        ..Context::default()
    };
    let written = Value::from(home.to_str().unwrap()).to_string(); // as an answer writes it
    let mut differ = Vec::new();
    for case in &cases {
        let name = case["operation"].as_str().unwrap();
        let body = match case.get("body").and_then(Value::as_str) {
            Some(text) => text.as_bytes().to_vec(),
            None => hex(case["body_hex"].as_str().unwrap()),
        };
        let (stdout, code) = wq_op(name, &body, &home);
        let (text, exit) = call_body(&context, name, &body);
        let python = match case.get("python_of").and_then(Value::as_u64) {
            Some(first) => cases[usize::try_from(first).unwrap()]["python"].as_str().unwrap(),
            None => case["python"].as_str().unwrap(),
        };
        let python = &python.replace("{home}", written.trim_matches('"'));
        let printed = String::from_utf8_lossy(&stdout);
        let without_queue = name.starts_with("jobs_") && text.contains("no_job_queue");
        let held_to_python =
            case.get("expected").is_none() && !without_queue && !matches!(python.as_str(), "valid" | "unknown");
        let shown = match held_to_python {
            true => app_only::python_part(name, &printed),
            false => printed.to_string(),
        };
        if stdout != text.as_bytes() || code != i32::from(exit.code()) || (held_to_python && shown != *python) {
            let body = String::from_utf8_lossy(&body);
            differ.push(format!(
                "{name} {body:.200}\n  wq op ({code}):     {printed:.300}\n  call_body ({}): {text:.300}",
                exit.code()
            ));
        }
    }
    std::fs::remove_dir_all(&home).unwrap();
    assert!(
        differ.is_empty(),
        "{} of {} cases differ:\n{}",
        differ.len(),
        cases.len(),
        differ.join("\n")
    );
}
