//! What the App reads from data roots Python built (tests/library-fixtures): data_status, and the saved strategies and
//! stock pools, copied byte for byte beside the App export of their data. Each case gets the answer the fixture gives,
//! byte for byte but the fields app_only::DIFFERENT_FIELDS lists for its operation: Python's own, or, for a case marked
//! differs, Python's answer where the damaged file is what the App reads it as (its code is one
//! app_only::DIFFERENT_ANSWERS lists). Reading writes nothing but the reader lock any read of the data takes
//! (wq-store's readers/<version>.lock): every other file of every home is the same after, and the strategies' .lock
//! files are never made.
//! The fixture is generated, not committed (D20): `uv run python -m tools.fixtures library`.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};

use common::shared;
use serde_json::Value;
use wq_service::pyfmt::is_word;
use wq_service::{Context, app_only, call_body};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/library-fixtures")
}

/// A file of the fixture; a missing one fails the test (it is never skipped) and names the command that writes it.
fn fixture<T: serde::de::DeserializeOwned>(name: &str) -> T {
    let path = fixtures().join(name);
    let text = fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "cannot read {}: {error}\nthe fixture is generated, not committed (D20); write it with\n    \
             uv run python -m tools.fixtures library",
            path.display()
        )
    });
    serde_json::from_str(&text).unwrap()
}

fn cases() -> Vec<Value> {
    fixture("cases.json")
}

