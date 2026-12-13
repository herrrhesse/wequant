//! Refill a data directory from a folder of text snapshots (tools/app_raw writes one from a WeQuant home's raw layer,
//! tools/diff/merge_fixtures one per refill step): merge.json names the days and the BaoStock client,
//! raw/daily/<YYYY-MM-DD>.json holds each day's snapshot and raw/daily_factor/<YYYY-MM-DD>.json its daily factor
//! table, if fetched. Prints the new version and its data_issues rows by kind.
//!
//! Run: cargo run --release -p wq-data --example refill -- <data dir> <snapshot folder>
//! It commits a version: point it at a copy, never at someone's data.

use std::path::Path;
use std::time::Instant;

use serde_json::Value;
use wq_data::merge::{self, Refill};
use wq_source::Table;
use wq_store::Store;
use wq_store::date::parse_iso;

fn main() {
    let mut args = std::env::args().skip(1);
    let usage = "usage: refill <data dir> <snapshot folder>";
    let (dir, folder) = (args.next().expect(usage), args.next().expect(usage));
    let folder = Path::new(&folder);
    let spec = json(&folder.join("merge.json"));
    let client = spec["client"].as_str().expect("merge.json's client");
    let days: Vec<i32> = spec["days"]
        .as_array()
        .expect("merge.json's days")
        .iter()
        .map(|d| parse_iso(d.as_str().unwrap()).expect("a day"))
        .collect();
    let began = Instant::now();
    let store = Store::open(&dir).expect("a data directory");
    let plan = refilled(&store, client, &days, folder).unwrap_or_else(|e| panic!("{e}"));
    let planned = began.elapsed();
    drop(store);
    let added = plan.added.clone();
    let version = merge::commit(Path::new(&dir), plan, None).unwrap_or_else(|e| panic!("{e}"));
    println!(
        "{dir}: version {version} refilled {} days; planned {:.1} s, committed {:.1} s",
        days.len(),
        planned.as_secs_f64(),
        (began.elapsed() - planned).as_secs_f64()
    );
    println!("{}", serde_json::to_string_pretty(&added).unwrap());
}

/// The plan of the refill, the snapshots read one day at a time.
fn refilled(store: &Store, client: &str, days: &[i32], folder: &Path) -> merge::Result<merge::Plan> {
    let mut refill = Refill::begin(store, client, days)?;
    for day in refill.days().to_vec() {
        let file = |kind: &str| folder.join(format!("raw/{kind}/{}.json", wq_store::date::iso(day)));
        let (snapshot, factor) = (table(&file("daily")), table(&file("daily_factor")));
        refill.day(snapshot.as_ref(), factor.as_ref())?;
    }
    refill.finish()
}

fn json(path: &Path) -> Value {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A {"fields", "rows"} table of text; None when the file does not exist.
fn table(path: &Path) -> Option<Table> {
    if !path.exists() {
        return None;
    }
    let value = json(path);
    let texts = |v: &Value| -> Vec<String> {
        v.as_array()
            .expect("an array")
            .iter()
            .map(|s| s.as_str().expect("text").to_string())
            .collect()
    };
    Some(Table {
        fields: texts(&value["fields"]),
        rows: value["rows"].as_array().expect("rows").iter().map(texts).collect(),
    })
}
