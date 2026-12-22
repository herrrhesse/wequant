//! Trees written back as formula text as wequant.formula.format_formula writes them, and names matched as
//! difflib.get_close_matches matches them.

mod common;

use common::{decode, fixture, report};
use wq_core::expr::from_form;
use wq_core::formula::{close_match, format_formula};

#[test]
fn every_tree_is_written_as_python_writes_it() {
    let cases = fixture("format.json");
    let cases = cases.as_array().unwrap();
    let mut differences = Vec::new();
    for case in cases {
        let expr = from_form(&decode(&case["form"])).expect("the fixture holds trees Python reads");
        let found = match format_formula(&expr) {
            Ok((text, period)) => serde_json::json!({"text": text, "period": period}),
            Err(message) => serde_json::json!({"error": message}),
        };
        let mut expected = case.as_object().unwrap().clone();
        expected.remove("form");
        if found != serde_json::Value::Object(expected.clone()) {
            differences.push(format!("{}\n  python: {expected:?}\n  rust:   {found}", case["form"]));
        }
    }
    report("trees", cases.len(), &differences);
}

#[test]
fn names_are_matched_as_difflib_matches_them() {
    let cases = fixture("difflib.json");
    let cases = cases.as_array().unwrap();
    let mut differences = Vec::new();
    for case in cases {
        let word = case["word"].as_str().unwrap();
        let possibilities = case["possibilities"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p.as_str().unwrap());
        let found = close_match(word, possibilities, case["cutoff"].as_f64().unwrap());
        if found != case["match"].as_str() {
            differences.push(format!(
                "{word:?} (cutoff {}): python {}, rust {found:?}",
                case["cutoff"], case["match"]
            ));
        }
    }
    report("words", cases.len(), &differences);
}
