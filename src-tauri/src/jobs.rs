//! Job progress for the page: one event, `wq:job`, carrying a job's JobInfo each time it changes, as the Python
//! version's `/api/jobs/{id}/events` stream sends `event: job`. The page listens with `listen("wq:job", ...)` and keeps
//! the jobs whose ids it follows.
//!
//! TODO: run() is to register it with `wq_service::events::listen`, before the first kind of job is ported.

use serde::Serialize;
use tauri::{AppHandle, Emitter, Runtime};

/// The event's name; the capability lets the page listen to it and nothing else.
pub const JOB_EVENT: &str = "wq:job";

/// Tell the page a job changed: its whole JobInfo, as the stream's `data:` line holds it.
pub fn emit_job<R: Runtime, J: Serialize + Clone>(app: &AppHandle<R>, job: &J) -> tauri::Result<()> {
    app.emit(JOB_EVENT, job.clone())
}
