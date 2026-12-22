//! How long evaluate_all takes on an App data directory (tools/evaluate_speed.py runs it in release mode).
//!
//! Run: cargo run --release -p wq-core --example evaluate_speed -- <request.json>
//! The request: {"data": dir, "codes": [..] or null, "roots": {name: form}, "runs": n}. Prints JSON seconds per run,
//! after one run that warms the page cache:
//! - cold: evaluate_all on a fresh panel, its fields read on the way;
//! - warm: again on the same panel with a fresh cache (its fields already read, as a resident panel's are);
//! - cached: again with the first cache, every root found in it;
//! - roots: each root alone on the warm panel.

use std::collections::HashMap;
use std::time::Instant;

use serde_json::{Value as Json, json};
use wq_core::expr::{Cache, Expr, Value, evaluate, evaluate_all, from_form};
use wq_core::panel::{Load, Panel};
use wq_store::Store;

fn main() {
    let path = std::env::args().nth(1).expect("a request file");
    let request: Json = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let codes: Option<Vec<String>> = request["codes"]
        .as_array()
        .map(|codes| codes.iter().map(|c| c.as_str().unwrap().to_string()).collect());
    let roots: Vec<(String, Expr)> = request["roots"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(name, form)| (name.clone(), from_form(&value(form)).unwrap()))
        .collect();
    let named: Vec<(&str, &Expr)> = roots.iter().map(|(name, expr)| (name.as_str(), expr)).collect();
    let load = Load {
        codes: codes.as_deref(),
        ..Load::default()
    };
    let mut times: HashMap<&str, Vec<f64>> = HashMap::new();
    let mut per_root = vec![Vec::new(); roots.len()];
    let mut shape = (0, 0);
    for run in 0..=request["runs"].as_u64().unwrap() {
        let mut lap = Lap(Instant::now(), Vec::new());
        let store = Store::open(request["data"].as_str().unwrap()).unwrap();
        let panel = Panel::load(&store, load).unwrap();
        lap.mark("open");
        let cache = Cache::default();
        evaluate_all(&named, &panel, Some(&cache), &HashMap::new()).unwrap();
        lap.mark("cold");
        evaluate_all(&named, &panel, Some(&Cache::default()), &HashMap::new()).unwrap();
        lap.mark("warm");
        let found = evaluate_all(&named, &panel, Some(&cache), &HashMap::new()).unwrap();
        lap.mark("cached");
        assert_eq!(cache.hits() as usize, roots.len(), "every root found in the cache");
        shape = found[0].1.shape();
        for (at, (_, expr)) in roots.iter().enumerate() {
            let started = Instant::now();
            evaluate(expr, &panel, None, &HashMap::new()).unwrap();
            per_root[at].push(started.elapsed().as_secs_f64());
        }
        if run > 0 {
            for (stage, seconds) in lap.1 {
                times.entry(stage).or_default().push(seconds);
            }
        }
    }
    let roots: serde_json::Map<String, Json> = roots
        .iter()
        .zip(per_root)
        .map(|((name, _), seconds)| (name.clone(), json!(seconds[1..])))
        .collect();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    println!(
        "{}",
        json!({"shape": [shape.0, shape.1], "threads": threads, "times": times, "roots": roots})
    );
}

/// Seconds of each stage since the previous mark.
struct Lap(Instant, Vec<(&'static str, f64)>);

impl Lap {
    fn mark(&mut self, stage: &'static str) {
        let now = Instant::now();
        self.1.push((stage, (now - self.0).as_secs_f64()));
        self.0 = now;
    }
}

/// A form's JSON as an expression value: integers stay integers, numbers with a point or exponent are floats.
fn value(json: &Json) -> Value {
    match json {
        Json::Null => Value::Null,
        Json::Bool(b) => Value::Bool(*b),
        Json::Number(n) => n.as_i64().map_or_else(|| Value::Float(n.as_f64().unwrap()), Value::Int),
        Json::String(s) => Value::Str(s.clone()),
        Json::Array(items) => Value::List(items.iter().map(value).collect()),
        Json::Object(pairs) => Value::Dict(pairs.iter().map(|(k, v)| (k.clone(), value(v))).collect()),
    }
}
