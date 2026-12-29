//! The IPC commands the page may call for the operations. `op` is an operation by name with its request, answered
//! by wq-service with the operation's result or its ErrorBody, as `POST /api/<name>` answers in the Python version and
//! `wq op` answers in the terminal: unknown_operation for a name the contract does not list, wrong_type for a request
//! that is not a JSON object, the request's errors, then not_ported for an operation the Rust version does not
//! compute yet.
//!
//! The page gets the answer's text as wq-service writes it (call_text), the bytes the Python version sends: its keys
//! in the models' order, which the page shows some maps in (a delisting's counts, a run's metrics). Read into a
//! serde_json Value on the way, they would come out sorted.
//!
//! `op_unwanted` says that the page does not wait for a call any more, as once the user has changed the strategy a
//! screen is of: what only computes stops then, instead of keeping the computer busy for an answer nobody reads.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Map, Value};
use tauri::ipc::Response;
use tauri::{AppHandle, Manager, Runtime, State};
use wq_service::jobs::Queue;
use wq_service::{Context, ErrorBody, Exit, folders};

use crate::log;

/// The calls under way that the page may give up, by the number it gave each.
#[derive(Default)]
pub struct Calls(Mutex<HashMap<u64, Arc<AtomicBool>>>);

impl Calls {
    /// A call begins: what is set once nobody waits for it.
    fn begin(&self, call: u64) -> Arc<AtomicBool> {
        let unwanted = Arc::new(AtomicBool::new(false));
        self.calls().insert(call, unwanted.clone());
        unwanted
    }

    fn end(&self, call: u64) {
        self.calls().remove(&call);
    }

    /// Nothing for a call that is answered already.
    fn give_up(&self, call: u64) {
        if let Some(unwanted) = self.calls().get(&call) {
            unwanted.store(true, Ordering::Relaxed);
        }
    }

    fn calls(&self) -> std::sync::MutexGuard<'_, HashMap<u64, Arc<AtomicBool>>> {
        self.0.lock().expect("nothing panics with the calls")
    }
}

/// `invoke("op_unwanted", {call})`: the page does not wait any more for the answer of the op it gave this number.
#[tauri::command]
pub fn op_unwanted(calls: State<'_, Calls>, call: u64) {
    calls.give_up(call);
}

/// `invoke("op", {name, request, call})`, call being the page's number for it if it may give it up (op_unwanted), another
/// each time: the result's JSON text as raw bytes (an ArrayBuffer in the page), or the
/// ErrorBody's JSON text as the error (a string in the page). It runs off the IPC thread, since a ported operation
/// may compute for a while.
///
/// Raw bytes rather than a String: a String would be written into JSON a second time (each quote escaped) and read
/// twice, by Tauri's script and then by the page, which for a long answer (a run's daily rows) costs the most. Tauri
/// writes an error as JSON, so the ErrorBody comes as a string; it is short.
#[tauri::command]
pub async fn op<R: Runtime>(
    app: AppHandle<R>,
    name: String,
    request: Value,
    call: Option<u64>,
) -> Result<Response, String> {
    let calls = app.state::<Calls>();
    let context = Context {
        unwanted: call.map(|call| calls.begin(call)),
        ..context(&app)
    };
    #[cfg(feature = "screens")]
    crate::screens::asked(&name, &context);
    let operation = name.clone();
    let (text, exit) = tauri::async_runtime::spawn_blocking(move || answer(&context, &name, request))
        .await
        .unwrap_or_else(|error| stopped(&error.to_string()));
    if let Some(call) = call {
        calls.end(call);
    }
    match exit {
        Exit::Ok => Ok(Response::new(text.into_bytes())),
        _ => {
            log::failed(&operation, &text);
            Err(text)
        }
    }
}

/// What the operations know of the app: the default data root (WeQuant in the user's home folder, which no sync
/// service takes over as it may take Documents), its settings file, and its own folders, which an uninstall, an update
/// or a cleanup may delete, so never a data root (inside_app_folder): data, local data, config, cache, logs, and the
/// program's own folder; and the queue of background jobs, which run() opens (a test's app has none, and writes none
/// of its jobs into the user's config folder). It names no data root, so the settings' choice or the default decides.
pub fn context<R: Runtime>(app: &AppHandle<R>) -> Context {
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
        settings: settings(app),
        protected_dirs: own.into_iter().filter_map(Result::ok).chain(program).collect(),
        jobs: app.try_state::<Arc<Queue>>().map(|queue| queue.inner().clone()),
        ..Context::default()
    }
}

