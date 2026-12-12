//! The one IPC command the page may call: `op`, an operation by name with its request, answered with the operation's
//! result or its ErrorBody, as `POST /api/<name>` answers in the Python version.
//!
//! Nothing is ported yet, so every known operation fails with not_ported and an unknown one with unknown_operation,
//! the same ErrorBody `wq op` gives. When wq-service has its `call()`, `answer` hands the request to it instead.

use std::sync::OnceLock;

use serde_json::{Value, json};

/// The contract the page and the backend share: the operations come from its list.
const SNAPSHOT: &str = include_str!("../../frontend/contract/service-models.schema.json");

/// Bad arguments or input (the Python version's Exit.USAGE).
const USAGE: u8 = 2;

/// `invoke("op", {name, request})`: the operation's result, or its ErrorBody as the error. It runs off the IPC thread,
/// since a ported operation may compute for a while.
#[tauri::command]
pub async fn op(name: String, request: Value) -> Result<Value, Value> {
    tauri::async_runtime::spawn_blocking(move || answer(&name, request))
        .await
        .unwrap_or_else(|error| Err(failure("internal", format!("the operation stopped: {error}"), None)))
}

/// One operation's answer: the request must be a JSON object, as the Python version's HTTP layer reads a body.
pub fn answer(name: &str, request: Value) -> Result<Value, Value> {
    if !operations().iter().any(|o| o == name) {
        let message = format!("no operation {name}; the operations are listed by wequant schema");
        return Err(failure(
            "unknown_operation",
            message,
            Some("没有这个操作，操作名单见 wequant schema"),
        ));
    }
    let _request = match request {
        Value::Null => Value::Object(Default::default()),
        Value::Object(fields) => Value::Object(fields),
        _ => {
            let message = "the body is a JSON object of the request's fields".to_string();
            return Err(failure("wrong_type", message, None));
        }
    };
    let message = format!("operation {name} is not in the Rust version yet");
    Err(failure(
        "not_ported",
        message,
        Some("这个操作还没有移植到 Rust 版，请先用 Python 版（wequant）"),
    ))
}

/// A USAGE ErrorBody with one detail, field for field the Python model (and `wq op`).
fn failure(code: &str, message: String, hint: Option<&str>) -> Value {
    let detail = json!({"code": code, "message": message, "loc": [], "path": [], "position": null, "hint": hint});
    json!({"exit": USAGE, "name": "USAGE", "message": message, "detail": [detail], "complete": true})
}

/// The names of the snapshot's operations.
fn operations() -> &'static [String] {
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let snapshot: Value = serde_json::from_str(SNAPSHOT).expect("the snapshot is JSON");
        snapshot["operations"]
            .as_array()
            .expect("the snapshot lists operations")
            .iter()
            .map(|o| o["operation"].as_str().expect("an operation's name").to_string())
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_operation_is_not_ported_yet() {
        let error = answer("data_status", json!({})).unwrap_err();
        assert_eq!(error["exit"], 2);
        assert_eq!(error["name"], "USAGE");
        assert_eq!(error["detail"][0]["code"], "not_ported");
        assert_eq!(error["complete"], true);
    }

    #[test]
    fn an_unknown_operation_says_so() {
        let error = answer("no_such_op", json!({})).unwrap_err();
        assert_eq!(error["detail"][0]["code"], "unknown_operation");
    }

    #[test]
    fn a_request_must_be_an_object_or_nothing() {
        assert_eq!(
            answer("labels", json!([1])).unwrap_err()["detail"][0]["code"],
            "wrong_type"
        );
        assert_eq!(
            answer("labels", Value::Null).unwrap_err()["detail"][0]["code"],
            "not_ported"
        );
    }

    #[test]
    fn every_operation_of_the_contract_is_known() {
        assert!(operations().len() >= 87);
        assert!(operations().iter().any(|o| o == "strategy_import_preview"));
    }
}
