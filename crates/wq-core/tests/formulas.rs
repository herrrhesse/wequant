//! Formula texts compiled as wequant.formula compiles them: each tree, output, variable and warning, and each
//! refusal's code, message, place and token, as Python gives them. Python has no answer for a text nested past its
//! recursion; the App answers it, or refuses it too_deep past MAX_NESTING levels (tests/formula_limits.rs).

mod common;

use common::{fixture, report};
use serde_json::{Value as Json, json};
use wq_core::formula::{CompileError, Compiled, Span, Term, compile_formula};

/// Half the 2 MB the App runs an operation on: a path near the limit fails here first.
const STACK: usize = 1 << 20;

fn span(span: Option<Span>) -> Json {
    span.map_or(Json::Null, |s| json!([s.line, s.col, s.end_line, s.end_col]))
}

fn float(x: f64) -> Json {
    json!({"float": wq_store::pytext::repr_float(x)})
}

fn compiled(found: &Compiled) -> Json {
    let variables: Vec<Json> = found
        .variables
        .iter()
        .map(|v| {
            let (value, key) = match &v.value {
                Term::Tree(expr) => (Json::Null, Json::from(expr.key())),
                Term::Num(x) => (float(*x), Json::Null),
                Term::Text(s) => (Json::from(s.as_str()), Json::Null),
            };
            let value = json!([value]); // a value's tokens (core_fixtures.encode)
            json!({"name": v.name, "line": v.line, "kind": v.kind(), "value": value, "output": v.output,
                   "used": v.used, "key": key})
        })
        .collect();
    let warnings: Vec<Json> = found
        .warnings
        .iter()
        .map(|w| json!({"code": w.code, "message": w.message, "span": span(w.span), "token": w.token}))
        .collect();
    json!({"compiled": {"key": found.expr.key(), "kind": found.expr.kind().name(), "output": found.output,
                        "direct": found.direct, "variables": variables, "warnings": warnings}})
}

fn refused(error: &CompileError) -> Json {
    match error {
        CompileError::Formula(e) => json!({"error": {"located": true, "code": e.code, "message": e.message,
                                                    "span": span(e.span), "token": e.token}}),
        CompileError::Expr(e) => json!({"error": {"located": false, "code": e.code, "message": e.message,
                                                 "span": null, "token": null}}),
    }
}

#[test]
fn every_formula_compiles_as_python_compiles_it() {
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(compare)
        .unwrap()
        .join()
        .unwrap();
}

fn compare() {
    let cases = fixture("formulas.json");
    let cases = cases.as_array().unwrap();
    let mut differences = Vec::new();
    for case in cases {
        let text = case["text"].as_str().unwrap();
        let period = match case["period"].as_str().unwrap() {
            "week" => "week",
            "month" => "month",
            _ => "day",
        };
        let found = compile_formula(text, period, case["role"].as_str());
        let mut expected: serde_json::Map<String, Json> = case.as_object().unwrap().clone();
        for k in ["text", "period", "role"] {
            expected.remove(k);
        }
        let expected = Json::Object(expected);
        let same = match (&found, expected.get("recursion")) {
            (Err(error), Some(_)) => error.code() == "too_deep",
            (Ok(_), Some(_)) => true,
            (Ok(found), None) => compiled(found) == expected,
            (Err(error), None) => refused(error) == expected,
        };
        if !same {
            let rust = match &found {
                Ok(found) => compiled(found),
                Err(error) => refused(error),
            };
            let shown: String = text.chars().take(120).collect();
            differences.push(format!(
                "{shown:?} ({period}, {})\n  python: {expected}\n  rust:   {rust}",
                case["role"]
            ));
        }
    }
    report("formulas", cases.len(), &differences);
}