/// The App's settings file; the jobs' records are beside it.
pub fn settings<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
    let config = app.path().app_config_dir().ok()?;
    Some(config.join("settings.json"))
}

/// One operation's answer: its JSON text, the result's or the ErrorBody's, and its exit. A null request is `{}`, as a
/// blank HTTP body is; wq-service would refuse it as wrong_type.
pub fn answer(context: &Context, name: &str, request: Value) -> (String, Exit) {
    let request = if request.is_null() {
        Value::Object(Map::new())
    } else {
        request
    };
    wq_service::call_text(context, name, request)
}

/// The INTERNAL ErrorBody of an operation that stopped without an answer (it panicked), as the Python version reports
/// an operation's unexpected failure.
fn stopped(why: &str) -> (String, Exit) {
    let body = ErrorBody::new(
        Exit::Internal,
        format!("the operation stopped: {why}"),
        Vec::new(),
        true,
    );
    (body.to_json(), Exit::Internal)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponseBody};
    use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets};
    use tauri::webview::InvokeRequest;
    use tauri::{App, WebviewWindow, WebviewWindowBuilder};
    use wq_service::json::JsonValue;

    use super::*;

    /// The answer read back, and its exit.
    fn read(name: &str, request: Value) -> (Value, Exit) {
        let (text, exit) = answer(&Context::default(), name, request);
        (serde_json::from_str(&text).expect("the answer is JSON"), exit)
    }

    #[test]
    fn a_ported_operation_answers() {
        let (labels, exit) = read("labels", json!({}));
        assert_eq!(exit, Exit::Ok);
        assert!(labels["error_codes"].is_array());
    }

    #[test]
    fn an_operation_not_in_the_rust_version_is_not_ported() {
        let (error, exit) = read("fs_places", json!({}));
        assert_eq!(exit, Exit::Usage);
        assert_eq!(
            (error["exit"].as_u64(), error["name"].as_str()),
            (Some(2), Some("USAGE"))
        );
        assert_eq!(error["detail"][0]["code"], "not_ported");
    }

    #[test]
    fn an_unknown_operation_says_so() {
        let (error, _) = read("no_such_op", json!({}));
        assert_eq!(error["detail"][0]["code"], "unknown_operation");
    }

    #[test]
    fn a_request_must_be_an_object() {
        let (error, _) = read("labels", json!([1]));
        assert_eq!(error["detail"][0]["code"], "wrong_type");
    }

    #[test]
    fn a_null_request_is_an_empty_one() {
        assert_eq!(
            answer(&Context::default(), "labels", Value::Null),
            answer(&Context::default(), "labels", json!({}))
        );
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
        let (text, exit) = stopped("panicked");
        assert_eq!(exit, Exit::Internal);
        let error: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            (error["exit"].as_u64(), error["name"].as_str()),
            (Some(70), Some("INTERNAL"))
        );
        assert_eq!(error["message"], "the operation stopped: panicked");
    }

    /// Answers with maps: labels', and formula_check's for a formula that reads and for one that does not.
    fn answers() -> [(&'static str, Value); 3] {
        let formula = |text: &str| json!({"text": text, "period": "day", "role": "condition"});
        [
            ("labels", json!({})),
            ("formula_check", formula("MA(CLOSE, 5) > MA(CLOSE, 20)")),
            ("formula_check", formula("MA(CLOSE, 5) >")),
        ]
    }

    /// The app with the op command on Tauri's mock runtime, and a window of it.
    fn app() -> (App<MockRuntime>, WebviewWindow<MockRuntime>) {
        let app = mock_builder()
            .manage(Calls::default())
            .invoke_handler(tauri::generate_handler![op, op_unwanted])
            .build(mock_context(noop_assets()))
            .expect("the app builds");
        let window = WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .expect("the window opens");
        (app, window)
    }

    /// What the page gets from invoke("op", {name, request}) through Tauri's IPC: the result's bytes as text (they
    /// must come raw, not as JSON for Tauri's script to read), or the error's value.
    fn invoke(window: &WebviewWindow<MockRuntime>, name: &str, request: Value) -> Result<String, Value> {
        send(window, "op", json!({"name": name, "request": request})).map(|body| match body {
            InvokeResponseBody::Raw(bytes) => String::from_utf8(bytes).expect("the answer is UTF-8"),
            InvokeResponseBody::Json(json) => panic!("the answer came as JSON for Tauri to read: {json:.200}"),
        })
    }

    fn send(window: &WebviewWindow<MockRuntime>, command: &str, args: Value) -> Result<InvokeResponseBody, Value> {
        let url = if cfg!(windows) {
            "http://tauri.localhost"
        } else {
            "tauri://localhost"
        };
        let request = InvokeRequest {
            cmd: command.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: url.parse().unwrap(),
            body: InvokeBody::Json(args),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_string(),
        };
        get_ipc_response(window, request)
    }

    /// wq-service stops what computes for it (wq serve-stdin's test); here: the page's word reaches the call it is of,
    /// and a call that is answered is not kept.
    #[test]
    fn a_call_the_page_gives_up_is_told_so() {
        let (app, window) = app();
        let calls = app.state::<Calls>();
        let (one, other) = (calls.begin(1), calls.begin(2));
        send(&window, "op_unwanted", json!({"call": 1})).unwrap();
        send(&window, "op_unwanted", json!({"call": 3})).unwrap(); // answered already
        let set = |flag: &Arc<AtomicBool>| flag.load(Ordering::Relaxed);
        assert_eq!((set(&one), set(&other)), (true, false));
        send(&window, "op", json!({"name": "labels", "request": {}, "call": 4})).unwrap();
        let mut under_way: Vec<u64> = calls.calls().keys().copied().collect();
        under_way.sort_unstable();
        assert_eq!(under_way, [1, 2]);
    }

    /// The page gets call_text's text as it is, the bytes the Python version sends: the result's, and the
    /// ErrorBody's as the error. Read into a serde_json Value on the way, the keys would come sorted and the bytes
    /// would differ (the test below holds that they would).
    #[test]
    fn the_page_gets_call_text_s_bytes() {
        let (app, window) = app();
        let context = context(app.handle());
        for (name, request) in answers() {
            let (text, exit) = wq_service::call_text(&context, name, request.clone());
            assert_eq!(exit, Exit::Ok, "{name}: {text:.200}");
            assert_eq!(invoke(&window, name, request), Ok(text), "{name}");
        }
        let failures = [
            ("data_status", json!({})),
            ("no_such_op", json!({})),
            ("labels", json!([1])),
            (
                "formula_check",
                json!({"text": 5, "period": "day", "role": "condition", "extra": 1}),
            ),
        ];
        for (name, request) in failures {
            let (text, exit) = wq_service::call_text(&context, name, request.clone());
            assert_ne!(exit, Exit::Ok, "{name}");
            assert_eq!(invoke(&window, name, request), Err(Value::String(text)), "{name}");
        }
    }

    #[test]
    fn the_operations_work_with_the_app_s_one_queue() {
        let (app, _) = app();
        assert!(context(app.handle()).jobs.is_none());
        let queue = Queue::beside(&std::env::temp_dir().join("wq-app-queue/settings.json")); // writes nothing yet
        app.manage(queue.clone());
        assert!(
            context(app.handle())
                .jobs
                .is_some_and(|given| Arc::ptr_eq(&given, &queue))
        );
    }

    /// Objects whose keys are not in sorted order, as serde_json's Value would write them.
    fn unsorted(value: &JsonValue) -> usize {
        match value {
            JsonValue::Object(object) => {
                let keys: Vec<&String> = object.keys().collect();
                usize::from(!keys.is_sorted()) + object.values().map(unsorted).sum::<usize>()
            }
            JsonValue::Array(items) => items.iter().map(unsorted).sum(),
            _ => 0,
        }
    }

    /// Each answer the test above uses has objects in the models' order, not sorted, so that test fails for a shell
    /// that reads the answer into a serde_json Value.
    #[test]
    fn those_answers_have_keys_out_of_sorted_order() {
        for (name, request) in answers() {
            let (text, _) = answer(&Context::default(), name, request);
            let parsed = JsonValue::parse(&text).expect("the answer is JSON");
            assert!(
                unsorted(&parsed) > 0,
                "{name}: every object's keys are sorted: {text:.300}"
            );
            let through_value = serde_json::to_string(&serde_json::from_str::<Value>(&text).unwrap()).unwrap();
            assert_ne!(through_value, text, "{name}");
        }
    }
}
