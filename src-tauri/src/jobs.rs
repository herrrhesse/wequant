//! Background jobs in the shell. Their progress for the page: one event, `wq:job`, carrying a job's JobInfo each time
//! it changes, as the Python version's `/api/jobs/{id}/events` stream sends `event: job`. The page listens with
//! `listen("wq:job", ...)`, keeps the jobs whose ids it follows and drops a change older than the one it has (seq). And
//! what the shell asks of the queue before the app ends: [`Jobs`].

use serde::Serialize;
use tauri::{AppHandle, Emitter, Runtime};
use wq_service::events;
use wq_service::jobs::Queue;
use wq_service::models::JobInfo;

use crate::log;

/// The event's name; the capability lets the page listen to it and nothing else.
pub const JOB_EVENT: &str = "wq:job";

/// Tells the page of every change of a job from now on, and the log of a failure and of what a download says of BaoStock.
pub fn listen<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    events::listen(Box::new(move |job| {
        let _ = emit_job(&app, job); // no window is left to tell
        log::job(job);
    }));
    events::listen_log(Box::new(log::download));
}

/// Tell the page a job changed: its whole JobInfo, as the stream's `data:` line holds it.
pub fn emit_job<R: Runtime, J: Serialize + Clone>(app: &AppHandle<R>, job: &J) -> tauri::Result<()> {
    app.emit(JOB_EVENT, job.clone())
}

/// The queue as the shell sees it before the window closes (src/closing.rs) or an update is installed
/// (src/updates.rs); the tests have their own.
pub trait Jobs: Send + Sync {
    /// The jobs not finished, in queue order.
    fn unfinished(&self) -> Vec<JobInfo>;
    /// Stops them and takes no more: whether all have stopped in the time the queue gives them.
    fn stop_all(&self) -> bool;
    /// Takes no more jobs, if there is none: whether there is none.
    fn close_if_idle(&self) -> bool;
    /// Takes jobs again.
    fn reopen(&self);
}

impl Jobs for Queue {
    fn unfinished(&self) -> Vec<JobInfo> {
        self.unfinished()
    }

    fn stop_all(&self) -> bool {
        self.stop_all()
    }

    fn close_if_idle(&self) -> bool {
        self.close_if_idle()
    }

    fn reopen(&self) {
        self.reopen();
    }
}

/// A running job, for the tests and the screens check; no job of the queue has the id 0.
#[cfg(any(test, feature = "screens"))]
pub(crate) fn sample(kind: &str) -> JobInfo {
    serde_json::from_value(serde_json::json!({
        "id": 0, "kind": kind, "state": "running", "request": {}, "data_version": null, "data_version_name": null,
        "position": null, "fraction": 0.4, "stage": "running", "params": {}, "text": "", "error": null,
        "created_at": "2026-12-23T00:00:00Z", "started_at": null, "ended_at": null, "seq": 3
    }))
    .expect("a JobInfo")
}

/// A queue for the tests: as many jobs as it is given, and what the shell did to it.
#[cfg(test)]
pub(crate) mod fake {
    use std::sync::Mutex;

    use super::*;

    pub struct Fake {
        pub jobs: Mutex<Vec<JobInfo>>,
        /// Whether stop_all's jobs stop in time.
        pub stops: bool,
        pub done: Mutex<Vec<&'static str>>,
    }

    impl Fake {
        pub fn of(kinds: &[&str]) -> Fake {
            Fake {
                jobs: Mutex::new(kinds.iter().map(|kind| sample(kind)).collect()),
                stops: true,
                done: Mutex::default(),
            }
        }

        pub fn done(&self) -> Vec<&'static str> {
            self.done.lock().unwrap().clone()
        }
    }

    impl Jobs for Fake {
        fn unfinished(&self) -> Vec<JobInfo> {
            self.jobs.lock().unwrap().clone()
        }

        fn stop_all(&self) -> bool {
            self.done.lock().unwrap().push("stop_all");
            self.stops
        }

        fn close_if_idle(&self) -> bool {
            self.done.lock().unwrap().push("close_if_idle");
            self.jobs.lock().unwrap().is_empty()
        }

        fn reopen(&self) {
            self.done.lock().unwrap().push("reopen");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use serde_json::Value;
    use tauri::Listener;
    use tauri::test::{mock_builder, mock_context, noop_assets};

    use super::*;

    #[test]
    fn each_change_of_a_job_is_an_event_with_its_whole_info() {
        let app = mock_builder()
            .build(mock_context(noop_assets()))
            .expect("the app builds");
        let (heard, hear) = mpsc::channel();
        app.listen_any(JOB_EVENT, move |event| {
            let _ = heard.send(event.payload().to_owned());
        });
        let job = sample("data_update");
        listen(app.handle());
        events::notify(&job);
        let payload = hear.recv_timeout(Duration::from_secs(5)).expect("the event");
        events::stop_listening();
        let got: Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(got, serde_json::to_value(&job).unwrap());
    }
}
