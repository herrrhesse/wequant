//! Strategies, executions and backtests read from their forms as wequant reads them: each one's canonical form, key,
//! identity and hash, weight shares, Chinese sentence and costs, and each refusal's errors (code, loc, message, path, position, text,
//! complete), as Python gives them. Where the App refuses an execution only for its own limits (app_limit), the App's
//! errors are Python's with that one error added.

mod common;

use common::{decode, fixture, report, same};
use serde_json::{Value as Json, json};
use wq_core::account::Execution;
use wq_core::backtest::Backtest;
use wq_core::canonical::canonical;
use wq_core::expr::Value;
use wq_core::strategy::summary::{Number, sentence, summary};
use wq_core::strategy::{FormError, Key, SpecError, Strategy, identity, weight_shares};
use wq_store::pytext::{repr_float, repr_str};

#[test]
fn every_strategy_reads_as_python_reads_it() {
    compare("strategies.json", true, |form| {
        Strategy::from_form(form).map(|strategy| {
            let shares: Vec<Json> = weight_shares(&strategy)
                .into_iter()
                .map(|(name, share)| json!([name, repr_float(share)]))
                .collect();
            let found = json!({
                "key": strategy.key(),
                "identity": canonical(&identity(&strategy.form())),
                "hash": strategy.hash(),
                "shares": shares,
                "summary": told(&strategy),
            });
            (strategy.form(), found)
        })
    });
}

#[test]
fn every_execution_reads_and_costs_as_python_says() {
    compare("executions.json", true, |form| {
        Execution::from_form(form).map(|execution| {
            let costs = execution.costs();
            let costs: Vec<Json> = values()
                .map(|value| {
                    let row = [value, costs.commission(value), costs.slippage(value)];
                    json!(row.map(|n| n.to_string()))
                })
                .collect();
            (execution.form(), json!({"costs": costs}))
        })
    });
}

#[test]
fn every_backtest_reads_as_python_reads_it() {
    compare("backtests.json", true, |form| {
        Backtest::from_form(form).map(|backtest| (backtest.form(), json!({"key": backtest.key()})))
    });
}

/// A record says what was run, and Python runs what the App would refuse to: its description reads all the same.
#[test]
fn a_backtest_that_was_run_reads_as_in_python_beyond_the_apps_limits_too() {
    compare("backtests.json", false, |form| {
        Backtest::as_run(form).map(|backtest| (backtest.form(), json!({"key": backtest.key()})))
    });
}

/// The strategy's sentence and its fragments, as strategy_fixtures._summary writes Python's.
fn told(strategy: &Strategy) -> Json {
    let parts = summary(strategy);
    let written = |number: &Number| match number {
        Number::Int(n) => n.to_string(),
        Number::Float(x) => repr_float(*x),
        Number::Text(text) => repr_str(text),
    };
    let told: Vec<Json> = parts
        .iter()
        .map(|p| {
            let params: Vec<Json> = p.params.iter().map(|(name, n)| json!([name, written(n)])).collect();
            json!([p.loc, p.text, params])
        })
        .collect();
    json!({"text": sentence(&parts), "parts": told})
}

/// The trade values in 厘 the fixtures cost (strategy_fixtures.VALUES).
fn values() -> impl Iterator<Item = i64> {
    [0, 1, 5, 999, 1_000_000, 123_456_789, 10i64.pow(15), 1 << 62, i64::MAX].into_iter()
}

/// Reads each case's form with read, which gives the canonical form and the other answers by name, and compares them
/// with Python's; with limits, a case beyond the App's own must be refused.
fn compare(name: &str, limits: bool, read: impl Fn(&Value) -> Result<(Value, Json), FormError>) {
    let cases = fixture(name);
    let cases = cases.as_array().unwrap();
    let mut differences = Vec::new();
    for case in cases {
        let form = decode(&case["form"]);
        let found = read(&form);
        let difference = if case.get("recursion").is_some() {
            too_deep(&found) // Python overflows its stack (INTERNAL); the App refuses (app_only::DIFFERENT_ANSWERS)
        } else if let Some(place) = case.get("app_limit").filter(|_| limits) {
            let place = place.as_array().unwrap().iter();
            let place: Vec<Key> = place.map(|key| key.as_str().unwrap().into()).collect();
            beyond_limit(case, &place, &found)
        } else {
            match (&found, case.get("error")) {
                (Ok((value, answers)), None) => answered(case, value, answers),
                (Err(error), Some(_)) => {
                    (error_json(error) != python_error(case)).then(|| error_json(error).to_string())
                }
                (Ok((value, _)), Some(_)) => Some(format!("accepted as {}", canonical(value))),
                (Err(error), None) => Some(format!("refused: {}", error_json(error))),
            }
        };
        if let Some(difference) = difference {
            differences.push(format!(
                "{}\n  python: {}\n  rust:   {difference}",
                short(&case["form"]),
                expected(case)
            ));
        }
    }
    report(name, cases.len(), &differences);
}

