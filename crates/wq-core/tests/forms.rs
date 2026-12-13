//! Canonical forms read as wequant.expr reads them: each tree's key, kind, size, depth, repr, form, lookback, periods
//! and fields, and each refusal's code, message, argument, path and look-ahead flag, as Python gives them.

mod common;

use common::{decode, fixture, report, same};
use serde_json::{Value as Json, json};
use wq_core::expr::{fields, from_form, lookback, periods};

#[test]
fn every_form_reads_as_python_reads_it() {
    let cases = fixture("forms.json");
    let cases = cases.as_array().unwrap();
    let mut differences = Vec::new();
    for case in cases {
        let form = decode(&case["form"]);
        let found = match from_form(&form) {
            Ok(expr) => {
                let python_form = decode(&case["expr"]["form"]);
                if case.get("expr").is_some() && !same(&expr.form(), &python_form) {
                    differences.push(format!("{}: form {:?}", case["form"], expr.form()));
                }
                json!({"expr": {
                    "key": expr.key(),
                    "kind": expr.kind().name(),
                    "size": expr.size(),
                    "depth": expr.depth(),
                    "repr": expr.to_string(),
                    "form": case["expr"]["form"],
                    "lookback": lookback(&expr).map(|n| n.to_string()),
                    "periods": periods(&expr),
                    "fields": fields(&expr),
                }})
            }
            Err(error) => json!({"error": {
                "code": error.code,
                "message": error.message,
                "arg": error.arg,
                "path": error.path,
                "look_ahead": error.look_ahead,
            }}),
        };
        let expected: Json = case
            .as_object()
            .unwrap()
            .iter()
            .filter(|(k, _)| *k != "form")
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if found != expected {
            differences.push(format!(
                "{}\n  python: {expected}\n  rust:   {found}",
                short(&case["form"])
            ));
        }
    }
    report("forms", cases.len(), &differences);
}

/// A form's JSON cut to a readable length.
fn short(json: &Json) -> String {
    let text = json.to_string();
    if text.chars().count() <= 200 {
        text
    } else {
        format!("{}...", text.chars().take(200).collect::<String>())
    }
}
