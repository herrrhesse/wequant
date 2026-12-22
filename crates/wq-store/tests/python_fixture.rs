//! The Python exporter's output (tests/fixtures/demo-small, written by python -m tools.fixtures store from the
//! synthetic demo home) passes the validator, and the Rust reader reads from it exactly the values the Python panel
//! reads from the home: floats bit for bit, integers equal. expected.json holds each matrix as the sha256 of its cells
//! column by column (little-endian f64, or i64 for integers and flags): the repository keeps no table of values.
//! scopes.json holds how Python reads a manifest's scope key, which the reader of a version's scope must match.
//!
//! The fixture is generated, not committed (D20): `uv run python -m tools.fixtures store` writes it (CI caches it under
//! a key of its generators). Without it these tests fail; they never pass by skipping.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};
use wq_store::date::{iso, parse_iso};
use wq_store::scope::{self, Layer};
use wq_store::version::VersionDoc;
use wq_store::{Matrix, Store, fields, issue_lines, read_version, sha256_hex, validate, views};

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/demo-small");

/// The fixture's folder, or a failure that says how to generate it.
fn fixture() -> &'static Path {
    let root = Path::new(FIXTURE);
    for needed in ["data/manifest.json", "expected.json", "scopes.json"] {
        assert!(
            root.join(needed).is_file(),
            "the test fixture {} is missing ({needed}): generate it with `uv run python -m tools.fixtures store`",
            root.display(),
        );
    }
    root
}

