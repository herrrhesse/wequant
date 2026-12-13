//! A request nesting deeper than pyjson::MAX_DEPTH levels is refused with not_json instead of overflowing the stack;
//! one that nests MAX_DEPTH levels is read. Each case runs on a 1 MB thread, half the 2 MB the App's operations run on
//! (tokio's blocking pool): a Windows debug build takes more stack per frame than a Linux one, so a path near the limit
//! fails here first. The answers to bodies up to that depth are compared with Python's in tests/validation.rs.
//!
//! expr check's form is JSON text inside the body, read at any depth (pyjson::loads_form): its answers to forms
//! shallower than Python's 9,996 levels are compared there too.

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

/// expr check of a form: its error code and the length of its message.
fn expr_check(form: String) -> (String, usize) {
    let body = serde_json::to_string(&serde_json::json!({ "form": form })).unwrap();
    let (answer, exit) = call_body(&Context::default(), "expr_check", body.as_bytes());
    assert_eq!(exit, Exit::Usage);
    let answer: Value = serde_json::from_str(&answer).unwrap();
    let detail = &answer["detail"][0];
    (
        detail["code"].as_str().unwrap().to_string(),
        detail["message"].as_str().unwrap().chars().count(),
    )
}

#[test]
fn a_form_far_deeper_than_python_reads_is_read_and_answered_as_from_form_answers() {
    const DEEP: usize = 100_000;
    let answers = on_small_stack(|| {
        [
            "[\"ABS\",".repeat(DEEP) + "\"close\"" + &"]".repeat(DEEP), // refused at level 257, by its depth alone
            "[".repeat(DEEP) + &"]".repeat(DEEP),                       // shown whole: not_a_form's repr
            "[\"ABS\",".to_string() + &"{\"a\":".repeat(DEEP) + "1" + &"}".repeat(DEEP) + "]", // bad_constant's repr
            "[".repeat(DEEP),                                           // an unclosed form, its open lists dropped
        ]
        .map(expr_check)
    });
    let expected = [
        ("too_deep", "the form is deeper than 256 levels".len()),
        ("not_a_form", "not an expression form: ".len() + 2 * DEEP),
        (
            "bad_constant",
            "argument 0 of ABS must be a series, a finite number or None, not 1".len() + 7 * DEEP,
        ),
        (
            "not_json",
            "the form is not JSON: Expecting value: line 1 column 100001 (char 100000)".len(),
        ),
    ];
    let found: Vec<(&str, usize)> = answers.iter().map(|(code, n)| (code.as_str(), *n)).collect();
    assert_eq!(found, expected);
}

/// ABS around close n times, compared with 1: a tree n + 2 levels deep.
fn nested_abs(n: usize) -> String {
    "ABS(".repeat(n) + "C" + &")".repeat(n) + ">1"
}

#[test]
fn a_result_holding_the_deepest_tree_is_written_and_read_back() {
    let text = nested_abs(wq_core::expr::MAX_DEPTH - 2);
    let (answer, refused) = on_small_stack(move || {
        let body = serde_json::json!({ "text": text });
        let (answer, _) = call_body(&Context::default(), "formula_check", body.to_string().as_bytes());
        (answer, call_in(&Context::default(), "formula_check", body).is_err())
    });
    assert!(answer.starts_with("{\"ok\":true,\"tree\":[\"GT\",[\"ABS\","));
    assert!(!refused);
}

#[test]
fn a_form_as_deep_as_pydantic_validates_reaches_the_operation() {
    let deepest = if cfg!(windows) { 98 } else { 254 }; // with the forms list: 255 levels, 99 on Windows
    let mut form = Value::String("adj_close".into()); // written CLOSE
    for _ in 1..deepest {
        form = Value::Array(vec![Value::String("ABS".into()), form]);
    }
    let body = Value::Object([("forms".to_string(), Value::Array(vec![form]))].into_iter().collect());
    let (answer, through_wq_op) = on_small_stack(move || {
        let (answer, _) = call_body(&Context::default(), "formula_format", body.to_string().as_bytes());
        (answer, call_in(&Context::default(), "formula_format", body).unwrap())
    });
    let text = format!("{}CLOSE{}", "ABS(".repeat(deepest - 1), ")".repeat(deepest - 1));
    assert!(answer.starts_with(&format!("{{\"formulas\":[{{\"text\":\"{text}\"")));
    assert_eq!(through_wq_op["formulas"][0]["text"], text.as_str());
}
