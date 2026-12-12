//! The contract: every model the Rust version defines has the JSON Schema of frontend/contract/service-models.schema.json
//! (written by the Python version: uv run wequant schema --json), byte for byte once serialized, and every operation it
//! lists has the snapshot's request and result models.

use wq_service::json::JsonValue;
use wq_service::operations::OPERATIONS;
use wq_service::schema;

const SNAPSHOT: &str = include_str!("../../../frontend/contract/service-models.schema.json");

fn snapshot() -> JsonValue {
    JsonValue::parse(SNAPSHOT).expect("the snapshot is JSON")
}

#[test]
fn every_model_has_the_snapshot_schema_byte_for_byte() {
    let snapshot = snapshot();
    let mut differ = Vec::new();
    let python_defs = snapshot.get("$defs").and_then(JsonValue::as_object).unwrap();
    for (name, rust) in schema::defs() {
        let rust = schema::public(rust);
        match python_defs.get(name) {
            None => differ.push(format!("{name}: not in the snapshot")),
            Some(python) if rust.to_json() != python.to_json() => differ.push(format!(
                "{name}{}:\n  rust:   {rust}\n  python: {python}",
                if &rust == python {
                    " (same value, other key order)"
                } else {
                    ""
                },
            )),
            Some(_) => {}
        }
    }
    assert!(
        differ.is_empty(),
        "{} models differ:\n{}",
        differ.len(),
        differ.join("\n")
    );
}

#[test]
fn every_operation_has_the_snapshot_models_and_route() {
    let snapshot = snapshot();
    let listed = snapshot.get("operations").and_then(JsonValue::as_array).unwrap();
    let document = JsonValue::of(&schema::document());
    let operations = document.get("operations").and_then(JsonValue::as_array).unwrap();
    for (o, rust) in OPERATIONS.iter().zip(operations) {
        let python = listed
            .iter()
            .find(|p| *p.get("operation").unwrap() == o.name)
            .expect("the snapshot lists it");
        assert_eq!(rust.to_json(), python.to_json(), "{}", o.name);
    }
    // in the snapshot's order
    let order: Vec<&str> = listed
        .iter()
        .map(|p| p.get("operation").and_then(JsonValue::as_str).unwrap())
        .filter(|name| OPERATIONS.iter().any(|o| o.name == *name))
        .collect();
    let rust: Vec<&str> = OPERATIONS.iter().map(|o| o.name).collect();
    assert_eq!(rust, order);
}

#[test]
fn the_models_are_those_the_operations_use() {
    // every model is reachable from an operation or ErrorBody, and every model they reach is defined
    let defs = schema::defs();
    let mut reached = std::collections::BTreeSet::new();
    let mut todo: Vec<String> = OPERATIONS
        .iter()
        .flat_map(|o| [(o.request)().into_owned(), (o.result)().into_owned()])
        .chain(["ErrorBody".to_string()])
        .collect();
    while let Some(name) = todo.pop() {
        if reached.insert(name.clone()) {
            let text = defs[&name].to_json();
            for part in text.split("\"#/$defs/").skip(1) {
                todo.push(part.split('"').next().unwrap().to_string());
            }
        }
    }
    let defined: std::collections::BTreeSet<String> = defs.keys().cloned().collect();
    assert_eq!(reached, defined);
}

#[test]
fn the_typed_and_untyped_operations_are_the_contract_s() {
    let snapshot = snapshot();
    let listed: Vec<&str> = snapshot
        .get("operations")
        .and_then(JsonValue::as_array)
        .unwrap()
        .iter()
        .map(|p| p.get("operation").and_then(JsonValue::as_str).unwrap())
        .collect();
    let mut ours: Vec<&str> = OPERATIONS
        .iter()
        .map(|o| o.name)
        .chain(wq_service::operations::UNTYPED.iter().copied())
        .collect();
    ours.sort_unstable();
    let mut all = listed.clone();
    all.sort_unstable();
    assert_eq!(ours, all);
}
