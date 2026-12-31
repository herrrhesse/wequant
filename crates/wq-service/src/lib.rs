//! The service contract of the Rust version: each operation's request and result types (serde + schemars), the
//! ErrorBody of a failure with its codes and Chinese hints, the labels, and [`call`], which answers an operation's
//! request body as the Python version's HTTP layer does (wequant/api/app.py `_body` and `_endpoint`,
//! wequant/service/details.py `validated`).
//!
//! The JSON written is the Python version's: the same fields in the same order, null for an unset field, enums as
//! their strings. The models' JSON Schema is frontend/contract/app-models.schema.json (tests/schema.rs). A request is
//! checked as pydantic checks it, with the same error details (validate.rs).

mod auto_update;
mod code;
mod csv;
mod disk;
pub mod error;
pub mod events;
mod files;
pub mod folders;
pub mod hints;
pub mod jobs;
pub mod json;
mod jsontext;
pub mod library;
pub mod lock;
pub mod memory;
pub mod models;
pub mod operations;
pub mod ops;
mod paths;
pub mod pools;
pub mod pyfmt;
pub mod pyjson;
mod root_settings;
pub mod runs;
pub mod schema;
pub mod settings;
mod strategy_file;
pub mod types;
pub mod validate;

use std::hash::{BuildHasher, RandomState};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

pub use error::usage;
pub use models::{ErrorBody, ErrorDetail};
pub use types::Exit;

use crate::pyjson::PyValue;

/// The caller's settings for one call, never part of a request (base.Context).
#[derive(Clone, Debug, Default)]
pub struct Context {
    /// The data root the caller names (wq op: --home, else $WEQUANT_HOME); None: the one the settings name, else
    /// default_home. The App names none, so a Python user's $WEQUANT_HOME never decides its folder.
    pub home: Option<PathBuf>,
    /// home comes from the environment ($WEQUANT_HOME), not from an argument.
    pub home_from_environment: bool,
    /// The data root when nothing names one: WeQuant in the user's home folder.
    pub default_home: Option<PathBuf>,
    /// The App's settings file (settings.json in its config folder): the data root chosen and the setup's progress.
    pub settings: Option<PathBuf>,
    /// Folders a data root may not be or be in: the App's own, which an uninstall, an update or a cleanup may delete
    /// (inside_app_folder).
    pub protected_dirs: Vec<PathBuf>,
    /// What a write stamps and names.
    pub fresh: Fresh,
    /// A server on this computer to ask instead of BaoStock's, `127.0.0.1:port` (wq --baostock, for tests).
    pub baostock: Option<String>,
    /// The queue of background jobs, which the App keeps while it is open; None: this caller runs none (wq op).
    pub jobs: Option<Arc<jobs::Queue>>,
    /// Of a caller without jobs: the settings file of the App that may be open beside it, whose jobs ask BaoStock too.
    pub app_settings: Option<PathBuf>,
    /// The job this call runs as; the default is none.
    pub progress: jobs::Progress,
    /// Set by the caller once it does not wait for the answer any more: a screen or an explanation then ends with
    /// INTERRUPTED. What writes does not look at it.
    pub unwanted: Option<Arc<AtomicBool>>,
}

impl Context {
    pub(crate) fn is_wanted(&self) -> bool {
        let unwanted = self.unwanted.as_ref();
        !unwanted.is_some_and(|unwanted| unwanted.load(Ordering::Relaxed))
    }
}

/// The time and the new ids a write takes from outside; a test gives its own.
#[derive(Clone, Copy, Debug)]
pub struct Fresh {
    /// Now in UTC to the second, ISO 8601.
    pub now: fn() -> String,
    /// Eight hexadecimal digits, another each time: a new strategy's id.
    pub token: fn() -> String,
}

impl Default for Fresh {
    fn default() -> Self {
        Fresh {
            now: wq_store::date::utc_now,
            token: || format!("{:08x}", RandomState::new().hash_one(std::process::id()) as u32),
        }
    }
}

