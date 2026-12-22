//! strategy_validate on data roots Python built (fixtures/library-fixtures): saved strategies and stock pools, copied
//! byte for byte beside the App export of their data. Each case gets the answer the fixture gives, byte for byte:
//! Python's own, or, for a case marked differs, Python's answer where the damaged file is what the App reads it as
//! (its code is one app_only::DIFFERENT_ANSWERS lists). Reading writes nothing but the reader lock any read of the data
//! takes (wq-store's readers/<version>.lock): every other file of every home is the same after, and the strategies'
//! .lock files are never made.
//! The fixture is generated, not committed (D20): `uv run python -m tools.fixtures library`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use wq_service::{Context, app_only, call_body};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/library-fixtures")
}

/// The fixture's cases; a missing fixture fails the test (it is never skipped) and names the command that writes it.
fn cases() -> Vec<Value> {
    let path = fixtures().join("cases.json");
    let text = fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "cannot read {}: {error}\nthe fixture is generated, not committed (D20); write it with\n    \
             uv run python -m tools.fixtures library",
            path.display()
        )
    });
    serde_json::from_str(&text).unwrap()
}

fn context(home: &str) -> Context {
    Context {
        home: Some(fixtures().join("homes").join(home)),
        ..Context::default()
    }
}

/// Every file under dir with its bytes, but the data's reader locks.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(dir) = todo.pop() {
        for item in fs::read_dir(&dir).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                if !path.ends_with("readers") {
                    todo.push(path);
                }
            } else {
                found.insert(path.clone(), fs::read(&path).unwrap());
            }
        }
    }
    found
}

#[test]
fn every_case_gets_its_answer_and_no_file_changes() {
    let before = files(&fixtures().join("homes"));
    let mut differ = Vec::new();
    let cases = cases();
    for case in &cases {
        let (home, operation) = (case["home"].as_str().unwrap(), case["operation"].as_str().unwrap());
        let body = case["body"].as_str().unwrap();
        let (rust, _) = call_body(&context(home), operation, body.as_bytes());
        let answer = case["answer"].as_str().unwrap();
        if rust != answer {
            differ.push(format!(
                "{home}: {operation} {body}\n  answer: {answer}\n  rust:   {rust}"
            ));
        }
    }
    assert!(
        differ.is_empty(),
        "{} of {} cases differ:\n{}",
        differ.len(),
        cases.len(),
        differ.join("\n")
    );
    assert!(before == files(&fixtures().join("homes")), "reading changed a file");
}

#[test]
fn every_case_that_differs_from_python_is_listed() {
    let listed: Vec<&str> = app_only::DIFFERENT_ANSWERS.iter().map(|(code, _)| *code).collect();
    for case in cases() {
        if let Some(code) = case.get("differs").and_then(Value::as_str) {
            assert!(listed.contains(&code), "{code}: {}", case["body"]);
        }
    }
}

#[test]
fn the_fixture_reads_every_kind_of_damaged_file() {
    let homes = cases();
    let differs = |code: &str| {
        homes
            .iter()
            .filter(|c| c.get("differs").and_then(Value::as_str) == Some(code))
            .count()
    };
    for code in ["meta_rebuilt", "hash_mismatch", "unknown_pool", "bad_file", "no_store"] {
        assert!(differs(code) > 0, "{code}");
    }
}
