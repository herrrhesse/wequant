//! Job progress for whoever shows it: the job queue calls [`notify`] with a job's JobInfo each time the job changes
//! (queued, a new stage or fraction, done), and the one listener registered with [`listen`] receives it, on the thread
//! of whoever changed the job. Two changes made at once may come in either order: seq tells which is newer. The
//! desktop shell registers its `emit_job`; the Python version's counterpart is the server-sent "job" events of
//! GET /api/jobs/{id}/events (api/app.py _follow).
//!
//! wq-service depends on no GUI: a listener is any `Fn(&JobInfo) + Send + Sync`. It must return quickly: the job's
//! operation or the caller of jobs_start waits for it.

use std::sync::{PoisonError, RwLock};

use crate::models::JobInfo;

/// What receives each change of a job.
pub type JobListener = Box<dyn Fn(&JobInfo) + Send + Sync>;

static LISTENER: RwLock<Option<JobListener>> = RwLock::new(None);

/// Sends every job change to listener from now on, in place of the one before.
pub fn listen(listener: JobListener) {
    *LISTENER.write().unwrap_or_else(PoisonError::into_inner) = Some(listener);
}

/// What receives each line about BaoStock for the log: a job that begins to ask it and what came of that, a failure, a
/// new login, a stock put aside, a stop.
pub type LogListener = Box<dyn Fn(&str) + Send + Sync>;

static LOG: RwLock<Option<LogListener>> = RwLock::new(None);

/// Sends every such line to listener from now on, in place of the one before. The line says neither when it is from nor
/// where the data is.
pub fn listen_log(listener: LogListener) {
    *LOG.write().unwrap_or_else(PoisonError::into_inner) = Some(listener);
}

/// Something about BaoStock for the log: the listener, if any, receives it.
pub fn log(line: &str) {
    if let Some(listener) = LOG.read().unwrap_or_else(PoisonError::into_inner).as_ref() {
        listener(line);
    }
}

/// Sends job changes to no one.
pub fn stop_listening() {
    *LISTENER.write().unwrap_or_else(PoisonError::into_inner) = None;
}

/// A job changed: the listener, if any, receives its JobInfo.
pub fn notify(job: &JobInfo) {
    if let Some(listener) = LISTENER.read().unwrap_or_else(PoisonError::into_inner).as_ref() {
        listener(job);
    }
}
