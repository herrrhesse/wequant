//! How two JSON documents differ, in Python's words (wequant/runs/compare.py, json_differences).

use std::collections::BTreeSet;

use wq_core::canonical::canonical;
use wq_core::expr::Value;

/// Each leaf whose JSON text differs, as "path: old → new"; 1 and 1.0, or 0.0 and -0.0, differ.
pub fn json_differences(old: &Value, new: &Value) -> Vec<String> {
    let mut found = Vec::new();
    compare(Some(old), Some(new), "", &mut found);
    found
}

/// None is the side that lacks the key.
fn compare(old: Option<&Value>, new: Option<&Value>, path: &str, found: &mut Vec<String>) {
    match (old, new) {
        (Some(a @ Value::Dict(old)), Some(b @ Value::Dict(new))) => {
            for key in old.iter().chain(new).map(|(key, _)| key).collect::<BTreeSet<_>>() {
                let path = match path {
                    "" => key.clone(),
                    path => format!("{path}.{key}"),
                };
                compare(a.get(key), b.get(key), &path, found);
            }
        }
        (Some(Value::List(a)), Some(Value::List(b))) if a.len() == b.len() => {
            for (i, (old, new)) in a.iter().zip(b).enumerate() {
                compare(Some(old), Some(new), &format!("{path}[{i}]"), found);
            }
        }
        (Some(a), Some(b)) if canonical(a) == canonical(b) => {}
        _ => {
            let shown = |side: Option<&Value>| side.map_or("absent".to_string(), Value::repr);
            let change = format!("{} → {}", shown(old), shown(new));
            found.push(match path {
                "" => change,
                path => format!("{path}: {change}"),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As Python's json_differences answers them: an int and a float, and the two zeros, are not the same input.
    #[test]
    fn numbers_differ_by_how_they_are_written() {
        let form = |a, b, c: &str| {
            let same = Value::List(vec![Value::Int(1), Value::Float(2.5)]);
            let big = Value::BigInt(c.to_string());
            Value::Dict(vec![
                ("d".into(), big),
                ("a".into(), a),
                ("c".into(), same),
                ("b".into(), b),
            ])
        };
        let old = form(Value::Int(1), Value::Float(0.0), "10000000000000000000000000");
        let new = form(Value::Float(1.0), Value::Float(-0.0), "10000000000000000000000001");
        assert_eq!(
            json_differences(&old, &new),
            [
                "a: 1 → 1.0",
                "b: 0.0 → -0.0",
                "d: 10000000000000000000000000 → 10000000000000000000000001"
            ]
        );
    }
}
