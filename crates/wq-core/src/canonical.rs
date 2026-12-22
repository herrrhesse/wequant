//! Canonical JSON (wequant/canonical.py): the one text that keys, run ids and strategy hashes hash.

use wq_store::pytext::{quoted, repr_float};
use wq_store::sha256_hex;

use crate::expr::Value;

/// Compact JSON with sorted keys, as json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(",", ":"))
/// writes it. A form holds finite numbers only; Python refuses NaN and infinities here.
pub fn canonical(value: &Value) -> String {
    let mut out = String::new();
    write(value, &mut out);
    out
}

/// First 16 hex digits of the sha256 of canonical(value).
pub fn digest(value: &Value) -> String {
    let mut hex = sha256_hex(canonical(value).as_bytes());
    hex.truncate(16);
    hex
}

fn write(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Int(n) => out.push_str(&n.to_string()),
        Value::BigInt(digits) => out.push_str(digits),
        Value::Float(x) => {
            debug_assert!(x.is_finite(), "a canonical form holds finite numbers");
            out.push_str(&repr_float(*x));
        }
        Value::Str(s) => out.push_str(&quoted(s)),
        Value::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write(item, out);
            }
            out.push(']');
        }
        Value::Dict(pairs) => {
            let mut sorted: Vec<&(String, Value)> = pairs.iter().collect();
            sorted.sort_by(|a, b| a.0.cmp(&b.0));
            out.push('{');
            for (i, (key, item)) in sorted.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&quoted(key));
                out.push(':');
                write(item, out);
            }
            out.push('}');
        }
    }
}
