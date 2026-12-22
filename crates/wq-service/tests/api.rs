//! The entry points the desktop shell and wq op use: call and call_text on a serde_json Value, call_body on a
//! body's bytes, and the job listener.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use wq_service::models::JobInfo;
use wq_service::{Context, call, call_body, call_text, events};

#[test]
fn call_answers_a_ported_operation() {
    let labels = call("labels", json!({})).unwrap();
    assert!(
        labels["error_codes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["code"] == "wrong_type")
    );
}

#[test]
fn call_fails_with_the_error_body() {
    let failure = call("data_bars", json!({"codes": []})).unwrap_err();
    assert_eq!(failure["exit"], 2);
    assert_eq!(failure["detail"][0]["code"], "out_of_range");
    assert_eq!(failure["detail"][0]["hint"], "至少要选一个代码");
    assert_eq!(
        call("data_bars", json!({"codes": ["600000.SH"]})).unwrap_err()["detail"][0]["code"],
        "not_ported"
    );
    let missing = call("data_build", json!({"anything": 1})).unwrap_err();
    assert_eq!(
        (&missing["detail"][0]["code"], &missing["complete"]),
        (&json!("not_ported"), &json!(true))
    );
    assert_eq!(
        missing["detail"][0]["hint"],
        "桌面版还没有这个功能，请先用 Python 版（wequant）"
    );
    assert_eq!(
        call("nothing", json!({})).unwrap_err()["detail"][0]["code"],
        "unknown_operation"
    );
    assert_eq!(
        call("labels", json!([1])).unwrap_err()["detail"][0]["code"],
        "wrong_type"
    );
}

#[test]
fn call_and_call_body_agree() {
    for (name, body) in [
        ("labels", r#"{"x": 1}"#),
        (
            "data_bars",
            r#"{"codes": ["600000.SH", "600000.SH"], "start": "2024-13-01"}"#,
        ),
        ("strategy_validate", r#"{"strategy": {"top_n": "5"}}"#),
        ("formula_vocab", "{}"),
    ] {
        let (text, _) = call_body(&Context::default(), name, body.as_bytes());
        let by_body: Value = serde_json::from_str(&text).unwrap();
        let by_value = call(name, serde_json::from_str(body).unwrap()).unwrap_or_else(|e| e);
        assert_eq!(by_body, by_value, "{name} {body}");
    }
}

#[test]
fn call_text_hands_out_the_bytes_call_body_writes() {
    for (name, body) in [
        (
            "formula_check",
            r#"{"text":"MA(CLOSE, 5) > MA(CLOSE, 20)","period":"day","role":"condition"}"#,
        ),
        ("labels", r#"{"x": 1}"#),
        ("strategy_validate", r#"{"strategy": {"top_n": "5"}}"#),
        ("nothing", "{}"),
    ] {
        let by_body = call_body(&Context::default(), name, body.as_bytes());
        let by_value = call_text(&Context::default(), name, serde_json::from_str(body).unwrap());
        assert_eq!(by_body, by_value, "{name} {body}");
    }
}

#[test]
fn a_listener_receives_each_job_change() {
    let job: JobInfo = serde_json::from_value(json!({
        "id": 7, "kind": "backtest", "state": "running", "request": {"strategy": {}}, "data_version": 3,
        "data_version_name": "v3", "position": null, "fraction": 0.5, "stage": "simulate", "params": {},
        "text": "正在回测", "error": null, "created_at": "2026-12-12T00:00:00", "started_at": null,
        "ended_at": null, "seq": 2
    }))
    .unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let into = Arc::clone(&seen);
    events::listen(Box::new(move |job: &JobInfo| {
        into.lock().unwrap().push((job.id, job.seq))
    }));
    events::notify(&job);
    events::stop_listening();
    events::notify(&job);
    assert_eq!(*seen.lock().unwrap(), [(7, 2)]);
}
