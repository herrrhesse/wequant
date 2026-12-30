//! One operation by name, answered by wq-service as the Python version's HTTP layer answers it: the request read as
//! a body is read, checked as pydantic checks it, then the operation if it is ported (wq_service::call_body). The
//! answer is the text call_body writes, Python's bytes, handed out as it is.

use std::path::PathBuf;

use wq_service::{Context, Exit, call_body, folders};

/// The operation's result, or its ErrorBody, as text, and the exit: unknown_operation for a name the contract does not
/// list (before the body is read), not_json or wrong_type for a body that is not a JSON object ({} when blank), the
/// request's errors, then not_ported for an operation the Rust version does not compute yet.
pub fn run(name: &str, request: &[u8], context: &Context) -> (String, Exit) {
    call_body(context, name, request)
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
        app_settings: settings.clone().or_else(installed),
        settings,
        protected_dirs,
        ..Context::default()
    }
}

/// The settings file of the App installed on this computer, whether it is there or not (Tauri's app_config_dir).
fn installed() -> Option<PathBuf> {
    let set = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let config = match cfg!(windows) {
        true => set("APPDATA"),
        false => set("XDG_CONFIG_HOME").or_else(|| Some(std::env::home_dir()?.join(".config"))),
    };
    Some(config?.join("io.github.herrrhesse.wequant").join("settings.json"))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn answer(name: &str, request: &str) -> (Value, Exit) {
        let (text, exit) = run(name, request.as_bytes(), &Context::default());
        (serde_json::from_str(&text).unwrap(), exit)
    }

    fn failed(name: &str, request: &str) -> Value {
        answer(name, request).0
    }

    #[test]
    fn a_known_operation_is_not_ported_yet() {
        let (body, exit) = answer("fs_places", "{}");
        assert_eq!(exit.code(), 2);
        assert_eq!(body["detail"][0]["code"], "not_ported");
    }

    #[test]
    fn a_ported_operation_answers() {
        let (body, exit) = answer("labels", "");
        assert_eq!(exit, Exit::Ok);
        assert!(body["error_codes"].is_array());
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
        assert_eq!(failed("data_check", "[1]")["detail"][0]["code"], "wrong_type");
        assert_eq!(failed("fs_places", "  ")["detail"][0]["code"], "not_ported");
    }

    #[test]
    fn a_request_is_checked_before_it_is_not_ported() {
        let body = failed("data_bars", r#"{"codes": []}"#);
        assert_eq!(body["detail"][0]["code"], "out_of_range");
        assert_eq!(body["detail"][0]["loc"], json!(["codes"]));
    }
}
