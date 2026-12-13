//! A request nesting deeper than pyjson::MAX_DEPTH levels is refused with not_json instead of overflowing the stack;
//! one that nests MAX_DEPTH levels is read. Each case runs on a 1 MB thread, half the 2 MB the App's operations run on
//! (tokio's blocking pool): a Windows debug build takes more stack per frame than a Linux one, so a path near the limit
//! fails here first. The answers to bodies up to that depth are compared with Python's in tests/validation.rs.

use serde_json::Value;
use wq_service::pyjson::{MAX_DEPTH, drop_flat};
use wq_service::{Context, Exit, call_body, call_in, parse_request};

const STACK: usize = 1 << 20;
const MILLION: usize = 1_000_000;

/// {"a": [[...]]}: an object around lists, depth levels in all.
fn body(depth: usize) -> String {
    format!("{{\"a\": {}{}}}", "[".repeat(depth - 1), "]".repeat(depth - 1))
}

/// The same request as a serde_json Value, built without recursion.
fn value(depth: usize) -> Value {
    let mut inner = Value::Array(Vec::new());
    for _ in 2..depth {
        inner = Value::Array(vec![inner]);
    }
    Value::Object([("a".to_string(), inner)].into_iter().collect()) // json! would copy it with recursion
}

fn on_small_stack<T: Send + 'static>(run: impl FnOnce() -> T + Send + 'static) -> T {
    let thread = std::thread::Builder::new().stack_size(STACK).spawn(run).unwrap();
    thread.join().expect("the thread overflowed its stack or panicked")
}

fn code(error: &Value) -> (&str, &str) {
    let detail = &error["detail"][0];
    (detail["code"].as_str().unwrap(), detail["message"].as_str().unwrap())
}

const TOO_DEEP: (&str, &str) = ("not_json", "the body is not JSON: it nests deeper than 1000 levels");

#[test]
fn a_body_a_million_levels_deep_is_refused_as_not_json() {
    let (answer, exit) = on_small_stack(|| call_body(&Context::default(), "labels", body(MILLION).as_bytes()));
    let answer: Value = serde_json::from_str(&answer).unwrap();
    assert_eq!((code(&answer), exit), (TOO_DEEP, Exit::Usage));
    assert!(answer["detail"][0]["hint"].as_str().unwrap().contains("1000 层"));
}

#[test]
fn wq_op_s_reading_of_such_a_body_refuses_it_too() {
    let refused = on_small_stack(|| parse_request(body(MILLION)).unwrap_err());
    assert_eq!(code(&refused), TOO_DEEP);
}

#[test]
fn a_value_a_million_levels_deep_is_refused_whatever_the_operation() {
    for name in ["labels", "no_such_operation"] {
        let built = value(MILLION);
        let refused = on_small_stack(move || call_in(&Context::default(), name, built).unwrap_err());
        let expected = if name == "labels" {
            TOO_DEEP.0
        } else {
            "unknown_operation"
        };
        assert_eq!(code(&refused).0, expected);
    }
}

#[test]
fn a_body_max_depth_levels_deep_is_read_and_one_more_is_not() {
    let answers = on_small_stack(|| {
        [MAX_DEPTH, MAX_DEPTH + 1].map(|depth| call_body(&Context::default(), "labels", body(depth).as_bytes()))
    });
    let codes: Vec<String> = answers
        .iter()
        .map(|(answer, _)| serde_json::from_str::<Value>(answer).unwrap()["detail"][0]["code"].to_string())
        .collect();
    assert_eq!(codes, ["\"unknown_key\"", "\"not_json\""]);
}

#[test]
fn wq_op_s_reading_of_a_max_depth_body_is_read() {
    let refused = on_small_stack(|| {
        let request = parse_request(body(MAX_DEPTH)).unwrap();
        call_in(&Context::default(), "labels", request).unwrap_err()
    });
    assert_eq!(code(&refused).0, "unknown_key");
}

#[test]
fn a_value_max_depth_levels_deep_is_read() {
    let refused = on_small_stack(|| call_in(&Context::default(), "labels", value(MAX_DEPTH)).unwrap_err());
    assert_eq!(code(&refused).0, "unknown_key");
}

#[test]
fn a_refused_value_is_dropped_without_recursion() {
    let built = value(MILLION);
    on_small_stack(move || drop_flat(built));
}
