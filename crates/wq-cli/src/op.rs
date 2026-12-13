//! One operation by name, answered by wq-service as the Python version's HTTP layer answers it: the request read as
//! a body is read, checked as pydantic checks it, then the operation if it is ported (wq_service::call).

use std::path::PathBuf;

use serde_json::{Value, json};
use wq_service::{Context, call_in, folders, is_operation, parse_request};

/// The operation's result, or its ErrorBody: unknown_operation for a name the contract does not list (before the
/// body is read), not_json or wrong_type for a body that is not a JSON object ({} when blank), the request's errors,
/// then not_ported for an operation the Rust version does not compute yet.
pub fn run(name: &str, request: &[u8], context: &Context) -> Result<Value, Value> {
    if !is_operation(name) {
        return call_in(context, name, json!({}));
    }
    call_in(context, name, parse_request(request)?)
}

/// What `wq op` tells the operations: the data root --home names, else $WEQUANT_HOME's, else the App's default in the
/// user's home folder; the settings file and the folders refused as data roots, as the App passes its own.
pub fn context(home: Option<PathBuf>, settings: Option<PathBuf>, protected_dirs: Vec<PathBuf>) -> Context {
    let environment = std::env::var_os("WEQUANT_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    Context {
        home_from_environment: home.is_none() && environment.is_some(),
        home: home.or(environment),
        default_home: std::env::home_dir().map(|home| home.join(folders::DEFAULT_HOME)),
        settings,
        protected_dirs,
    }
}

/// The exit code of an answer: 0, or the ErrorBody's.
pub fn exit_of(answer: &Result<Value, Value>) -> u8 {
    match answer {
        Ok(_) => 0,
        Err(body) => body["exit"].as_u64().and_then(|e| u8::try_from(e).ok()).unwrap_or(70),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed(name: &str, request: &str) -> Value {
        run(name, request.as_bytes(), &Context::default()).unwrap_err()
    }

    #[test]
    fn a_known_operation_is_not_ported_yet() {
        let answer = run("data_status", b"{}", &Context::default());
        assert_eq!(exit_of(&answer), 2);
        assert_eq!(answer.unwrap_err()["detail"][0]["code"], "not_ported");
    }

    #[test]
    fn a_ported_operation_answers() {
        let answer = run("labels", b"", &Context::default());
        assert_eq!(exit_of(&answer), 0);
        assert!(answer.unwrap()["error_codes"].is_array());
    }

    #[test]
    fn an_unknown_operation_is_named() {
        let body = failed("nothing", "{");
        assert_eq!(body["detail"][0]["code"], "unknown_operation");
        assert!(body["message"].as_str().unwrap().contains("nothing"));
    }

    #[test]
    fn a_body_that_is_not_a_json_object_is_refused_as_python_refuses_it() {
        let body = failed("labels", "nope");
        assert_eq!(body["detail"][0]["code"], "not_json");
        assert_eq!(
            body["message"],
            "the body is not JSON: Expecting value: line 1 column 1 (char 0)"
        );
        assert_eq!(failed("labels", "[1]")["detail"][0]["code"], "wrong_type");
        assert_eq!(failed("data_build", "[1]")["detail"][0]["code"], "wrong_type");
        assert_eq!(failed("data_status", "  ")["detail"][0]["code"], "not_ported");
    }

    #[test]
    fn a_request_is_checked_before_it_is_not_ported() {
        let body = failed("data_bars", r#"{"codes": []}"#);
        assert_eq!(body["detail"][0]["code"], "out_of_range");
        assert_eq!(body["detail"][0]["loc"], json!(["codes"]));
    }

    #[test]
    fn the_error_body_has_the_python_fields() {
        let body = failed("data_status", "{}");
        let mut keys: Vec<&str> = body.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["complete", "detail", "exit", "message", "name"]);
        let mut detail: Vec<&str> = body["detail"][0]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        detail.sort_unstable();
        assert_eq!(detail, ["code", "hint", "loc", "message", "path", "position"]);
        assert_eq!((body["exit"].as_u64(), body["name"].as_str()), (Some(2), Some("USAGE")));
    }
}
