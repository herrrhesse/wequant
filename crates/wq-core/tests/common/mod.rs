//! What the tests share: folders of their own, and homes and markets made in code.

#![allow(dead_code)] // each test file uses part of it

pub mod home;
pub mod market;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value as Json;
use wq_core::expr::Value;
use wq_store::Store;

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

/// The home written to a folder of its own, and opened.
pub fn stored(home: &home::Home, name: &str) -> (Scratch, Store) {
    let folder = Scratch::empty(name);
    home.write(&folder.0);
    let store = Store::open(&folder.0).unwrap();
    (folder, store)
}

/// A folder that goes when the test ends.
pub struct Scratch(pub PathBuf);

impl Scratch {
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