/// What differs between an accepted case's canonical form and answers and Python's, if anything.
fn answered(case: &Json, value: &Value, answers: &Json) -> Option<String> {
    let python = decode(&case["canonical"]);
    if !same(value, &python) {
        return Some(format!("form {}", canonical(value)));
    }
    let mut differs = Vec::new();
    for (name, answer) in answers.as_object().unwrap() {
        if &case[name] != answer {
            differs.push(format!("{name} {answer}"));
        }
    }
    (!differs.is_empty()).then(|| differs.join("; "))
}

/// The App refuses a case for its own limit, out_of_range at place, as one more field error: beside Python's field
/// errors (none when Python accepts), in their place; alone where Python refused for a rule across fields, which waits
/// for the fields (complete false); and where another error escapes (MetricSpec's ValueError), that error as Python's.
/// An execution on its own raises its one error (complete), as a SpecError reads.
fn beyond_limit(case: &Json, place: &[Key], found: &Result<(Value, Json), FormError>) -> Option<String> {
    let python = case.get("error");
    let error = match found {
        Ok((value, _)) => return Some(format!("accepted as {}", canonical(value))),
        Err(error) if python.is_some_and(|p| p.get("errors").is_none()) => {
            return (error_json(error) != python_error(case)).then(|| error_json(error).to_string());
        }
        Err(error) => error,
    };
    let FormError::Spec(errors) = error else {
        return Some(error_json(error).to_string());
    };
    let (limits, others): (Vec<&SpecError>, Vec<&SpecError>) = errors
        .errors
        .iter()
        .partition(|e| e.code == "out_of_range" && e.loc == place);
    let fields: Vec<Json> = match python {
        Some(p) if p["complete"] == false => p["errors"].as_array().unwrap().clone(),
        _ => Vec::new(),
    };
    let others: Vec<Json> = others.into_iter().map(spec_json).collect();
    let complete = place.len() == 1;
    (limits.len() != 1 || others != fields || errors.complete != complete).then(|| error_json(error).to_string())
}

/// Where Python's recursion fails, the App's refusal: too_deep, and nothing else.
fn too_deep(found: &Result<(Value, Json), FormError>) -> Option<String> {
    match found {
        Err(FormError::Spec(errors)) if errors.errors.iter().all(|e| e.code == "too_deep") => None,
        Err(error) => Some(error_json(error).to_string()),
        Ok((value, _)) => Some(format!("accepted as {}", canonical(value))),
    }
}

/// An error as the fixtures write Python's: a lone SpecError reads like SpecErrors (Python's SpecError.errors).
fn error_json(error: &FormError) -> Json {
    match error {
        FormError::Spec(errors) => json!({
            "complete": errors.complete,
            "errors": errors.errors.iter().map(spec_json).collect::<Vec<_>>(),
        }),
        FormError::Expr(error) => json!({"type": "ExprError", "code": error.code, "message": error.message}),
        FormError::Value(message) => json!({"type": "ValueError", "code": null, "message": message}),
    }
}

fn spec_json(error: &SpecError) -> Json {
    let loc: Vec<Json> = error
        .loc
        .iter()
        .map(|key| match key {
            Key::Name(name) => json!(name),
            Key::Index(i) => json!(i),
        })
        .collect();
    let position = error.position.as_ref().map(|p| {
        let s = p.span;
        json!({"line": s.line, "col": s.col, "end_line": s.end_line, "end_col": s.end_col, "token": p.token})
    });
    json!({
        "code": error.code,
        "loc": loc,
        "message": error.message,
        "path": error.path,
        "position": position,
        "text": error.to_string(),
    })
}

/// Python's error for a case, a SpecError's type left out as error_json leaves it.
fn python_error(case: &Json) -> Json {
    let mut error = case["error"].clone();
    if error.get("errors").is_some() {
        error.as_object_mut().unwrap().remove("type");
    }
    error
}

/// Python's answer for a case, without its form.
fn expected(case: &Json) -> String {
    let mut case = case.clone();
    case.as_object_mut().unwrap().remove("form");
    short(&case)
}

/// A case's JSON cut to a readable length.
fn short(value: &Json) -> String {
    let text = value.to_string();
    match text.char_indices().nth(600) {
        Some((i, _)) => format!("{}…", &text[..i]),
        None => text,
    }
}
