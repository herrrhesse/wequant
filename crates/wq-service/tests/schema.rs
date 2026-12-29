//! The contract: frontend/contract/app-models.schema.json, which the frontend's types are generated from, is the answer
//! of the operation schema (`wq op schema`).

use std::collections::BTreeSet;
use std::path::Path;

use wq_service::operations::OPERATIONS;
use wq_service::{Context, call_body, schema};

#[test]
fn the_frontend_s_file_is_the_schema_the_app_answers() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../frontend/contract/app-models.schema.json");
    let written = call_body(&Context::default(), "schema", b"{}").0 + "\n";
    if std::env::var_os("WQ_SERVICE_BLESS").is_some() {
        std::fs::write(&path, &written).unwrap();
    }
    let found = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        found == written,
        "{} is not the App's schema; rewrite it: WQ_SERVICE_BLESS=1 cargo test -p wq-service --test schema",
        path.display()
    );
}

/// Every model is used by an operation or is ErrorBody's, and every model used is defined.
#[test]
fn the_models_are_those_the_operations_use() {
    let defs = schema::defs();
    let mut reached = BTreeSet::new();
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
    assert_eq!(reached, defs.keys().cloned().collect());
}
