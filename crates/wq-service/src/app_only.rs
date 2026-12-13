//! What only the App has beside the Python version's contract, each item with why. All the rest is the Python
//! version's byte for byte: tests/schema.rs holds the schema without these items to the snapshot, tests/validation.rs
//! the labels answer, and both check that Python has none of them. frontend/contract/app-models.schema.json is the
//! schema of the App's own operations, for the frontend.

use std::collections::BTreeSet;

use indexmap::IndexMap;

use crate::json::{JsonValue, Object};
use crate::models::ServiceSchema;

/// Operations only the App has.
pub const OPERATIONS: &[(&str, &str)] = &[(
    "folder_check",
    "what a folder holds before it becomes the data root: the App picks folders with the system's dialog, not fs_list",
)];

/// Error codes only the App gives.
pub const ERROR_CODES: &[(&str, &str)] = &[
    (
        "python_data_root",
        "the App cannot read the Python version's data (folder_check, data_use_home)",
    ),
    (
        "inside_app_folder",
        "an uninstall, an update or a cleanup may delete the App's own folders (folder_check, data_use_home)",
    ),
];

/// Version reasons only the App writes.
pub const VERSION_REASONS: &[(&str, &str)] = &[
    (
        "refill",
        "only the App fills a version's empty cells from the raw layer",
    ),
    (
        "rederive",
        "only the App recomputes the derived data with the overrides file",
    ),
];

/// Answers the App gives where the Python version answers otherwise, each by its error code with why.
pub const DIFFERENT_ANSWERS: &[(&str, &str)] = &[(
    "not_json",
    "a body nesting deeper than 1000 levels (wq_service::pyjson::MAX_DEPTH): json.loads reads 9,996 levels and fails \
     past them with a plain-text 500; the App refuses past 1000 so that reading, checking and dropping a request stay \
     well within a 2 MB stack",
)];

/// Issue kinds only the App records: its merge flags or skips rows where the Python merge stops for a decision, and only
/// it refills empty cells from the raw layer (wq_store::roles::APP_ISSUE_KINDS, with their levels).
pub fn issue_kinds() -> impl Iterator<Item = &'static str> {
    wq_store::roles::APP_ISSUE_KINDS.iter().map(|(kind, _)| *kind)
}

const APP_TITLE: &str = "WeQuant App models";
const APP_DESCRIPTION: &str = "The operations only the desktop App has, beside service-models.schema.json, and the \
                               models only they use. From: WQ_SERVICE_BLESS=1 cargo test -p wq-service --test schema";

/// The schema document in two: the Python version's, and the App's own operations with the models only they use.
pub fn split(document: &ServiceSchema) -> (ServiceSchema, ServiceSchema) {
    let (ours, theirs): (Vec<_>, Vec<_>) = document
        .operations
        .iter()
        .cloned()
        .partition(|o| OPERATIONS.iter().any(|(name, _)| *name == o.operation));
    let roots = |operations: &[crate::models::OperationModels]| -> Vec<String> {
        operations
            .iter()
            .flat_map(|o| [o.request.clone(), o.result.clone()])
            .collect()
    };
    let python_models = reached(&document.defs, roots(&theirs).into_iter().chain(["ErrorBody".into()]));
    let app_models: BTreeSet<String> = reached(&document.defs, roots(&ours))
        .difference(&python_models)
        .cloned()
        .collect();
    let defs = |app: bool| -> IndexMap<String, JsonValue> {
        document
            .defs
            .iter()
            .filter(|(name, _)| app_models.contains(*name) == app)
            .map(|(name, schema)| (name.clone(), schema.clone()))
            .collect()
    };
    let python = ServiceSchema {
        operations: theirs,
        defs: defs(false),
        ..document.clone()
    };
    let app = ServiceSchema {
        title: APP_TITLE.into(),
        description: APP_DESCRIPTION.into(),
        operations: ours,
        defs: defs(true),
        ..document.clone()
    };
    (python, app)
}

/// The models roots refer to, at any depth, roots included.
fn reached(defs: &IndexMap<String, JsonValue>, roots: impl IntoIterator<Item = String>) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut todo: Vec<String> = roots.into_iter().collect();
    while let Some(name) = todo.pop() {
        if let Some(schema) = defs.get(&name)
            && found.insert(name)
        {
            references(schema, &mut todo);
        }
    }
    found
}

fn references(value: &JsonValue, into: &mut Vec<String>) {
    match value {
        JsonValue::String(text) => into.extend(text.strip_prefix("#/$defs/").map(String::from)),
        JsonValue::Array(items) => items.iter().for_each(|item| references(item, into)),
        JsonValue::Object(object) => object.values().for_each(|item| references(item, into)),
        _ => {}
    }
}

/// A labels answer without the App's issue kinds, error codes and version reasons: the Python version's.
pub fn python_labels(mut answer: JsonValue) -> JsonValue {
    if let Some(object) = answer.as_object_mut() {
        let codes = |items: &[(&'static str, &str)]| items.iter().map(|(code, _)| *code).collect::<Vec<_>>();
        drop_codes(object, "issue_kinds", &issue_kinds().collect::<Vec<_>>());
        drop_codes(object, "error_codes", &codes(ERROR_CODES));
        drop_codes(object, "version_reasons", &codes(VERSION_REASONS));
    }
    answer
}

fn drop_codes(object: &mut Object, key: &str, codes: &[&str]) {
    if let Some(JsonValue::Array(entries)) = object.get_mut(key) {
        entries.retain(|entry| {
            let code = entry.get("code").and_then(JsonValue::as_str);
            !codes.iter().any(|item| Some(*item) == code)
        });
    }
}
