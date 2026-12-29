//! A request nesting deeper than pyjson::MAX_DEPTH levels is refused with not_json instead of overflowing the stack;
//! one that nests MAX_DEPTH levels is read, as a body (call_body, wq op's) and as a value (call_in, the desktop
//! shell's). Each case runs on a 1 MB thread, half the 2 MB the App's operations run on (tokio's blocking pool): a
//! Windows debug build takes more stack per frame than a Linux one, so a path near the limit fails here first. The
//! deepest strategies, which take most, run on the whole 2 MB in a debug build and on 1 MB in a release one, which
//! ships (CI runs this file both ways).
//!
//! expr check's form is JSON text inside the body, read at any depth (pyjson::loads_form).

mod common;

use std::sync::OnceLock;

use serde_json::{Value, json};
use wq_core::expr::MAX_DEPTH as MAX_TREE;
use wq_core::formula::MAX_NESTING;
use wq_service::pyjson::{self, MAX_DEPTH, drop_flat};
use wq_service::{Context, Exit, call_body, call_in};

const STACK: usize = 1 << 20;
const STRATEGY_STACK: usize = if cfg!(debug_assertions) { 2 * STACK } else { STACK };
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
    on_stack(STACK, run)
}

fn on_stack<T: Send + 'static>(bytes: usize, run: impl FnOnce() -> T + Send + 'static) -> T {
    let test = std::thread::current().name().unwrap_or("depth").to_string(); // what an overflow is reported by
    let thread = std::thread::Builder::new().name(test).stack_size(bytes);
    let thread = thread.spawn(run).unwrap();
    thread.join().expect("the thread overflowed its stack or panicked")
}

fn code(error: &Value) -> (&str, &str) {
    let detail = &error["detail"][0];
    (detail["code"].as_str().unwrap(), detail["message"].as_str().unwrap())
}

const TOO_DEEP: (&str, &str) = ("not_json", "the body is not JSON: it nests deeper than 500 levels");

