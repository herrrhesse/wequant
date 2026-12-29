//! The fixtures tools/diff/core_fixtures.py writes, and Python values as they hold them.

#![allow(dead_code)] // each test file uses part of it

pub mod home;
pub mod market;
pub mod section;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value as Json;
use wq_core::expr::Value;

/// A fixture file's JSON.
pub fn fixture(name: &str) -> Json {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    let text = fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "cannot read {}: {error}\nthe fixtures are generated, not committed (D20); write them with\n    \
             uv run python -m tools.fixtures core",
            path.display()
        )
    });
    serde_json::from_str(&text).expect("a fixture is JSON")
}

/// A Python value from its tokens (core_fixtures.encode): pre-order, a list {"list": n} and a dict {"dict": n} followed
/// by their items, read without recursion.
pub fn decode(tokens: &Json) -> Value {
    struct Open {
        list: bool,
        left: usize,
        items: Vec<Value>,
        keys: Vec<String>,
        key: bool,
    }
    impl Open {
        fn close(self) -> Value {
            if self.list {
                Value::List(self.items)
            } else {
                Value::Dict(self.keys.into_iter().zip(self.items).collect())
            }
        }
    }
    let mut stack: Vec<Open> = Vec::new();
    let mut done: Option<Value> = None;
    for token in tokens.as_array().expect("a value's tokens") {
        if let Some(open) = stack.last_mut()
            && !open.list
            && !open.key
        {
            open.keys.push(token.as_str().expect("a dict's key").to_string());
            open.key = true;
            continue;
        }
        let mut value = match token {
            Json::Null => Value::Null,
            Json::Bool(b) => Value::Bool(*b),
            Json::String(s) => Value::Str(s.clone()),
            Json::Object(object) => {
                let count = |name| {
                    object
                        .get(name)
                        .and_then(Json::as_u64)
                        .map(|n| usize::try_from(n).unwrap())
                };
                if let Some(Json::String(digits)) = object.get("int") {
                    digits
                        .parse()
                        .map_or_else(|_| Value::BigInt(digits.clone()), Value::Int)
                } else if let Some(Json::String(repr)) = object.get("float") {
                    Value::Float(match repr.as_str() {
                        "nan" => f64::NAN,
                        "inf" => f64::INFINITY,
                        "-inf" => f64::NEG_INFINITY,
                        text => text.parse().expect("a float's repr reads back"),
                    })
                } else {
                    let (list, left) = count("list").map_or_else(|| (false, count("dict").unwrap()), |n| (true, n));
                    let open = Open {
                        list,
                        left,
                        items: Vec::new(),
                        keys: Vec::new(),
                        key: false,
                    };
                    if left > 0 {
                        stack.push(open);
                        continue;
                    }
                    open.close()
                }
            }
            Json::Number(_) | Json::Array(_) => panic!("not a token: {token}"),
        };
        // the value fills its container's place, which may close the container, and so on up
        loop {
            let Some(open) = stack.last_mut() else {
                done = Some(value);
                break;
            };
            open.items.push(value);
            open.left -= 1;
            open.key = false;
            if open.left > 0 {
                break;
            }
            value = stack.pop().unwrap().close();
        }
    }
    done.expect("the tokens hold a whole value")
}

/// A form written as JSON.
pub fn value(json: &Json) -> Value {
    match json {
        Json::Null => Value::Null,
        Json::Bool(b) => Value::Bool(*b),
        Json::Number(n) => n.as_i64().map_or_else(|| Value::Float(n.as_f64().unwrap()), Value::Int),
        Json::String(text) => Value::Str(text.clone()),
        Json::Array(items) => Value::List(items.iter().map(value).collect()),
        Json::Object(items) => Value::Dict(items.iter().map(|(key, item)| (key.clone(), value(item))).collect()),
    }
}

/// Python's value of a decoded JSON again, to compare with what Rust holds (NaN equal to NaN).
pub fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Float(x), Value::Float(y)) => x.to_bits() == y.to_bits() || (x.is_nan() && y.is_nan()),
        (Value::List(xs), Value::List(ys)) => xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| same(x, y)),
        (Value::Dict(xs), Value::Dict(ys)) => {
            xs.len() == ys.len() && xs.iter().zip(ys).all(|((k, x), (l, y))| k == l && same(x, y))
        }
        _ => a == b,
    }
}

/// The differences found, failing with up to 20 of them when there is any.
pub fn report(what: &str, total: usize, differences: &[String]) {
    assert!(
        differences.is_empty(),
        "{} of {total} {what} differ from Python:\n{}",
        differences.len(),
        differences.iter().take(20).cloned().collect::<Vec<_>>().join("\n")
    );
}

/// A copy of a fixture's data directory: opening a version writes its reader lock, which must not land in the source
/// tree.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn of(data: &Path, name: &str) -> Scratch {
        let scratch = Scratch::empty(name);
        copy_dir(data, &scratch.0);
        scratch
    }

    /// A folder of the test's own, not made yet.
    pub fn empty(name: &str) -> Scratch {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        static MADE: AtomicU64 = AtomicU64::new(0);
        let n = MADE.fetch_add(1, Ordering::Relaxed); // two threads may read the same nanosecond
        let to = std::env::temp_dir().join(format!("wq-core-{name}-{}-{nanos}-{n}", std::process::id()));
        Scratch(to)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}
