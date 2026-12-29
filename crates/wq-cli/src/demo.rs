//! `wq demo`: a data directory to try WeQuant on and for the end-to-end tests, made by the App's own operations: a
//! first build from the demo market (wq_data::fake::demo), served on this computer, and two strategies saved.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};
use wq_service::{Context, call_in};
use wq_source::fake::FakeServer;

/// The stocks a demo directory has data of.
#[derive(Clone, Copy, clap::ValueEnum)]
pub enum Scope {
    /// Every one.
    All,
    /// The members of 沪深300 alone, those that left it included.
    Csi300,
}

pub fn make(dir: &Path, scope: Scope) -> Result<Value, String> {
    if dir.exists() {
        return Err(format!("{} is there already", dir.display()));
    }
    set_the_clock().map_err(|why| format!("the clock: {why}"))?;
    let server = FakeServer::answering(wq_data::fake::demo());
    let context = Context {
        home: Some(dir.to_path_buf()),
        baostock: Some(server.address()),
        ..Context::default()
    };
    let ask = |operation: &str, request: Value| {
        call_in(&context, operation, request).map_err(|error| format!("{operation}: {error}"))
    };
    let scope = match scope {
        Scope::All => json!({"all": true}),
        Scope::Csi300 => json!({"indexes": ["000300.SH"]}),
    };
    let built = ask("data_build", json!({"years": 3, "scope": scope}))?;
    if built["status"] != "built" {
        return Err(format!("data_build: {built}"));
    }
    for (id, name, strategy) in strategies() {
        ask("strategy_save", json!({"id": id, "name": name, "strategy": strategy}))?;
    }
    let told = ["version", "first", "last", "days", "stocks"].map(|field| (field.to_string(), built[field].clone()));
    Ok(Value::Object(told.into_iter().collect()))
}

/// The morning after the market's last day: what the data says of when it was made.
fn set_the_clock() -> Result<(), String> {
    let file = std::env::temp_dir().join(format!("wq-demo-clock-{}", std::process::id()));
    fs::write(&file, "2026-01-01T01:00:00+00:00").map_err(|error| error.to_string())?;
    let set = crate::follow(&file);
    let _ = fs::remove_file(&file); // the time goes on without it
    set
}

fn strategies() -> [(&'static str, &'static str, Value); 2] {
    let gain = json!(["DIV", "adj_close", ["REF", "adj_close", 20]]);
    let calm = json!(["SUB", 0.0, ["STD", ["DIV", "close", ["REF", "close", 1]], 20]]);
    [
        (
            "demo-momentum",
            "演示：20 日动量前 10",
            json!({"factors": [{"name": "mom20", "expr": gain}], "top_n": 10}),
        ),
        (
            "demo-csi300",
            "演示：000300 成分里低波动前 5",
            json!({
                "pool": {"index": "000300.SH", "exclude_st": true},
                "factors": [{"name": "lowvol", "expr": calm}],
                "top_n": 5,
            }),
        ),
    ]
}
