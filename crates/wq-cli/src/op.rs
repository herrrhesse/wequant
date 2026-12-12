//! One operation by name: the request read as the Python version reads it, then the operation, once it is ported.

use std::path::PathBuf;
use std::sync::OnceLock;

use serde_json::Value;

use crate::failure::Failure;

/// The contract both versions keep: the operations come from its list.
const SNAPSHOT: &str = include_str!("../../../frontend/contract/service-models.schema.json");

/// The request text as a JSON object ({} when empty), then the operation's result; nothing is ported yet, so a known
/// operation fails with not_ported and an unknown one with unknown_operation, both USAGE.
pub fn run(name: &str, request: &str, _home: Option<PathBuf>) -> Result<Value, Failure> {
    if !operations().iter().any(|o| o == name) {
        let message = format!("no operation {name}; the operations are listed by wequant schema");
        return Err(Failure::usage(
            "unknown_operation",
            message,
            Some("没有这个操作，操作名单见 wequant schema"),
        ));
    }
    let _request = body(request)?;
    let message = format!("operation {name} is not in the Rust version yet");
    Err(Failure::usage(
        "not_ported",
        message,
        Some("这个操作还没有移植到 Rust 版，请先用 Python 版（wequant）"),
    ))
}

/// The request as the Python version's HTTP layer reads a body: {} when empty, else a JSON object.
fn body(text: &str) -> Result<Value, Failure> {
    if text.trim().is_empty() {
        return Ok(Value::Object(Default::default()));
    }
    let found: Value = serde_json::from_str(text)
        .map_err(|error| Failure::usage("not_json", format!("the body is not JSON: {error}"), None))?;
    if !found.is_object() {
        let message = "the body is a JSON object of the request's fields".to_string();
        return Err(Failure::usage("wrong_type", message, None));
    }
    Ok(found)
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
        let failure = run("data_status", "{}", None).unwrap_err();
        assert_eq!((failure.exit, failure.code), (2, "not_ported"));
    }

    #[test]
    fn an_unknown_operation_is_named() {
        let failure = run("nothing", "{}", None).unwrap_err();
        assert_eq!(failure.code, "unknown_operation");
        assert!(failure.message.contains("nothing"));
    }

    #[test]
    fn a_body_that_is_not_a_json_object_is_refused_as_python_refuses_it() {
        assert_eq!(run("labels", "{", None).unwrap_err().code, "not_json");
        assert_eq!(run("labels", "[1]", None).unwrap_err().code, "wrong_type");
        assert_eq!(run("labels", "  ", None).unwrap_err().code, "not_ported");
    }

    #[test]
    fn the_error_body_has_the_python_fields() {
        let body = run("labels", "{}", None).unwrap_err().body();
        let keys: Vec<&str> = body.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(keys, ["complete", "detail", "exit", "message", "name"]);
        let detail: Vec<&str> = body["detail"][0]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(detail, ["code", "hint", "loc", "message", "path", "position"]);
        assert_eq!((body["exit"].as_u64(), body["name"].as_str()), (Some(2), Some("USAGE")));
    }
}
