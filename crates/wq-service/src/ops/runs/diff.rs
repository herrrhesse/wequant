//! How two JSON documents differ, in Python's words (wequant/runs/compare.py, json_differences).

use std::collections::BTreeSet;

use crate::json::JsonValue;
use crate::pyfmt::repr;

/// Each leaf whose JSON text differs, as "path: old → new"; 1 and 1.0, or 0.0 and -0.0, differ.
pub fn json_differences(old: &JsonValue, new: &JsonValue) -> Vec<String> {
    let mut found = Vec::new();
    compare(Some(old), Some(new), "", &mut found);
    found
}

/// None is the side that lacks the key.
fn compare(old: Option<&JsonValue>, new: Option<&JsonValue>, path: &str, found: &mut Vec<String>) {
    match (old, new) {
        (Some(JsonValue::Object(a)), Some(JsonValue::Object(b))) => {
            for key in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
                let path = match path {
                    "" => key.clone(),
                    path => format!("{path}.{key}"),
                };
                compare(a.get(key), b.get(key), &path, found);
            }
        }
        (Some(JsonValue::Array(a)), Some(JsonValue::Array(b))) if a.len() == b.len() => {
            for (i, (old, new)) in a.iter().zip(b).enumerate() {
                compare(Some(old), Some(new), &format!("{path}[{i}]"), found);
            }
        }
        (Some(a), Some(b)) if a.to_json() == b.to_json() => {}
        _ => {
            let shown = |side: Option<&JsonValue>| side.map_or("absent".to_string(), repr);
            let change = format!("{} → {}", shown(old), shown(new));
            found.push(match path {
                "" => change,
                path => format!("{path}: {change}"),
            });
        }
    }
}
