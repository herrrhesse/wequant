//! The contract: without what only the App has (wq_service::app_only), the schema document is
//! frontend/contract/service-models.schema.json (written by the Python version: uv run wequant schema --json) byte for
//! byte once serialized; the snapshot has none of the App's items, and frontend/contract/app-models.schema.json is the
//! schema of the App's own operations, and of the models it adds fields to or answers a field of with null.

use std::path::Path;

use wq_service::app_only;
use wq_service::json::JsonValue;
use wq_service::models::ServiceSchema;
use wq_service::operations::OPERATIONS;
use wq_service::schema;

const SNAPSHOT: &str = include_str!("../../../frontend/contract/service-models.schema.json");
const APP_FILE: &str = "../../frontend/contract/app-models.schema.json";

fn snapshot() -> JsonValue {
    JsonValue::parse(SNAPSHOT).expect("the snapshot is JSON")
}

/// The Rust schema document in two: the Python version's part, and the App's own.
fn parts() -> (ServiceSchema, ServiceSchema) {
    app_only::split(&schema::document())
}

fn is_app_s(operation: &str) -> bool {
    app_only::OPERATIONS.iter().any(|(name, _)| *name == operation)
}

#[test]
fn the_schema_without_the_app_s_items_is_the_snapshot_s_byte_for_byte() {
    let python = parts().0;
    let typed: Vec<&str> = python.operations.iter().map(|o| o.operation.as_str()).collect();
    assert_eq!(JsonValue::of(&python).to_json(), cut(&snapshot(), &typed).to_json());
}

/// The snapshot with only the operations named and the models they reach (ErrorBody too), in its own order: the
/// part of it a Rust version that has types for those operations writes.
fn cut(snapshot: &JsonValue, operations: &[&str]) -> JsonValue {
    let mut cut = snapshot.as_object().unwrap().clone();
    let kept: Vec<JsonValue> = snapshot
        .get("operations")
        .and_then(JsonValue::as_array)
        .unwrap()
        .iter()
        .filter(|o| operations.contains(&o.get("operation").and_then(JsonValue::as_str).unwrap()))
        .cloned()
        .collect();
    let models = snapshot.get("$defs").and_then(JsonValue::as_object).unwrap();
    let mut reached = std::collections::BTreeSet::new();
    let mut todo: Vec<String> = kept
        .iter()
        .flat_map(|o| ["request", "result"].map(|k| o.get(k).and_then(JsonValue::as_str).unwrap().to_string()))
        .chain(["ErrorBody".to_string()])
        .collect();
    while let Some(name) = todo.pop() {
        if reached.insert(name.clone()) {
            let text = models[&name].to_json();
            for part in text.split("\"#/$defs/").skip(1) {
                todo.push(part.split('"').next().unwrap().to_string());
            }
        }
    }
    let defs = models.iter().filter(|(name, _)| reached.contains(*name));
    cut.insert("operations".into(), JsonValue::Array(kept));
    cut.insert(
        "$defs".into(),
        JsonValue::Object(defs.map(|(k, v)| (k.clone(), v.clone())).collect()),
    );
    JsonValue::Object(cut)
}

#[test]
fn the_snapshot_has_none_of_the_app_s_operations_models_and_fields() {
    let snapshot = snapshot();
    let listed = snapshot.get("operations").and_then(JsonValue::as_array).unwrap();
    let models = snapshot.get("$defs").and_then(JsonValue::as_object).unwrap();
    let (_, app) = parts();
    for (name, _) in app_only::OPERATIONS {
        assert!(!listed.iter().any(|o| *o.get("operation").unwrap() == *name), "{name}");
    }
    let extended = app_only::FIELDS.iter().chain(app_only::NULLABLE);
    let extended: Vec<&str> = extended.map(|(model, ..)| *model).collect();
    for name in app.defs.keys() {
        assert_eq!(models.contains_key(name), extended.contains(&name.as_str()), "{name}");
    }
    let has = |schema: &JsonValue, field: &str| schema.get("properties").unwrap().get(field).is_some();
    for (model, field, _) in app_only::FIELDS {
        assert!(!has(&models[*model], field), "{model}.{field}");
        assert!(has(&app.defs[*model], field), "{model}.{field}");
    }
    let takes_null = |schema: &JsonValue, field: &str| {
        let field = schema.get("properties").unwrap().get(field).unwrap();
        field.to_json().contains(r#"{"type":"null"}"#)
    };
    for (model, field, _) in app_only::NULLABLE {
        assert!(!takes_null(&models[*model], field), "{model}.{field}");
        assert!(takes_null(&app.defs[*model], field), "{model}.{field}");
    }
}

#[test]
fn every_app_only_operation_is_one_the_app_has() {
    let (_, app) = parts();
    let names: Vec<&str> = app.operations.iter().map(|o| o.operation.as_str()).collect();
    let listed: Vec<&str> = app_only::OPERATIONS.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, listed);
}

/// The file the frontend generates the App's types from; WQ_SERVICE_BLESS=1 rewrites it.
#[test]
fn the_app_s_schema_file_is_the_app_s_operations_and_their_models() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(APP_FILE);
    let written = JsonValue::of(&parts().1).to_json() + "\n";
    if std::env::var("WQ_SERVICE_BLESS").is_ok_and(|v| v == "1") {
        std::fs::write(&path, &written).unwrap();
    }
    let found = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        found == written,
        "{} is not the App's schema; rewrite it: WQ_SERVICE_BLESS=1 cargo test -p wq-service --test schema",
        path.display()
    );
}

#[test]
fn every_model_has_the_snapshot_schema_byte_for_byte() {
    let snapshot = snapshot();
    let mut differ = Vec::new();
    let python_defs = snapshot.get("$defs").and_then(JsonValue::as_object).unwrap();
    for (name, rust) in &parts().0.defs {
        match python_defs.get(name) {
            None => differ.push(format!("{name}: not in the snapshot")),
            Some(python) if rust.to_json() != python.to_json() => differ.push(format!(
                "{name}{}:\n  rust:   {rust}\n  python: {python}",
                if rust == python {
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
    let document = JsonValue::of(&parts().0);
    let operations = document.get("operations").and_then(JsonValue::as_array).unwrap();
    for rust in operations {
        let name = rust.get("operation").unwrap();
        let python = listed
            .iter()
            .find(|p| p.get("operation").unwrap() == name)
            .expect("the snapshot lists it");
        assert_eq!(rust.to_json(), python.to_json(), "{name}");
    }
    // in the snapshot's order
    let order: Vec<&str> = listed
        .iter()
        .map(|p| p.get("operation").and_then(JsonValue::as_str).unwrap())
        .filter(|name| OPERATIONS.iter().any(|o| o.name == *name))
        .collect();
    let rust: Vec<&str> = OPERATIONS
        .iter()
        .map(|o| o.name)
        .filter(|name| !is_app_s(name))
        .collect();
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
        .filter(|name| !is_app_s(name))
        .chain(wq_service::operations::UNTYPED.iter().copied())
        .collect();
    ours.sort_unstable();
    let mut all = listed.clone();
    all.sort_unstable();
    assert_eq!(ours, all);
}