/// An operation's answer to a request, for the desktop shell (P6; it calls this in spawn_blocking): the result's
/// JSON, or the ErrorBody's.
///
/// The request is checked as the Python version checks a body's JSON object, but a serde_json Value cannot carry all
/// such a body can: NaN and the infinities (pydantic refuses them with finite_number), integers beyond 64 bits, and
/// the keys' order (which orders the unknown_key details). [`call_body`] reads the body's bytes as Python does and
/// answers with Python's bytes; [`call_text`] gives the text to hand out for a request value.
pub fn call(name: &str, request: serde_json::Value) -> Result<serde_json::Value, serde_json::Value> {
    call_in(&Context::default(), name, request)
}

/// [`call`] with a context (a data root): [`call_text`]'s answer read back into a value, for a caller that looks into
/// it. The bytes the App hands out are call_text's, not this value written again (serde_json sorts its keys).
pub fn call_in(
    context: &Context,
    name: &str,
    request: serde_json::Value,
) -> Result<serde_json::Value, serde_json::Value> {
    // The result is read back as pyjson reads a body: serde_json's reader stops at 128 levels, short of a tree's 256.
    let answer = answer(context, name, request).and_then(|json| {
        pyjson::loads(&json)
            .map_err(|e| ErrorBody::new(Exit::Internal, format!("the result does not read: {e}"), vec![], true))
    });
    match answer {
        Ok(result) => Ok(result.to_serde()),
        Err(failure) => Err(serde_json::to_value(&failure).expect("an ErrorBody serializes")),
    }
}

/// An operation's answer to a request already read into a value (the desktop shell's), as [`call_body`] answers a
/// body: the text to hand out unchanged, the result's JSON or the ErrorBody's, and its exit.
pub fn call_text(context: &Context, name: &str, request: serde_json::Value) -> (String, Exit) {
    match answer(context, name, request) {
        Ok(json) => (json, Exit::Ok),
        Err(failure) => (failure.to_json(), failure.exit),
    }
}

/// The result's JSON for a request value, or the ErrorBody: a request nesting too deep is refused before respond,
/// which drops the request unread when the name is unknown.
fn answer(context: &Context, name: &str, request: serde_json::Value) -> Result<String, ErrorBody> {
    let request = match pyjson::nests_too_deep(&request) {
        true => {
            pyjson::drop_flat(request);
            None
        }
        false => Some(request),
    };
    respond(context, name, || request.map(PyValue::from).ok_or_else(too_deep))
}

/// An operation's answer to a request body, as `POST /api/<name>` answers it: the result's JSON and Exit::Ok, or the
/// ErrorBody's JSON and its exit, the bytes the Python version writes.
///
/// The body is read as json.loads reads it ({} when blank; NaN, any integer, the keys in order), checked against the
/// request model, then answered. An operation the Rust version does not compute yet fails with not_ported (USAGE) once
/// its request passes; a name the contract does not list with unknown_operation (USAGE), as `wq op` reports them.
pub fn call_body(context: &Context, name: &str, body: &[u8]) -> (String, Exit) {
    match respond(context, name, || request_body(body)) {
        Ok(json) => (json, Exit::Ok),
        Err(failure) => (failure.to_json(), failure.exit),
    }
}

/// The operation called name on the request body reads: unknown_operation before the body is read, then the body's
/// failure, not_ported for an untyped operation, the request model's failure, not_ported, or the operation's answer.
fn respond(
    context: &Context,
    name: &str,
    body: impl FnOnce() -> Result<PyValue, ErrorBody>,
) -> Result<String, ErrorBody> {
    if !is_operation(name) {
        let message = format!("no operation {name}; the operations are listed by wequant schema");
        let mut failure = ErrorBody::one(Exit::Usage, "unknown_operation", message);
        failure.detail[0].hint = Some(UNKNOWN_HINT.to_string());
        return Err(failure);
    }
    let request = body()?;
    if !matches!(request, PyValue::Dict(_)) {
        let message = "the body is a JSON object of the request's fields";
        return Err(usage(vec![ErrorDetail::new("wrong_type", message, vec![])], true));
    }
    let Some(operation) = operations::find(name) else {
        return Err(operations::not_ported(name)); // untyped: its request unchecked
    };
    let request = validate::validated(&(operation.request)(), &request)
        .map_err(|(details, complete)| refused(&request, details, complete))?;
    if !operation.ported {
        return Err(operations::not_ported(name));
    }
    let gate = context.jobs.as_ref().map(|queue| queue.gate.enter(name));
    let _inside = gate.transpose()?;
    let began = Instant::now();
    let answer = run(operation, request, context);
    if began.elapsed() > memory::LONG {
        memory::give_back();
    }
    answer
}

