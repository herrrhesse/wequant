//! Updates that WeQuant starts by itself, as the page has them started: the demo data ends on 2025-12-31, and the
//! server has the two trading days after it. The rule itself is tested in src/auto_update.rs.

mod common;

use std::sync::Mutex;
use std::thread;

use common::market::waited;
use common::{call, detail, homes, stop_jobs};
use serde_json::{Value, json};
use wq_service::jobs::Queue;
use wq_service::{Context, events};
use wq_source::fake::{Action, FakeServer, Fault};
use wq_store::Store;

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct App {
    server: FakeServer,
    context: Context,
}

impl App {
    /// On Tuesday 2026-01-06 in the evening.
    fn open(test: &str) -> App {
        let home = homes::demo(test);
        let settings = home.with_file_name(format!("{test}-app")).join("settings.json");
        let _ = std::fs::remove_dir_all(settings.parent().unwrap());
        let answers = wq_data::fake::after(&Store::open(&home).unwrap(), 2).unwrap();
        let server = FakeServer::answering(answers);
        let mut context = Context {
            home: Some(home),
            jobs: Some(Queue::beside(&settings)),
            settings: Some(settings),
            baostock: Some(server.address()),
            ..Context::default()
        };
        context.fresh.now = || "2026-01-06T11:00:00+00:00".into();
        App { server, context }
    }

    fn ask(&self, operation: &str, request: Value) -> Value {
        call(&self.context, operation, &request)
    }

    fn auto_update(&self) -> Value {
        self.ask("data_status", json!({}))["auto_update"].take()
    }

    fn starts(&self, kind: &str) -> Value {
        self.ask("jobs_start", json!({"kind": kind, "auto": true}))
    }

    fn ended(&self, job: &Value) -> Value {
        let show = || self.ask("jobs_show", json!({"id": job["id"]}));
        waited(|| !show()["ended_at"].is_null());
        show()
    }
}

impl Drop for App {
    fn drop(&mut self) {
        stop_jobs(&self.context);
    }
}

#[test]
fn an_update_starts_by_itself_once_and_brings_the_new_days() {
    events::listen_log(Box::new(|line| LINES.lock().unwrap().push(line.into())));
    let app = App::open("auto-update");
    assert_eq!(app.auto_update(), json!({"on": false, "start": false}));
    assert_eq!(detail(&app.starts("data_update")).0, "auto_update_rests");
    assert_eq!(
        app.ask("settings_update", json!({"auto_update": true}))["auto_update"],
        true
    );
    assert_eq!(app.auto_update(), json!({"on": true, "start": true}));
    assert_eq!(
        app.server.requests().len(),
        0,
        "BaoStock is not asked whether there is something new"
    );

    let both = thread::scope(|scope| {
        let pages = [(); 2].map(|()| scope.spawn(|| app.starts("data_update")));
        pages.map(|page| page.join().unwrap())
    });
    let (started, refused): (Vec<&Value>, Vec<&Value>) = both.iter().partition(|answer| answer["id"].is_i64());
    assert_eq!((started.len(), detail(refused[0]).0), (1, "auto_update_rests"));
    let job = app.ended(started[0]);
    assert_eq!(
        (&job["state"], &job["auto"]),
        (&json!("succeeded"), &json!(true)),
        "{job}"
    );
    assert_eq!(app.ask("data_status", json!({}))["last_trade_date"], "2026-01-02");
    assert_eq!(app.auto_update(), json!({"on": true, "start": false}));
    let lines = LINES.lock().unwrap();
    assert!(
        lines.iter().any(|line| line.starts_with("每日更新 自动开始：")),
        "{lines:?}"
    );
}

#[test]
fn baostock_s_blacklist_stops_it_until_a_check_of_the_connection_goes_well() {
    let app = App::open("auto-update-blocked");
    app.ask("settings_update", json!({"auto_update": true}));
    let blocked = Action::Error {
        code: "10001011".into(),
        message: "黑名单用户".into(),
    };
    app.server.fault(Fault::new("login", blocked));
    let job = app.ended(&app.starts("data_update"));
    assert_eq!(job["source"]["kind"], "blocked", "{job}");
    let rests = json!({"why": "source", "kind": "blocked", "number": "10001011", "next_at": null});
    assert_eq!(app.auto_update(), json!({"on": true, "start": false, "rests": rests}));

    let steps = app.ask("source_check", json!({}))["steps"].take();
    assert!(
        steps.as_array().unwrap().iter().all(|step| step["ok"] == true),
        "{steps}"
    );
    assert_eq!(app.auto_update(), json!({"on": true, "start": true}));
}

#[test]
fn no_other_job_starts_by_itself() {
    let app = App::open("auto-update-other");
    assert_eq!(detail(&app.starts("data_backfill")).0, "not_automatic");
}
