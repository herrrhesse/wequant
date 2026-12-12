//! The Python exporter's output (tests/fixtures/demo-small, written by python -m tools.app_export.fixture from the
//! synthetic demo home) passes the validator, and the Rust reader reads from it exactly the values the Python panel
//! reads from the home: floats bit for bit, integers equal.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use wq_store::{Matrix, Store, fields, validate, views};

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/demo-small");

/// A copy of the fixture's data directory: opening a version writes its reader lock, which must not land in the
/// source tree.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let to = std::env::temp_dir().join(format!("wq-store-fixture-{}-{nanos}", std::process::id()));
        copy_dir(&Path::new(FIXTURE).join("data"), &to);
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
    serde_json::from_slice(&fs::read(Path::new(FIXTURE).join("expected.json")).unwrap()).unwrap()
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
    for (name, cells) in want["f64"].as_object().unwrap() {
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
        let found: Vec<String> = found.iter().map(|v| format!("{:016x}", v.to_bits())).collect();
        assert_eq!(serde_json::to_value(&found).unwrap(), *cells, "{name}");
        checked += 1;
    }
    for (name, cells) in want["int"].as_object().unwrap() {
        let found: Vec<i64> = match name.as_str() {
            "status" | "st" | "tradestatus" | "limit_state" => {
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
                let index = other.strip_prefix("member:").expect("a known int key");
                pick(&views::member(&store, index, all.clone()).unwrap(), &cols)
                    .into_iter()
                    .map(i64::from)
                    .collect()
            }
        };
        assert_eq!(serde_json::to_value(&found).unwrap(), *cells, "{name}");
        checked += 1;
    }
    assert_eq!(checked, 18, "every expected matrix was compared");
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
    // The fixture holds what it is meant to: a missing day, an ST stock, an adjustment, membership.
    let status = &want["int"]["status"];
    assert!(
        status.as_array().unwrap().iter().any(|s| s == 3),
        "a dropped bar reads as missing"
    );
    assert!(store.table(fields::FACTORS.role).unwrap().rows() > codes.len());
}
