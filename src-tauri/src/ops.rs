//! The one IPC command the page may call for the operations: `op`, an operation by name with its request, answered
//! by wq-service with the operation's result or its ErrorBody, as `POST /api/<name>` answers in the Python version and
//! `wq op` answers in the terminal: unknown_operation for a name the contract does not list, wrong_type for a request
//! that is not a JSON object, the request's errors, then not_ported for an operation the Rust version does not
//! compute yet.

use serde_json::{Map, Value};
use wq_service::{ErrorBody, Exit};

/// `invoke("op", {name, request})`: the operation's result, or its ErrorBody as the error. It runs off the IPC thread,
/// since a ported operation may compute for a while.
#[tauri::command]
pub async fn op(name: String, request: Value) -> Result<Value, Value> {
    tauri::async_runtime::spawn_blocking(move || answer(&name, request))
        .await
        .unwrap_or_else(|error| Err(stopped(&error.to_string())))
}

/// One operation's answer. A null request is `{}`, as a blank HTTP body is; wq-service would refuse it as wrong_type.
pub fn answer(name: &str, request: Value) -> Result<Value, Value> {
    let request = if request.is_null() {
        Value::Object(Map::new())
    } else {
        request
    };
    wq_service::call(name, request)
}

/// The INTERNAL ErrorBody of an operation that stopped without an answer (it panicked), as the Python version reports
/// an operation's unexpected failure.
fn stopped(why: &str) -> Value {
    let body = ErrorBody::new(
        Exit::Internal,
        format!("the operation stopped: {why}"),
        Vec::new(),
        true,
    );
    serde_json::to_value(body).expect("an ErrorBody serializes")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_ported_operation_answers() {
        assert!(answer("labels", json!({})).unwrap()["error_codes"].is_array());
    }

    #[test]
    fn an_operation_not_in_the_rust_version_is_not_ported() {
        let error = answer("data_status", json!({})).unwrap_err();
        assert_eq!(
            (error["exit"].as_u64(), error["name"].as_str()),
            (Some(2), Some("USAGE"))
        );
        assert_eq!(error["detail"][0]["code"], "not_ported");
    }

    #[test]
    fn an_unknown_operation_says_so() {
        let error = answer("no_such_op", json!({})).unwrap_err();
        assert_eq!(error["detail"][0]["code"], "unknown_operation");
    }

    #[test]
    fn a_request_must_be_an_object() {
        let error = answer("labels", json!([1])).unwrap_err();
        assert_eq!(error["detail"][0]["code"], "wrong_type");
    }

    #[test]
    fn a_null_request_is_an_empty_one() {
        assert!(answer("labels", Value::Null).unwrap()["error_codes"].is_array());
    }

    #[test]
    fn an_operation_that_stopped_is_internal() {
        let error = stopped("panicked");
        assert_eq!(
            (error["exit"].as_u64(), error["name"].as_str()),
            (Some(70), Some("INTERNAL"))
        );
        assert_eq!(error["message"], "the operation stopped: panicked");
    }
}
