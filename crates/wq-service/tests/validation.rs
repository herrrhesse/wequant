//! Request bodies the Python version answered (fixtures/service_cases.json): the Rust version answers each with the
//! same bytes, its static operations included; a request Python accepts for an operation not ported yet gets
//! not_ported. The cases marked "expected" differ for the reason they give. The labels answer is compared without the
//! issue kinds and actions, error codes, version reasons and warnings only the App has and its own words, a build's
//! estimate without its two fields only the App has (wq_service::app_only), and Python's has none of them. Both answer
//! in an empty data root. The fixture is generated, not committed (D20): `uv run python -m tools.fixtures service`.

mod common;

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use wq_service::jobs::Queue;
use wq_service::{Context, Exit, app_only, call_body};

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

/// A context whose data root is an empty folder, with a job queue without jobs, as Python's answers were given.
fn empty_home() -> Context {
    let home: PathBuf = common::folder("validation-home");
    std::fs::create_dir_all(&home).unwrap();
    Context {
        jobs: Some(Queue::beside(&home.join("settings.json"))),
        home: Some(home),
        ..Context::default()
    }
}

#[test]
fn every_case_gets_the_python_answer() {
    let cases: Vec<Value> = serde_json::from_str(&fixture()).unwrap();
    let context = empty_home();
    let home = context.home.as_ref().unwrap();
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
        let python = common::placed(python, home, '/');
        let (rust, _) = call_body(&context, name, &body);
        let rust = app_only::python_part(name, &rust);
        // parsed only for its code: serde_json's reader stops at 128 levels, short of a formula's tree
        let code = || serde_json::from_str::<Value>(&rust).unwrap()["detail"][0]["code"].clone();
        let same = match python.as_str() {
            "valid" => code() == "not_ported",
            "unknown" => code() == "unknown_operation",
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

/// Python calls it no integer it can read (app_only::DIFFERENT_ANSWERS).
#[test]
fn a_number_of_years_beyond_64_bits_is_told_the_choices() {
    for operation in ["data_build", "data_build_estimate", "setup_save"] {
        for years in ["9223372036854775808", "-9223372036854775809"] {
            let (answer, exit) = call_body(&empty_home(), operation, format!("{{\"years\": {years}}}").as_bytes());
            let refused = &serde_json::from_str::<Value>(&answer).unwrap()["detail"][0];
            assert_eq!(
                (exit, &refused["code"], &refused["loc"], &refused["message"]),
                (
                    Exit::Usage,
                    &json!("not_a_choice"),
                    &json!(["years"]),
                    &json!("Input should be 1, 3 or 5")
                ),
                "{operation} {years}"
            );
        }
    }
}

/// An int no float holds, in a field of free JSON, which would come out as null: refused instead, but in a formula's
/// tree, which is never read. In a strategy's expression Python's answer is the fixture's (library-fixtures).
#[test]
fn an_int_beyond_any_float_is_never_read_as_nothing() {
    let digits = "1".to_string() + &"0".repeat(400);
    let format = |form: &str| {
        let body = format!("{{\"forms\": [{form}]}}");
        let (answer, _) = call_body(&empty_home(), "formula_format", body.as_bytes());
        serde_json::from_str::<Value>(&answer).unwrap()["detail"][0].clone()
    };
    for (form, at) in [
        (format!("[\"GT\", \"close\", {digits}]"), json!(["forms", 1, "list", 2])),
        (format!("-{digits}"), json!(["forms", 1])),
        (format!("{{\"a\": {digits}}}"), json!(["forms", 1, "dict", "a"])),
    ] {
        let refused = format(&format!("\"C\", {form}"));
        assert_eq!(
            (&refused["code"], &refused["loc"]),
            (&json!("bad_constant"), &at),
            "{form}"
        );
    }
    let body = format!(
        "{{\"strategy\": {{\"factors\": [{{\"name\": \"a\", \"expr\": {{\"text\": \"C\", \"tree\": {digits}}}}}]}}}}"
    );
    let (_, exit) = call_body(&empty_home(), "strategy_validate", body.as_bytes());
    assert_eq!(exit, Exit::Ok);
}

/// The codes of a labels answer's issue_kinds, issue_actions, error_codes, exits, version_reasons, warnings,
/// code_issues and job_stages.
fn codes(answer: &str) -> Vec<String> {
    let labels: Value = serde_json::from_str(answer).unwrap();
    [
        "issue_kinds",
        "issue_actions",
        "error_codes",
        "exits",
        "version_reasons",
        "warnings",
        "code_issues",
        "job_stages",
    ]
    .iter()
    .flat_map(|key| labels[key].as_array().unwrap().clone())
    .map(|entry| entry["code"].as_str().unwrap().to_string())
    .collect()
}

fn app_only_codes() -> impl Iterator<Item = &'static str> {
    let listed = app_only::ERROR_CODES
        .iter()
        .chain(app_only::ISSUE_ACTIONS)
        .chain(app_only::VERSION_REASONS)
        .chain(app_only::WARNINGS)
        .chain(app_only::JOB_STAGES);
    listed.map(|(code, _)| *code).chain(app_only::issue_kinds())
}

#[test]
fn python_has_none_of_the_app_s_codes_and_reasons() {
    let cases: Vec<Value> = serde_json::from_str(&fixture()).unwrap();
    let labels = cases
        .iter()
        .find(|c| c["operation"] == "labels" && c["body"] == "{}")
        .expect("the fixture answers labels {}");
    let python = codes(labels["python"].as_str().unwrap());
    for code in app_only_codes() {
        assert!(!python.iter().any(|c| c == code), "{code}");
    }
}

#[test]
fn every_app_only_code_and_reason_is_one_the_app_gives() {
    let (answer, _) = call_body(&Context::default(), "labels", b"{}");
    let rust = codes(&answer);
    for code in app_only_codes() {
        assert!(rust.iter().any(|c| c == code), "{code}");
    }
}

#[test]
fn every_answer_only_the_app_gives_has_a_code_python_gives_too() {
    let cases: Vec<Value> = serde_json::from_str(&fixture()).unwrap();
    let labels = cases
        .iter()
        .find(|c| c["operation"] == "labels" && c["body"] == "{}")
        .expect("the fixture answers labels {}");
    let python = codes(labels["python"].as_str().unwrap());
    for (code, _) in app_only::DIFFERENT_ANSWERS {
        assert!(python.iter().any(|c| c == code), "{code}");
    }
}

#[test]
fn labels_gives_each_app_issue_kind_its_wq_store_table_class_and_level() {
    let (answer, _) = call_body(&Context::default(), "labels", b"{}");
    let labels: Value = serde_json::from_str(&answer).unwrap();
    for kind in wq_store::issue_kinds::APP_ISSUE_KINDS {
        let entries: Vec<&Value> = labels["issue_kinds"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| entry["code"] == kind.kind)
            .collect();
        assert_eq!(entries.len(), 1, "{}", kind.kind);
        assert_eq!(entries[0]["table"].as_str(), Some(kind.table), "{}", kind.kind);
        assert_eq!(
            entries[0]["anomaly"].as_str(),
            kind.anomaly.map(|a| a.name()),
            "{}",
            kind.kind
        );
        assert_eq!(entries[0]["level"].as_str(), kind.level.name(), "{}", kind.kind);
    }
}

/// What the merge writes to data_issues is shown by the names labels gives.
#[test]
fn labels_names_the_kind_and_the_action_of_every_row_the_merge_adds() {
    let (answer, _) = call_body(&Context::default(), "labels", b"{}");
    let labels: Value = serde_json::from_str(&answer).unwrap();
    let named = |table: &str, code: &str| {
        let entries = labels[table].as_array().unwrap().iter();
        let names: Vec<&str> = entries
            .filter(|entry| entry["code"] == code)
            .map(|entry| entry["label"].as_str().unwrap())
            .collect();
        assert!(names.len() == 1 && !names[0].is_empty(), "{table} {code}: {names:?}");
    };
    for (kind, _, action) in wq_data::merge::flags::KINDS {
        named("issue_kinds", kind);
        named("issue_actions", action);
    }
}
