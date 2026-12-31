//! An empty data root and a server with a made-up market (wq_data::fake::made_up) to fill it from.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use wq_service::Context;
use wq_service::jobs::Queue;
use wq_source::fake::{Answers, FakeServer};

use super::{call, folder, stop_jobs};

/// The market's stocks are 600000.SH to 600005.SH and 002000.SZ to 002005.SZ, the first four of CSI 300.
pub const STOCKS: usize = 12;

/// An empty data root and a server; the time is Saturday 2026-01-10, so that the last day has a version of its own.
pub struct Setup {
    pub home: PathBuf,
    pub server: FakeServer,
    pub context: Context,
}

impl Setup {
    pub fn new(test: &str) -> Setup {
        Setup::answered(test, wq_data::fake::made_up(STOCKS))
    }

    pub fn answered(test: &str, answers: Answers) -> Setup {
        let base = folder(test);
        fs::create_dir_all(&base).unwrap();
        let (home, settings) = (base.join("data"), base.join("settings.json"));
        let server = FakeServer::answering(answers);
        let mut context = Context {
            home: Some(home.clone()),
            jobs: Some(Queue::beside(&settings)),
            settings: Some(settings),
            baostock: Some(server.address()),
            ..Context::default()
        };
        context.fresh.now = || "2026-01-10T01:00:00+00:00".into();
        Setup { home, server, context }
    }

    pub fn ask(&self, operation: &str, request: Value) -> Value {
        call(&self.context, operation, &request)
    }

    /// Starts a job: its id, as the operations take it.
    pub fn start_job(&self, kind: &str, request: Value) -> Value {
        let started = self.ask("jobs_start", json!({"kind": kind, "request": request}));
        json!({"id": started["id"]})
    }

    /// Waits for a job to end, and has it tried now each time it waits for BaoStock.
    pub fn hurried(&self, id: &Value) {
        waited(|| {
            let job = self.ask("jobs_show", id.clone());
            if job["stage"] == "source_wait" {
                self.ask("jobs_try_now", id.clone());
            }
            !job["ended_at"].is_null()
        });
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        stop_jobs(&self.context);
    }
}

/// Waits long: a process has one login at a time (SessionLock), so a file's tests wait for each other, on Windows for a
/// minute. The failure names the caller's line.
#[track_caller]
pub fn waited(done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(300);
    while !done() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
}
