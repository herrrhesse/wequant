//! Request bodies the Python version answered (fixtures/service_cases.json): the Rust version answers each with the
//! same bytes, its static operations included; a request Python accepts for an operation not ported yet gets
//! not_ported. The cases marked "expected" differ for the reason they give. The fixture is generated, not committed
//! (D20): `uv run python -m tools.fixtures service`.

use std::path::Path;

use serde_json::Value;
use wq_service::{Context, call_body};

/// The fixture's text; a missing fixture fails the test (it is never skipped) and names the command that writes it.
fn fixture() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/service_cases.json");
    std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "cannot read {}: {error}\nthe fixture is generated, not committed (D20); write it with\n    \
             uv run python -m tools.fixtures service",
            path.display()
        )
    })
}

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
fn every_case_gets_the_python_answer() {
    let cases: Vec<Value> = serde_json::from_str(&fixture()).unwrap();
    let mut differ = Vec::new();
    for case in &cases {
        let name = case["operation"].as_str().unwrap();
        let body = match case.get("body").and_then(Value::as_str) {
            Some(text) => text.as_bytes().to_vec(),
            None => hex(case["body_hex"].as_str().unwrap()),
        };
        let python = match case.get("python_of").and_then(Value::as_u64) {
            Some(first) => cases[first as usize]["python"].as_str().unwrap(),
            None => case["python"].as_str().unwrap(),
        };
        let (rust, _) = call_body(&Context::default(), name, &body);
        let found: Value = serde_json::from_str(&rust).unwrap();
        let same = match python {
            "valid" => found["detail"][0]["code"] == "not_ported",
            "unknown" => found["detail"][0]["code"] == "unknown_operation",
            _ => rust == python,
        };
        if !same && case.get("expected").is_none() {
            let body = String::from_utf8_lossy(&body);
            differ.push(format!("{name} {body}\n  python: {python}\n  rust:   {rust}"));
        }
    }
    assert!(
        differ.is_empty(),
        "{} of {} cases differ:\n{}",
        differ.len(),
        cases.len(),
        differ.join("\n")
    );
}
