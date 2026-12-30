//! Whether BaoStock can be used, looked at when the user asks. The server is a stand-in on this computer.

mod common;

use std::fs;
use std::thread;
use std::time::{Duration, Instant};

use common::{call, detail, folder};
use serde_json::{Value, json};
use wq_service::Context;
use wq_service::jobs::Queue;
use wq_source::fake::{Action, FakeServer, Fault};

fn setup(test: &str) -> (FakeServer, Context) {
    let server = FakeServer::answering(wq_data::fake::made_up(3));
    let base = folder(test);
    fs::create_dir_all(&base).unwrap();
    let settings = base.join("settings.json");
    let mut context = Context {
        home: Some(base.join("data")),
        jobs: Some(Queue::beside(&settings)),
        settings: Some(settings),
        baostock: Some(server.address()),
        ..Context::default()
    };
    context.fresh.now = || "2026-01-10T01:00:00+00:00".into();
    (server, context)
}

fn check(context: &Context) -> Value {
    call(context, "source_check", &json!({}))
}

fn blocked() -> Action {
    Action::Error {
        code: "10001011".into(),
        message: "黑名单用户".into(),
    }
}

#[test]
fn each_part_of_the_way_to_baostock_is_told_up_to_the_one_that_fails() {
    let (server, context) = setup("check-steps");
    let found = check(&context);
    let steps: Vec<&Value> = found["steps"].as_array().unwrap().iter().collect();
    let names: Vec<&Value> = steps.iter().map(|step| &step["step"]).collect();
    assert_eq!(names, ["name", "port", "login", "request"]);
    for step in steps {
        assert_eq!(
            (&step["ok"], &step["kind"], &step["hint"]),
            (&json!(true), &Value::Null, &Value::Null)
        );
    }
    assert_eq!(
        (&found["busy"], server.requests().len()),
        (&Value::Null, 3),
        "login, request, logout"
    );

    server.fault(Fault::new("login", blocked()));
    let found = check(&context);
    let (last, before) = found["steps"].as_array().unwrap().split_last().unwrap();
    assert_eq!(
        (before.len(), &last["step"], &last["ok"]),
        (2, &json!("login"), &json!(false))
    );
    assert_eq!(
        (&last["kind"], &last["number"]),
        (&json!("blocked"), &json!("10001011"))
    );
    assert!(last["hint"].as_str().unwrap().contains("黑名单"), "{last}");
    assert_eq!(server.requests().len(), 4, "nothing after the login");
}

/// The job's connection is the only one there may be, and it knows what is wrong.
#[test]
fn while_a_job_waits_for_baostock_it_is_told_instead() {
    let (server, context) = setup("check-busy");
    server.fault(Fault::all_from(1, Action::Close));
    let request = json!({"years": 1, "scope": {"stocks": ["600000.SH"]}});
    let job = call(
        &context,
        "jobs_start",
        &json!({"kind": "data_build", "request": request}),
    );
    let id = json!({"id": job["id"]});
    let end = Instant::now() + Duration::from_secs(30);
    while call(&context, "jobs_show", &id)["source"].is_null() {
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(20));
    }
    let connections = server.connections();
    let found = check(&context);
    assert_eq!((&found["steps"], &found["busy"]["id"]), (&json!([]), &job["id"]));
    assert_eq!(found["busy"]["source"]["kind"], "no_answer");
    assert_eq!(server.connections(), connections);
    call(&context, "jobs_cancel", &id);
}

#[test]
fn a_wequant_that_never_connects_says_so() {
    let (_, mut context) = setup("check-none");
    context.baostock = None;
    let refused = check(&context);
    assert_eq!(
        (&refused["name"], detail(&refused).0),
        (&json!("UNREACHABLE"), "source_missing")
    );
}
