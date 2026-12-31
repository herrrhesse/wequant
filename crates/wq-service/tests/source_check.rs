//! Whether BaoStock can be used, looked at when the user asks. The server is a stand-in on this computer.

mod common;

use common::market::{Setup, waited};
use common::{call, detail};
use serde_json::{Value, json};
use wq_service::Context;
use wq_source::fake::{Action, FakeServer, Fault};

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
    let setup = Setup::new("check-steps");
    let (server, context) = (&setup.server, &setup.context);
    let found = check(context);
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
    let found = check(context);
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

/// The job's connection is the only one there may be, and it knows what is wrong. The check has a server of its own
/// here: the job may ask the other one again at any time.
#[test]
fn while_a_job_waits_for_baostock_it_is_told_instead() {
    let setup = Setup::new("check-busy");
    setup.server.fault(Fault::all_from(1, Action::Close));
    let request = json!({"years": 1, "scope": {"stocks": ["600000.SH"]}});
    let job = setup.start_job("data_build", request);
    waited(|| !setup.ask("jobs_show", job.clone())["source"].is_null());

    let of_the_check = FakeServer::start();
    let found = check(&Context {
        baostock: Some(of_the_check.address()),
        ..setup.context.clone()
    });
    assert_eq!((&found["steps"], &found["busy"]["id"]), (&json!([]), &job["id"]));
    assert_eq!(found["busy"]["source"]["kind"], "no_answer");
    assert_eq!(of_the_check.connections(), 0);
}

#[test]
fn a_wequant_that_never_connects_says_so() {
    let mut setup = Setup::new("check-none");
    setup.context.baostock = None;
    let refused = check(&setup.context);
    assert_eq!(
        (&refused["name"], detail(&refused).0),
        (&json!("UNREACHABLE"), "source_missing")
    );
}