/// The operation's answer, called or as a job. One that saves in the data root does so in the place that is asked now.
fn run(operation: &operations::Operation, request: json::JsonValue, context: &Context) -> Result<String, ErrorBody> {
    if jobs::gate::saves_unlocked(operation.name) {
        let there = ops::homes::begin_use(context)?;
        ops::relocate::cut_here();
        return (operation.run)(request, &there);
    }
    (operation.run)(request, context)
}

/// USAGE with a refused request's details, an inline strategy's core errors at fields without one added so that one
/// pass reports every field (details.validated).
fn refused(request: &PyValue, mut details: Vec<ErrorDetail>, mut complete: bool) -> ErrorBody {
    let strategy = match request {
        PyValue::Dict(pairs) => pairs.iter().find(|(key, _)| key == "strategy").map(|(_, value)| value),
        _ => None,
    };
    if let Some(strategy @ PyValue::Dict(_)) = strategy
        && let Err(wq_core::strategy::FormError::Spec(errors)) =
            wq_core::strategy::Strategy::from_form(&pyjson::form(strategy))
    {
        let seen: Vec<Vec<types::Loc>> = details.iter().map(|detail| detail.loc.clone()).collect();
        let more = ops::strategies::spec_details(&errors, &["strategy"]);
        details.extend(more.into_iter().filter(|detail| !seen.contains(&detail.loc)));
        complete &= errors.complete;
    }
    usage(details, complete)
}

/// Whether the contract lists an operation called name (typed or not).
pub fn is_operation(name: &str) -> bool {
    operations::find(name).is_some() || operations::UNTYPED.contains(&name)
}

/// The hint wq op gives an unknown operation.
pub const UNKNOWN_HINT: &str = "没有这个操作，操作名单见 wequant schema";

/// The hint of a body nesting deeper than pyjson::MAX_DEPTH.
pub const TOO_DEEP_HINT: &str = "请求嵌套的层数太多（超过 500 层），请检查请求内容";

fn not_json(error: impl std::fmt::Display) -> ErrorBody {
    let message = format!("the body is not JSON: {error}");
    usage(vec![ErrorDetail::new("not_json", message, vec![])], true)
}

/// not_json for a body nesting deeper than pyjson::MAX_DEPTH, with its hint.
fn too_deep() -> ErrorBody {
    let mut failure = not_json(pyjson::DecodeError::too_deep());
    failure.detail[0].hint = Some(TOO_DEEP_HINT.to_string());
    failure
}

/// app._body: the JSON object of the body, {} when it is blank; USAGE when it is not JSON or not an object.
pub fn request_body(body: &[u8]) -> Result<PyValue, ErrorBody> {
    if body.iter().all(|b| b" \t\n\r\x0b\x0c".contains(b)) {
        return Ok(PyValue::Dict(Vec::new()));
    }
    let text = pyjson::decode(body).map_err(not_json)?;
    let found = pyjson::loads(&text).map_err(|e| if e.is_too_deep() { too_deep() } else { not_json(e) })?;
    if !matches!(found, PyValue::Dict(_)) {
        let message = "the body is a JSON object of the request's fields";
        return Err(usage(vec![ErrorDetail::new("wrong_type", message, vec![])], true));
    }
    Ok(found)
}