/// The answer a case expects, its {home} the path the test reads that home at.
fn answer(case: &Value) -> String {
    let home = std::path::absolute(fixtures().join("homes").join(case["home"].as_str().unwrap())).unwrap();
    common::placed(case["answer"].as_str().unwrap(), &home, MAIN_SEPARATOR)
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

/// As on Windows, whichever system the tests run on: only the path from the home takes its separator.
#[test]
fn only_the_path_from_the_home_is_written_with_the_system_s_separator() {
    let home = Path::new(r"D:\a/b");
    for (text, expected) in [
        (r#"{"path":"{home}"}"#, r#"{"path":"D:\\a/b"}"#),
        (
            "{home}/pools/p-1.json: no 1/2, {home}/x 坏了/没有",
            r"D:\\a/b\\pools\\p-1.json: no 1/2, D:\\a/b\\x 坏了/没有",
        ),
        (
            "没法写入 {home}/file/x.json：a/b",
            r"没法写入 D:\\a/b\\file\\x.json：a/b",
        ),
        (r#"["{home}/a","c/d"]"#, r#"["D:\\a/b\\a","c/d"]"#),
        (r"{home}\\exports\\ 空 格.json", r"D:\\a/b\\exports\\ 空 格.json"),
        ("a/b", "a/b"),
    ] {
        assert_eq!(common::placed(text, home, '\\'), expected, "{text}");
    }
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
        let (rust, answer) = (shared(operation, &rust), shared(operation, &answer(case)));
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

/// A formula's name is made of the characters Python's re matches with \w, and an unknown field is told from others by
/// them: of any script, as Python's Unicode has them.
#[test]
fn a_word_character_is_what_python_s_re_matches() {
    let ranges: Vec<(u32, u32)> = fixture("words.json");
    let python = |c: char| {
        ranges
            .iter()
            .any(|&(first, last)| (first..=last).contains(&u32::from(c)))
    };
    let differ: Vec<char> = ('\0'..=char::MAX).filter(|&c| is_word(c) != python(c)).collect();
    assert_eq!(differ, []);
}

/// An imported strategy gets another name where a saved one has its own, one the App cannot open too: the save after it
/// would find the name taken.
#[test]
fn a_name_of_a_strategy_that_does_not_read_is_taken() {
    let one = |name: &str| format!("{{\"name\": \"{name}\", \"strategy\": {{\"filters\": []}}}}");
    let names = ["新版策略", "只有一版", "all-lost", "没有人用"];
    let text = format!("[{}]", names.map(one).join(","));
    let body = serde_json::json!({ "text": text, "file_name": "a.json" }).to_string();
    let (answer, _) = call_body(&context("damaged"), "strategy_import_preview", body.as_bytes());
    let answer: Value = serde_json::from_str(&answer).unwrap();
    let given: Vec<&str> = answer["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["name"].as_str().unwrap())
        .collect();
    assert_eq!(given, ["新版策略 (2)", "只有一版 (2)", "all-lost (2)", "没有人用"]);
}

/// The App's and Python's values of a field, for every case both answer.
fn values(operation: &str, field: &str) -> Vec<(Value, Value)> {
    let cases = cases().into_iter().filter(|case| case["operation"] == operation);
    cases
        .filter_map(|case| {
            let body = case["body"].as_str().unwrap();
            let (rust, _) = call_body(&context(case["home"].as_str().unwrap()), operation, body.as_bytes());
            let of = |text: &str| serde_json::from_str::<Value>(text).unwrap().get(field).cloned();
            Some((of(&rust)?, of(&answer(&case))?))
        })
        .collect()
}

#[test]
fn every_field_listed_as_different_differs_somewhere() {
    for (operation, field, _) in app_only::DIFFERENT_FIELDS {
        let differs = values(operation, field).iter().any(|(rust, python)| rust != python);
        assert!(differs, "{operation}.{field}");
    }
}

/// The days of strategy_schedule are listed as different only for the calendar the App has not: where Python has none
/// beyond the data either, every day and its source is the fixture's.
#[test]
fn the_scheduled_days_are_python_s_where_neither_has_a_later_calendar() {
    let days = values("strategy_schedule", "days");
    let until = values("strategy_schedule", "calendar_until");
    let same = days.iter().zip(&until).filter(|(_, (_, python))| python.is_null());
    let (mut compared, mut empty) = (0, 0);
    for ((rust, python), _) in same {
        assert_eq!(rust, python);
        compared += 1;
        empty += python.as_array().unwrap().is_empty() as usize;
    }
    assert!(
        compared > empty && empty > 0,
        "{compared} compared, {empty} of them without a day"
    );
}

/// A trial's bars are listed as different only for the calendar the App has not: every trial is Python's byte for byte,
/// before a holiday the one Python gives without a calendar, which lacks the last bar.
#[test]
fn a_trial_is_python_s_where_neither_knows_a_holiday_after_the_data() {
    let mut holidays = 0;
    for case in cases().iter().filter(|case| case["operation"] == "formula_trial") {
        let (home, body) = (case["home"].as_str().unwrap(), case["body"].as_str().unwrap());
        let expected = match case.get("estimated") {
            Some(estimated) => estimated.as_str().unwrap().to_string(),
            None => answer(case),
        };
        let (rust, _) = call_body(&context(home), "formula_trial", body.as_bytes());
        assert_eq!(rust, expected, "{home}: {body}");
        if case.get("estimated").is_some() {
            let rows = |text: &str| {
                serde_json::from_str::<Value>(text).unwrap()["rows"]
                    .as_array()
                    .unwrap()
                    .clone()
            };
            let (mut python, rust) = (rows(&answer(case)), rows(&rust));
            python.pop();
            assert!(rust.ends_with(&python), "{home}: {body}");
            holidays += 1;
        }
    }
    assert!(holidays > 0);
}

/// Every version strategy_versions names as unreadable is refused as such by strategy_show; every other one opens, but
/// for two kinds whose file reads: one changed by hand, which both the App and Python refuse in the same words, without
/// a hint, and one Python saved with an integer beyond 64 bits, which only the App refuses.
#[test]
fn strategy_show_refuses_the_versions_strategy_versions_calls_unreadable_and_no_other() {
    let (mut unreadable, mut by_hand, mut beyond, mut opened) = (0, 0, 0, 0);
    for home in ["demo", "damaged", "wide"] {
        let ask = |operation: &str, body: Value| -> Value {
            let (text, _) = call_body(&context(home), operation, body.to_string().as_bytes());
            serde_json::from_str(&text).unwrap()
        };
        let every = ask("strategy_list", serde_json::json!({"archived": true}));
        for id in every["rows"].as_array().unwrap().iter().map(|row| &row["id"]) {
            let versions = ask("strategy_versions", serde_json::json!({"id": id}));
            let numbers = |key: &str| -> Vec<i64> {
                let listed = versions[key].as_array().cloned().unwrap_or_default();
                listed.iter().map(|v| v["n"].as_i64().unwrap()).collect()
            };
            let named = numbers("unreadable");
            for n in numbers("rows").into_iter().chain(named.iter().copied()) {
                let shown = ask("strategy_show", serde_json::json!({"id": id, "n": n}));
                let detail = &shown["detail"][0];
                let message = detail["message"].as_str().unwrap_or_default();
                if named.contains(&n) {
                    assert!(shown["exit"].is_i64(), "{id} {n}: {shown}");
                    unreadable += 1;
                } else if message.contains("was changed after it was saved") {
                    assert!(detail["hint"].is_null(), "{id} {n}: {shown}");
                    by_hand += 1;
                } else if detail["code"] == "out_of_range" {
                    assert_eq!(detail["hint"], app_only::SAVED_BEYOND_HINT, "{id} {n}: {shown}");
                    beyond += 1;
                } else {
                    assert_eq!(shown["n"], n, "{id}: {shown}");
                    opened += 1;
                }
            }
        }
    }
    assert!(
        unreadable > 0 && by_hand > 0 && beyond > 0 && opened > 0,
        "{unreadable} {by_hand} {beyond} {opened}"
    );
}

/// The strategies strategy_list names as unreadable are those strategy_show refuses in every version, in the list's
/// words; every strategy in its rows opens in one version at least.
#[test]
fn strategy_list_names_as_unreadable_the_strategies_no_version_of_which_opens() {
    let ask = |operation: &str, body: Value| -> Value {
        let (text, _) = call_body(&context("damaged"), operation, body.to_string().as_bytes());
        serde_json::from_str(&text).unwrap()
    };
    let every = ask("strategy_list", serde_json::json!({"archived": true}));
    let shown = |id: &Value, n: &Value| ask("strategy_show", serde_json::json!({"id": id, "n": n}));
    for row in every["unreadable"].as_array().unwrap() {
        let versions = ask("strategy_versions", serde_json::json!({"id": row["id"]}));
        let numbers = versions["rows"].as_array().cloned().unwrap_or_default();
        for n in numbers.iter().map(|v| &v["n"]).chain([&Value::Null]) {
            let detail = &shown(&row["id"], n)["detail"][0];
            assert_eq!(
                (&detail["code"], &detail["hint"]),
                (&row["code"], &row["hint"]),
                "{} {n}",
                row["id"]
            );
        }
    }
    for row in every["rows"].as_array().unwrap() {
        let versions = ask("strategy_versions", serde_json::json!({"id": row["id"]}));
        let mut numbers = versions["rows"].as_array().unwrap().iter().map(|v| &v["n"]);
        assert!(numbers.any(|n| shown(&row["id"], n)["n"] == *n), "{}", row["id"]);
    }
}