#[test]
fn a_body_a_million_levels_deep_is_refused_as_not_json() {
    let (answer, exit) = on_small_stack(|| call_body(&Context::default(), "labels", body(MILLION).as_bytes()));
    let answer: Value = serde_json::from_str(&answer).unwrap();
    assert_eq!((code(&answer), exit), (TOO_DEEP, Exit::Usage));
    assert!(answer["detail"][0]["hint"].as_str().unwrap().contains("500 层"));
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
fn a_form_of_any_depth_is_read_and_told_what_is_wrong_with_it() {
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
fn a_form_as_deep_as_a_request_is_checked_reaches_the_operation() {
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

/// A tree levels deep.
fn tree(levels: usize) -> Value {
    let abs = |tree: Value, _| Value::Array(vec!["ABS".into(), tree]);
    (1..levels).fold(Value::String("adj_close".into()), abs)
}

/// expr as a filter's condition, a factor's formula and the weights' formula: a strategy of each.
fn strategies(expr: &Value) -> [Value; 3] {
    let factors = serde_json::json!([{ "name": "a", "expr": "close" }]);
    [
        serde_json::json!({ "filters": [{ "name": "a", "expr": ["GT", expr, 1] }] }),
        serde_json::json!({ "factors": [{ "name": "a", "expr": expr }] }),
        serde_json::json!({ "factors": factors, "weighting": "formula", "formula": expr }),
    ]
}

/// The code of the first error each operation that reads a strategy finds in it, on STRATEGY_STACK; "" for none,
/// INTERNAL for a failure.
fn first_errors(strategy: &Value) -> [String; 4] {
    let text = strategy.to_string();
    let quoted = Value::from(text.as_str());
    let asked = [
        ("strategy_validate", format!("{{\"strategy\":{text}}}")),
        ("strategy_summary", format!("{{\"strategy\":{text}}}")),
        ("strategy_code_check", format!("{{\"code\":{quoted},\"trial\":false}}")),
        (
            "strategy_import_preview",
            format!("{{\"text\":{quoted},\"file_name\":\"a.json\"}}"),
        ),
    ];
    let answers = on_stack(STRATEGY_STACK, move || {
        asked.map(|(operation, body)| call_body(&bare(), operation, body.as_bytes()).0)
    });
    answers.map(|answer| {
        let answer = pyjson::loads(&answer).unwrap().to_serde();
        if answer["name"] == "INTERNAL" {
            return "INTERNAL".to_string();
        }
        let of = |list: &Value| Some(list.as_array()?.iter().find(|e| e["level"] != "warning")?["code"].clone());
        let found = [&answer["detail"], &answer["issues"], &answer["items"][0]["issues"]].map(of);
        let code = found.into_iter().flatten().next();
        code.map_or_else(String::new, |code| code.as_str().unwrap().to_string())
    })
}

/// A data root without data.
fn bare() -> Context {
    static HOME: OnceLock<std::path::PathBuf> = OnceLock::new();
    let made = || {
        let home = common::folder("depth");
        std::fs::create_dir_all(&home).unwrap();
        home
    };
    Context {
        home: Some(HOME.get_or_init(made).clone()),
        ..Context::default()
    }
}

#[test]
fn a_strategy_as_deep_as_an_expression_may_be_is_read_and_a_deeper_one_is_refused() {
    for strategy in &strategies(&tree(MAX_TREE - 1)) {
        assert_eq!(first_errors(strategy), ["", "", "json_too_deep", "json_too_deep"]); // a text nests 200 levels
    }
    for strategy in &strategies(&tree(190)) {
        assert_eq!(first_errors(strategy), [""; 4]);
    }
    for strategy in &strategies(&tree(MAX_DEPTH - 8)) {
        assert_eq!(first_errors(strategy)[..2], ["too_deep"; 2]);
    }
}

/// A formula's compiled tree, as deep as an expression may be, is answered whole and read back in a request.
#[test]
fn a_formula_with_the_deepest_tree_is_read() {
    let calls = MAX_TREE - 1;
    let text = "ABS(".repeat(calls) + "C" + &")".repeat(calls);
    for strategy in &strategies(&serde_json::json!({ "text": text }))[1..] {
        assert_eq!(first_errors(strategy), [""; 4]);
    }
}

#[test]
fn a_formula_nesting_as_deep_as_the_app_reads_is_read_and_a_deeper_one_is_refused() {
    let nested = |levels: usize| Value::String("(".repeat(levels) + "C" + &")".repeat(levels));
    for strategy in &strategies(&serde_json::json!({ "text": nested(MAX_NESTING - 1) }))[1..] {
        assert_eq!(first_errors(strategy), [""; 4]);
    }
    for levels in [MAX_NESTING + 1, 9_000] {
        for strategy in &strategies(&serde_json::json!({ "text": nested(levels) }))[1..] {
            assert_eq!(first_errors(strategy), ["too_deep"; 4]);
        }
    }
}

/// NOT makes a condition of a number in two nodes the text has no place for: the error of the one too deep is said of
/// the whole expression, and of the rules, which could not run, nothing.
#[test]
fn a_formula_too_deep_in_a_node_it_does_not_write_is_refused_where_it_stands() {
    let deep = 254;
    let formula = format!("NOT {}C{}", "(".repeat(deep), "+O)".repeat(deep));
    let strategy = json!({"factors": [{"name": "a", "expr": {"text": formula}}]}).to_string();
    let col = strategy.find("\"expr\"").unwrap() + 1;
    let request = json!({"code": strategy, "trial": false}).to_string();
    let (answer, exit) = on_stack(STRATEGY_STACK, move || {
        call_body(&bare(), "strategy_code_check", request.as_bytes())
    });
    let answer: Value = serde_json::from_str(&answer).unwrap();
    assert_eq!(exit, Exit::Ok);
    let issues = answer["issues"].as_array().unwrap();
    let found: Vec<_> = issues
        .iter()
        .map(|i| (&i["code"], &i["loc"], &i["position"]["col"]))
        .collect();
    assert_eq!(
        found,
        [(&json!("too_deep"), &json!(["factors", 0, "expr"]), &json!(col))]
    );
    let states: Vec<_> = answer["layers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| &l["state"])
        .collect();
    assert_eq!(states, ["ok", "ok", "skipped", "errors", "skipped", "skipped"]);
}

#[test]
fn a_code_and_a_file_nesting_without_end_are_refused() {
    for text in [
        "[".repeat(150_000),
        "{\"a\":".repeat(30_000),
        "[".repeat(90_000) + &"]".repeat(90_000),
    ] {
        let found = on_small_stack(move || {
            [
                ("strategy_code_check", serde_json::json!({ "code": text })),
                (
                    "strategy_import_preview",
                    serde_json::json!({ "text": text, "file_name": "a.json" }),
                ),
            ]
            .map(|(operation, body)| call_body(&bare(), operation, body.to_string().as_bytes()).0)
        });
        for answer in found {
            assert!(answer.contains("\"code\":\"json_too_deep\""), "{answer}");
        }
    }
}
