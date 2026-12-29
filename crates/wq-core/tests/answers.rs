//! What a formula, an expression, a strategy and a backtest read as, and why one is refused: a few dozen of each in
//! tests/answers, with the answer the program gives today. A change of any answer shows here; when it is meant, write
//! the files anew with `WQ_CORE_BLESS=1 cargo test -p wq-core --test answers` and read the difference.

mod common;

use std::fmt::Write;
use std::fs;
use std::path::Path;

use common::value;
use serde_json::{Value as Json, json};
use wq_core::backtest::Backtest;
use wq_core::canonical::canonical;
use wq_core::expr::{ExprError, Value, fields, from_form, lookback, periods};
use wq_core::formula::{CompileError, Compiled, Span, Term, compile_formula, format_formula};
use wq_core::strategy::summary::{Number, sentence, summary};
use wq_core::strategy::{FormError, Key, SpecError, Strategy, weight_shares};

/// Compares the answer to every ask of a file with the one beside it.
fn compare(name: &str, answer: impl Fn(&Json) -> Json) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("answers")
        .join(name);
    let cases: Vec<Json> = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let found: Vec<Json> = cases.iter().map(|case| answer(&case["ask"])).collect();
    if std::env::var_os("WQ_CORE_BLESS").is_some() {
        let mut text = String::new();
        for (case, answer) in cases.iter().zip(&found) {
            let open = if text.is_empty() { "[\n" } else { ",\n" };
            write!(text, "{open}{{\"ask\": {},\n \"answer\": {answer}}}", case["ask"]).unwrap();
        }
        fs::write(&path, text + "\n]\n").unwrap();
        return;
    }
    let mut changed = String::new();
    for (case, answer) in cases.iter().zip(&found) {
        if *answer != case["answer"] {
            let (ask, before) = (&case["ask"], &case["answer"]);
            write!(changed, "\n{ask}\n  before: {before}\n  now:    {answer}").unwrap();
        }
    }
    assert!(changed.is_empty(), "{name}: answers changed:{changed}");
}

#[test]
fn formulas() {
    compare("formulas.json", |ask| {
        let period = match ask["period"].as_str().unwrap() {
            "week" => "week",
            "month" => "month",
            _ => "day",
        };
        match compile_formula(ask["text"].as_str().unwrap(), period, ask["role"].as_str()) {
            Ok(found) => compiled(&found),
            Err(CompileError::Formula(e)) => {
                json!({"code": e.code, "message": e.message, "span": span(e.span), "token": e.token})
            }
            Err(CompileError::Expr(e)) => json!({"code": e.code, "message": e.message}),
        }
    });
}

fn compiled(found: &Compiled) -> Json {
    let variables = found.variables.iter().map(|v| {
        let value = match &v.value {
            Term::Tree(expr) => json!(expr.to_string()),
            Term::Num(x) => json!(x),
            Term::Text(text) => json!(text),
        };
        json!({"name": v.name, "line": v.line, "kind": v.kind(), "value": value, "output": v.output, "used": v.used})
    });
    let warnings = found
        .warnings
        .iter()
        .map(|w| json!({"code": w.code, "message": w.message, "span": span(w.span), "token": w.token}));
    json!({
        "expr": found.expr.to_string(),
        "kind": found.expr.kind().name(),
        "output": found.output,
        "direct": found.direct,
        "variables": variables.collect::<Vec<_>>(),
        "warnings": warnings.collect::<Vec<_>>(),
    })
}

fn span(span: Option<Span>) -> Json {
    span.map_or(Json::Null, |s| json!([s.line, s.col, s.end_line, s.end_col]))
}

/// Each tree also as the text a formula editor shows, which reads back as the same tree.
#[test]
fn trees() {
    compare("trees.json", |ask| {
        let expr = match from_form(&value(ask)) {
            Ok(expr) => expr,
            Err(error) => return refused(&error),
        };
        let text = match format_formula(&expr) {
            Ok((text, period)) => {
                let again = compile_formula(&text, period, None).unwrap().expr;
                assert_eq!(again.key(), expr.key(), "{text}");
                json!([text, period])
            }
            Err(message) => json!(message),
        };
        json!({
            "key": expr.key(),
            "kind": expr.kind().name(),
            "size": expr.size(),
            "depth": expr.depth(),
            "shown": expr.to_string(),
            "lookback": lookback(&expr).map(|n| n.to_string()),
            "periods": periods(&expr),
            "fields": fields(&expr),
            "text": text,
        })
    });
}

fn refused(error: &ExprError) -> Json {
    json!({"code": error.code, "message": error.message, "arg": error.arg, "path": error.path,
           "look_ahead": error.look_ahead})
}

/// A strategy's key and hash decide which saved run is of it, so they must not change by accident.
#[test]
fn strategies() {
    compare("strategies.json", |ask| match Strategy::from_form(&value(ask)) {
        Ok(strategy) => {
            let shares = weight_shares(&strategy);
            json!({
                "form": plain(&strategy.form()),
                "hash": strategy.hash(),
                "shares": shares.into_iter().map(|(name, share)| json!([name, share])).collect::<Vec<_>>(),
                "summary": told(&strategy),
            })
        }
        Err(error) => errors(&error),
    });
}

/// The strategy's sentence, and which numbers of the form each part of it shows.
fn told(strategy: &Strategy) -> Json {
    let parts = summary(strategy);
    let number = |number: &Number| match number {
        Number::Int(n) => json!(n.to_string()),
        Number::Float(x) => json!(x),
        Number::Text(text) => json!(text),
    };
    let numbers = parts.iter().flat_map(|part| {
        let of = part.params.iter();
        of.map(|(name, n)| json!([part.loc, name, number(n)]))
    });
    json!({"text": sentence(&parts), "numbers": numbers.collect::<Vec<_>>()})
}

#[test]
fn backtests() {
    compare("backtests.json", |ask| match Backtest::from_form(&value(ask)) {
        Ok(backtest) => plain(&backtest.form()),
        Err(error) => errors(&error),
    });
}

fn plain(form: &Value) -> Json {
    serde_json::from_str(&canonical(form)).unwrap()
}

fn errors(error: &FormError) -> Json {
    match error {
        FormError::Spec(errors) => json!({
            "complete": errors.complete,
            "errors": errors.errors.iter().map(field_error).collect::<Vec<_>>(),
        }),
        FormError::Expr(error) => refused(error),
        FormError::Value(message) => json!({"message": message}),
    }
}

fn field_error(error: &SpecError) -> Json {
    let loc = error.loc.iter().map(|key| match key {
        Key::Name(name) => json!(name),
        Key::Index(i) => json!(i),
    });
    let position = error.position.as_ref();
    json!({
        "code": error.code,
        "loc": loc.collect::<Vec<_>>(),
        "message": error.message,
        "path": error.path,
        "position": position.map(|p| json!({"span": span(Some(p.span)), "token": p.token})),
    })
}
