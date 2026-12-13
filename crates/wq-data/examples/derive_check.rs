//! Derive a data directory's fields again from its raw parts and count the cells that differ from the ones stored,
//! field by field, and the limit check's breaches against the version's limit_breach records, or against a
//! breaches.json ([[code, YYYY-MM-DD], ...], e.g. Python's check_store on the home the directory was exported from).
//!
//! Run: cargo run --release -p wq-data --example derive_check -- <data dir> [breaches.json]
//! Opening a version writes its reader lock into the directory: point it at a copy, never at someone's data.

use std::collections::HashSet;
use std::path::Path;
use std::time::Instant;

use wq_data::derive::overrides::Loaded;
use wq_data::{Inputs, derive};
use wq_store::date::{iso, parse_iso};
use wq_store::{GridElement, Matrix, Store};

fn main() {
    let dir = std::env::args()
        .nth(1)
        .expect("usage: derive_check <data dir> [breaches.json]");
    let expected = std::env::args().nth(2);
    let store = Store::open(&dir).expect("a data directory");
    let began = Instant::now();
    let overrides = Loaded::read(Path::new(&dir)).expect("a usable overrides file");
    let inputs = Inputs::read(&store, &overrides).expect("its raw parts");
    let read = began.elapsed();
    let derived = derive(&inputs);
    println!(
        "{dir}: version {}, {} days × {} codes; read {:.1} s, derived {:.1} s",
        store.id(),
        inputs.calendar.len(),
        inputs.securities.len(),
        read.as_secs_f64(),
        (began.elapsed() - read).as_secs_f64()
    );
    compare(&store, "status", &derived.status);
    compare(&store, "list_days", &derived.list_days);
    compare(&store, "delisting", &derived.delisting);
    compare(&store, "limit_state", &derived.limit_state);
    compare(&store, "limit_up", &derived.limit_up);
    compare(&store, "limit_down", &derived.limit_down);
    let securities = store.securities().unwrap();
    let held = securities.iter().flatten().count();
    let bound = securities
        .iter()
        .zip(&derived.list_days_bound)
        .filter(|(s, b)| s.as_ref().is_some_and(|s| s.list_days_bound != **b));
    let days = securities
        .iter()
        .zip(&derived.delisting_days)
        .filter(|(s, d)| s.as_ref().is_some_and(|s| s.delisting_days != **d));
    println!("list_days_bound: {} of {held} securities differ", bound.count());
    println!("delisting_days: {} of {held} securities differ", days.count());
    let cells: Vec<_> = derived.breaches.iter().map(|b| b.cell).collect();
    breaches(&store, &cells, expected.as_deref());
}

/// Prints how many cells of field differ, and the first few.
fn compare<T: GridElement + PartialEq + std::fmt::Debug>(store: &Store, field: &str, derived: &Matrix<T>) {
    let stored = store
        .field::<T>(field)
        .unwrap()
        .matrix(0..store.calendar().len())
        .unwrap();
    let (rows, cols) = (stored.rows(), stored.cols());
    let differ: Vec<(usize, usize)> = (0..cols)
        .flat_map(|c| (0..rows).map(move |r| (r, c)))
        .filter(|&(r, c)| derived.get(r, c) != stored.get(r, c))
        .collect();
    println!("{field}: {} of {} cells differ", differ.len(), rows * cols);
    for &(r, c) in differ.iter().take(5) {
        let (code, day) = (&store.codes()[c], iso(store.calendar()[r]));
        println!(
            "  {code} {day}: derived {:?}, stored {:?}",
            derived.get(r, c),
            stored.get(r, c)
        );
    }
}

/// Prints the breaches found against the version's limit_breach records, or against those a breaches.json lists.
fn breaches(store: &Store, found: &[(usize, usize)], expected: Option<&str>) {
    let calendar = store.calendar();
    let recorded: HashSet<(String, i32)> = match expected {
        Some(path) => {
            let listed: Vec<(String, String)> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
            listed
                .into_iter()
                .map(|(code, day)| (code, parse_iso(&day).unwrap()))
                .collect()
        }
        None => store
            .issues()
            .unwrap()
            .into_iter()
            .filter(|i| i.kind == "limit_breach")
            .map(|i| (i.code, parse_iso(&i.date).unwrap()))
            .collect(),
    };
    let found: HashSet<(String, i32)> = found
        .iter()
        .map(|&(r, c)| (store.codes()[c].clone(), calendar[r]))
        .collect();
    let unrecorded = found.difference(&recorded).count();
    let unfound: Vec<_> = recorded.difference(&found).collect();
    println!(
        "breaches: {} found, {} expected; {unrecorded} found but not expected, {} expected but not found",
        found.len(),
        recorded.len(),
        unfound.len()
    );
    for (code, day) in unfound.iter().take(5) {
        println!("  expected, not found: {code} {}", iso(*day));
    }
}
