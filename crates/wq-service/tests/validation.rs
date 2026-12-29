//! Requests at the edges of what a number may be, and the names labels gives to everything the other operations answer.
//! What the usual slips in a request are told is in answers.rs.

mod common;

use serde_json::{Value, json};
use wq_core::account::{Day, Ledger};
use wq_core::analytics::{MetricSpec, Reason, Records, compute_metrics};
use wq_service::{Context, Exit, call_body};

/// A context whose data root is an empty folder.
fn empty_home(test: &str) -> Context {
    let home = common::folder(test);
    std::fs::create_dir_all(&home).unwrap();
    Context {
        home: Some(home),
        ..Context::default()
    }
}

#[test]
fn a_number_of_years_beyond_64_bits_is_told_the_choices() {
    let context = empty_home("validation-years");
    for operation in ["data_build", "data_build_estimate", "setup_save"] {
        for years in ["9223372036854775808", "-9223372036854775809"] {
            let (answer, exit) = call_body(&context, operation, format!("{{\"years\": {years}}}").as_bytes());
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
/// tree, which is never read.
#[test]
fn an_int_beyond_any_float_is_never_read_as_nothing() {
    let digits = "1".to_string() + &"0".repeat(400);
    let context = empty_home("validation-ints");
    let format = |form: &str| {
        let body = format!("{{\"forms\": [{form}]}}");
        let (answer, _) = call_body(&context, "formula_format", body.as_bytes());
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
    let (_, exit) = call_body(&context, "strategy_validate", body.as_bytes());
    assert_eq!(exit, Exit::Ok);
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

/// The labels answer's table has exactly one name for code.
fn assert_named(table: &str, code: &str) {
    let (answer, _) = call_body(&Context::default(), "labels", b"{}");
    let labels: Value = serde_json::from_str(&answer).unwrap();
    let entries = labels[table].as_array().unwrap().iter();
    let names: Vec<&str> = entries
        .filter(|entry| entry["code"] == code)
        .map(|entry| entry["label"].as_str().unwrap())
        .collect();
    assert!(names.len() == 1 && !names[0].is_empty(), "{table} {code}: {names:?}");
}

/// What the merge writes to data_issues is shown by the names labels gives.
#[test]
fn labels_names_the_kind_and_the_action_of_every_row_the_merge_adds() {
    for (kind, _, action) in wq_data::merge::flags::KINDS {
        assert_named("issue_kinds", kind);
        assert_named("issue_actions", action);
    }
}

/// A run's metrics are shown by the names labels gives: each metric, its unit, and why it has no value.
#[test]
fn labels_names_every_metric_its_unit_and_why_it_has_none() {
    let day = |row| Day {
        row,
        equity: 1.0,
        cash: 1.0,
        bought: 0.0,
        sold: 0.0,
    };
    let ledger = Ledger {
        daily: vec![day(0), day(1)],
        ..Ledger::default()
    };
    let run = Records {
        dates: &[0, 1],
        ledger: &ledger,
        benchmark: None,
    };
    for (name, metric) in compute_metrics(&run, &MetricSpec::default()).unwrap() {
        assert_named("metrics", name);
        assert_named("units", metric.unit.name());
    }
    for reason in Reason::ALL {
        assert_named("metric_reasons", reason.name());
    }
}

/// What strategy_validate finds wrong in a strategy: null where it is valid.
fn said_of(context: &Context, strategy: &Value) -> Value {
    let (answer, exit) = call_body(
        context,
        "strategy_validate",
        json!({"strategy": strategy}).to_string().as_bytes(),
    );
    let answer: Value = serde_json::from_str(&answer).unwrap();
    if exit == Exit::Ok {
        Value::Null
    } else {
        answer["detail"][0].clone()
    }
}

fn answer(context: &Context, operation: &str) -> Value {
    serde_json::from_str(&call_body(context, operation, b"{}").0).unwrap()
}

#[test]
fn every_template_and_every_whole_example_is_a_valid_strategy() {
    let context = empty_home("validation-templates");
    let templates = answer(&context, "strategy_templates");
    for template in templates["rows"].as_array().unwrap() {
        assert_eq!(
            said_of(&context, &template["strategy"]),
            Value::Null,
            "{}",
            template["id"]
        );
    }
    let reference = answer(&context, "strategy_code_reference");
    for example in reference["examples"].as_array().unwrap() {
        let strategy: Value = serde_json::from_str(example["code"].as_str().unwrap()).unwrap();
        assert_eq!(said_of(&context, &strategy), Value::Null, "{}", example["id"]);
    }
}

/// The code reference names the fields a strategy has, and each of its examples can be put into a strategy, at most
/// with another field it needs.
#[test]
fn the_code_reference_is_of_the_fields_a_strategy_has() {
    let context = empty_home("validation-reference");
    let reference = answer(&context, "strategy_code_reference");
    let mut named = Vec::new();
    for field in reference["fields"].as_array().unwrap() {
        let (path, example) = (field["path"].as_str().unwrap(), field["example"].as_str().unwrap());
        let added = match path.split_once('.') {
            None if !path.ends_with("[]") => {
                named.push(path);
                format!("{{{example}}}")
            }
            Some((part @ ("pool" | "sell"), field)) if !field.contains('.') => {
                format!("{{\"{part}\": {{{example}}}}}")
            }
            _ => continue,
        };
        let mut strategy = json!({"top_n": 10, "factors": [{"name": "收盘价", "expr": {"text": "C"}}]});
        let added: Value = serde_json::from_str(&added).unwrap();
        strategy
            .as_object_mut()
            .unwrap()
            .extend(added.as_object().unwrap().clone());
        let said = said_of(&context, &strategy);
        assert!(said.is_null() || said["code"] == "requires", "{path}: {said}");
    }
    let schema = answer(&context, "strategy_schema");
    let mut fields: Vec<&str> = schema["strategy"]["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    fields.sort_unstable();
    named.sort_unstable();
    assert_eq!(named, fields);
}
