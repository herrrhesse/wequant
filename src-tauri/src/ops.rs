//! The one IPC command the page may call for the operations: `op`, an operation by name with its request, answered
//! by wq-service with the operation's result or its ErrorBody, as `POST /api/<name>` answers in the Python version and
//! `wq op` answers in the terminal: unknown_operation for a name the contract does not list, wrong_type for a request
//! that is not a JSON object, the request's errors, then not_ported for an operation the Rust version does not
//! compute yet.

use std::path::PathBuf;

use serde_json::{Map, Value};
use tauri::{AppHandle, Manager};
use wq_service::{Context, ErrorBody, Exit, folders};

/// `invoke("op", {name, request})`: the operation's result, or its ErrorBody as the error. It runs off the IPC thread,
/// since a ported operation may compute for a while.
#[tauri::command]
pub async fn op(app: AppHandle, name: String, request: Value) -> Result<Value, Value> {
    let context = context(&app);
    tauri::async_runtime::spawn_blocking(move || answer(&context, &name, request))
        .await
        .unwrap_or_else(|error| Err(stopped(&error.to_string())))
}

/// What the operations know of the app: the default data root (WeQuant in the user's home folder, which no sync
/// service takes over as it may take Documents), its settings file, and its own folders, which an uninstall, an update
/// or a cleanup may delete, so never a data root (inside_app_folder): data, local data, config, cache, logs, and the
/// program's own folder. It names no data root, so the settings' choice or the default decides.
pub fn context(app: &AppHandle) -> Context {
    let paths = app.path();
    let own = [
        paths.app_data_dir(),
        paths.app_local_data_dir(),
        paths.app_config_dir(),
        paths.app_cache_dir(),
        paths.app_log_dir(),
    ];
    let program = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(PathBuf::from));
    Context {
        default_home: paths.home_dir().ok().map(|home| home.join(folders::DEFAULT_HOME)),
        settings: paths.app_config_dir().ok().map(|config| config.join("settings.json")),
        protected_dirs: own.into_iter().filter_map(Result::ok).chain(program).collect(),
        ..Context::default()
    }
}

/// One operation's answer. A null request is `{}`, as a blank HTTP body is; wq-service would refuse it as wrong_type.
pub fn answer(context: &Context, name: &str, request: Value) -> Result<Value, Value> {
    let request = if request.is_null() {
        Value::Object(Map::new())
    } else {
        request
    };
    wq_service::call_in(context, name, request)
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
        assert!(answer(&Context::default(), "labels", json!({})).unwrap()["error_codes"].is_array());
    }

    #[test]
    fn an_operation_not_in_the_rust_version_is_not_ported() {
        let error = answer(&Context::default(), "data_status", json!({})).unwrap_err();
        assert_eq!(
            (error["exit"].as_u64(), error["name"].as_str()),
            (Some(2), Some("USAGE"))
        );
        assert_eq!(error["detail"][0]["code"], "not_ported");
    }

    #[test]
    fn an_unknown_operation_says_so() {
        let error = answer(&Context::default(), "no_such_op", json!({})).unwrap_err();
        assert_eq!(error["detail"][0]["code"], "unknown_operation");
    }

    #[test]
    fn a_request_must_be_an_object() {
        let error = answer(&Context::default(), "labels", json!([1])).unwrap_err();
        assert_eq!(error["detail"][0]["code"], "wrong_type");
    }

    #[test]
    fn a_null_request_is_an_empty_one() {
        assert!(answer(&Context::default(), "labels", Value::Null).unwrap()["error_codes"].is_array());
    }

    /// Tauri reads a command's arguments with serde_json, which refuses 128 levels or more unless a crate turns on
    /// its unbounded_depth feature; only the build tools do (cargo_metadata, through tauri-utils). A deep request is
    /// refused there, before wq-service's own limit (pyjson::MAX_DEPTH).
    #[test]
    fn the_app_s_json_reader_keeps_its_depth_limit() {
        let deep = |n: usize| format!("{}{}", "[".repeat(n), "]".repeat(n));
        assert!(serde_json::from_str::<Value>(&deep(127)).is_ok());
        assert!(serde_json::from_str::<Value>(&deep(128)).is_err());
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