/// A copy of the fixture's data directory: opening a version writes its reader lock, which must not land in the
/// source tree.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        static MADE: AtomicU64 = AtomicU64::new(0);
        let n = MADE.fetch_add(1, Ordering::Relaxed); // two threads may read the same nanosecond
        let to = std::env::temp_dir().join(format!("wq-store-fixture-{}-{nanos}-{n}", std::process::id()));
        copy_dir(&fixture().join("data"), &to);
        Scratch(to)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn copy_dir(from: &Path, to: &Path) {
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

fn expected() -> Value {
    serde_json::from_slice(&fs::read(fixture().join("expected.json")).unwrap()).unwrap()
}

/// The columns of m, chosen and ordered as cols, column by column.
fn pick<T: Copy>(m: &Matrix<T>, cols: &[usize]) -> Vec<T> {
    cols.iter().flat_map(|&c| m.column(c).iter().copied()).collect()
}

#[test]
fn the_python_export_validates_without_a_warning() {
    let copy = Scratch::new();
    let report = validate(&copy.0);
    assert!(report.problems.is_empty(), "{report}");
    assert!(report.cells > 0);
}

#[test]
fn the_rust_reader_reads_what_the_python_panel_reads() {
    let copy = Scratch::new();
    let want = expected();
    let store = Store::open(&copy.0).unwrap();
    let all = 0..store.calendar().len();
    let dates: Vec<String> = store.calendar().iter().map(|&d| wq_store::date::iso(d)).collect();
    assert_eq!(serde_json::to_value(&dates).unwrap(), want["dates"]);
    let codes: Vec<&str> = want["codes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap())
        .collect();
    let cols: Vec<usize> = codes.iter().map(|c| store.column_of(c).unwrap()).collect();
    let i32s = |name: &str| store.field::<i32>(name).unwrap().matrix(all.clone()).unwrap();
    let state = store.field::<i8>("limit_state").unwrap().matrix(all.clone()).unwrap();
    let mut checked = 0;
    for (name, digest) in want["f64"].as_object().unwrap() {
        let found: Vec<f64> = match name.as_str() {
            "open" | "high" | "low" | "close" | "preclose" => pick(&views::yuan(&i32s(name)), &cols),
            "volume" => pick(
                &views::shares(&store.field::<i64>("volume").unwrap().matrix(all.clone()).unwrap()),
                &cols,
            ),
            "amount" => pick(
                &store.field::<f64>("amount").unwrap().matrix(all.clone()).unwrap(),
                &cols,
            ),
            "factor" => pick(&views::factor(&store, all.clone()).unwrap(), &cols),
            "limit_up" => pick(&views::limit_yuan(&i32s("limit_up"), &state, f64::INFINITY), &cols),
            "limit_down" => pick(
                &views::limit_yuan(&i32s("limit_down"), &state, f64::NEG_INFINITY),
                &cols,
            ),
            other => {
                let code = other.strip_prefix("index_close:").expect("a known f64 key");
                views::index_close(&store, code, all.clone()).unwrap()
            }
        };
        let bytes: Vec<u8> = found.iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(
            sha256_hex(&bytes),
            *digest,
            "{name}: {:?}",
            &found[..found.len().min(40)]
        );
        checked += 1;
    }
    for (name, digest) in want["i64"].as_object().unwrap() {
        let found: Vec<i64> = match name.as_str() {
            "status" | "st" | "tradestatus" | "limit_state" | "preclose_source" => {
                pick(&store.field::<i8>(name).unwrap().matrix(all.clone()).unwrap(), &cols)
                    .into_iter()
                    .map(i64::from)
                    .collect()
            }
            "list_days" | "delisting" => pick(&store.field::<i16>(name).unwrap().matrix(all.clone()).unwrap(), &cols)
                .into_iter()
                .map(i64::from)
                .collect(),
            other => {
                let index = other.strip_prefix("member:").expect("a known i64 key");
                pick(&views::member(&store, index, all.clone()).unwrap(), &cols)
                    .into_iter()
                    .map(i64::from)
                    .collect()
            }
        };
        let bytes: Vec<u8> = found.iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(
            sha256_hex(&bytes),
            *digest,
            "{name}: {:?}",
            &found[..found.len().min(40)]
        );
        checked += 1;
    }
    assert_eq!(checked, 19, "every expected matrix was compared");
    let securities = store.securities().unwrap();
    let held: Vec<&wq_store::Security> = cols.iter().map(|&c| securities[c].as_ref().unwrap()).collect();
    let vectors = &want["vectors"];
    assert_eq!(
        serde_json::to_value(held.iter().map(|s| &s.board).collect::<Vec<_>>()).unwrap(),
        vectors["boards"]
    );
    assert_eq!(
        serde_json::to_value(held.iter().map(|s| &s.exchange).collect::<Vec<_>>()).unwrap(),
        vectors["exchanges"]
    );
    assert_eq!(
        serde_json::to_value(held.iter().map(|s| s.name.is_some()).collect::<Vec<_>>()).unwrap(),
        vectors["named"]
    );
    let bound: Vec<bool> = held.iter().map(|s| s.list_days_bound).collect();
    assert_eq!(serde_json::to_value(bound).unwrap(), vectors["list_days_bound"]);
    let days: Vec<i16> = held.iter().map(|s| s.delisting_days).collect();
    assert_eq!(serde_json::to_value(days).unwrap(), vectors["delisting_days"]);
    // The fixture holds what it is meant to (fixture.py checks the missing bar, the ST stock and the index): a missing
    // day and an adjustment beyond each code's first factor.
    let status = pick(
        &store.field::<i8>("status").unwrap().matrix(all.clone()).unwrap(),
        &cols,
    );
    assert!(status.contains(&fields::MISSING), "a dropped bar reads as missing");
    assert!(store.table(fields::FACTORS.role).unwrap().rows() > codes.len());
}

/// The Rust issues writer puts the rows back byte for byte as the Python exporter wrote them.
#[test]
fn issues_written_back_are_the_python_bytes() {
    let scratch = Scratch::new();
    let store = Store::open(&scratch.0).unwrap();
    let issues = store.issues().unwrap();
    assert!(
        issues.iter().any(|i| i.detail.is_some()),
        "the fixture has issues with a detail"
    );
    let bytes = issue_lines(&issues).unwrap();
    assert_eq!(sha256_hex(&bytes), store.doc().files[fields::ISSUES].sha256);
}

/// layers and covers as scopes.json writes Python's: each layer's scope and since, then (code, since) pairs.
fn read_as_json(found: &[Layer]) -> Value {
    let layers: Vec<Value> = found
        .iter()
        .map(|l| json!({"all": l.scope.all, "indexes": l.scope.indexes, "stocks": l.scope.stocks, "since": iso(l.since)}))
        .collect();
    let covers: Vec<Value> = scope::covers(found)
        .into_iter()
        .map(|(code, since)| json!([code, iso(since)]))
        .collect();
    json!({"layers": layers, "covers": covers})
}

/// Every scope key reads as wequant.data.scope reads it: the same layers in the same order, covering the same codes
/// from the same days, or refused with Python's ValueError; no key is every stock from the first trading day.
#[test]
fn a_scope_key_reads_as_python_reads_it() {
    let text = fs::read_to_string(fixture().join("scopes.json")).unwrap();
    let cases: Vec<Value> = serde_json::from_str(&text).unwrap();
    let exported = serde_json::to_value(read_version(&fixture().join("data"), 1).unwrap()).unwrap();
    for case in &cases {
        // The exported version file with the case's manifest keys and first day, read as the App reads a version.
        let mut doc = exported.clone();
        doc.as_object_mut().unwrap().remove("scope");
        doc.as_object_mut()
            .unwrap()
            .extend(case["manifest"].as_object().unwrap().clone());
        doc["calendar"]["first"] = case["first"].clone();
        let doc: VersionDoc = serde_json::from_value(doc).unwrap();
        let found = match scope::held(&doc) {
            Ok(found) => read_as_json(&found),
            Err(error) => json!({ "error": error }),
        };
        let mut expected = case.clone();
        for key in ["case", "manifest", "first"] {
            expected.as_object_mut().unwrap().remove(key);
        }
        assert_eq!(found, expected, "{}", case["case"]);
    }
    assert!(
        cases.len() >= 19,
        "scopes.json holds {} cases, fewer than it should",
        cases.len()
    );
}

/// The demo home has no scope key, so its export has none, and the version holds every stock from its first day.
#[test]
fn the_export_of_a_home_without_a_scope_has_none() {
    let doc = read_version(&fixture().join("data"), 1).unwrap();
    assert_eq!(doc.scope, None);
    let first = parse_iso(doc.calendar.first.as_deref().unwrap()).unwrap();
    assert_eq!(scope::held(&doc).unwrap(), scope::layers(None, first).unwrap());
    assert_eq!(scope::held(&doc).unwrap()[0].scope, scope::Scope::every_stock());
}
