//! wq-data's derivations against what the Python exporter stores (tools/diff/derive_fixtures.py): each home's derived
//! fields, derived again from its raw parts, equal the stored ones in every cell.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use wq_data::derive::Cell;
use wq_data::derive::overrides::Loaded;
use wq_data::{Derived, Inputs, derive};
use wq_store::fields::{FREE, LIMITED, MISSING, NO_BAR, NOT_LISTED, SUSPENDED, TRADED, UNKNOWN};
use wq_store::{GridElement, Matrix, Store};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

/// One home: its version opened from a scratch copy, its inputs and what derive makes of them.
struct Home {
    name: String,
    folder: PathBuf,
    store: Store,
    inputs: Inputs,
    derived: Derived,
    scratch: PathBuf,
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.scratch);
    }
}

/// Every home of the fixtures. Opening a version writes its reader lock, so each is opened from a copy.
fn homes() -> Vec<Home> {
    let root = Path::new(FIXTURES);
    let mut folders: Vec<PathBuf> = fs::read_dir(root)
        .map(|entries| {
            entries
                .map(|e| e.unwrap().path())
                .filter(|p| p.join("data").is_dir())
                .collect()
        })
        .unwrap_or_default();
    folders.sort();
    assert!(
        !folders.is_empty(),
        "no fixtures in {FIXTURES}: they are generated, not committed (D20); run `uv run python -m tools.fixtures derive` first"
    );
    folders.into_iter().map(open).collect()
}

fn open(folder: PathBuf) -> Home {
    let name = folder.file_name().unwrap().to_string_lossy().into_owned();
    // Tests run in parallel and the clock can read the same on two of them: the counter keeps their copies apart.
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let scratch = std::env::temp_dir().join(format!("wq-data-{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&scratch); // left by a run that crashed under the same pid
    copy_dir(&folder.join("data"), &scratch);
    let store = Store::open(&scratch).unwrap();
    let overrides = Loaded::read(&scratch).unwrap();
    let inputs = Inputs::read(&store, &overrides).unwrap();
    let derived = derive(&inputs);
    Home {
        name,
        folder,
        store,
        inputs,
        derived,
        scratch,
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

impl Home {
    fn stored<T: GridElement>(&self, field: &str) -> Matrix<T> {
        self.store
            .field::<T>(field)
            .unwrap()
            .matrix(0..self.store.calendar().len())
            .unwrap()
    }

    /// Fails naming the first cells where derived and stored differ.
    fn same<T: GridElement + PartialEq + std::fmt::Debug>(&self, field: &str, derived: &Matrix<T>) {
        let stored = self.stored::<T>(field);
        let (rows, cols) = (stored.rows(), stored.cols());
        let cells = (0..cols).flat_map(|c| (0..rows).map(move |r| (r, c)));
        let differ: Vec<String> = cells
            .filter(|&(r, c)| derived.get(r, c) != stored.get(r, c))
            .map(|(r, c)| {
                format!(
                    "{} {}: {:?}, stored {:?}",
                    self.code(c),
                    self.day(r),
                    derived.get(r, c),
                    stored.get(r, c)
                )
            })
            .collect();
        assert!(
            differ.is_empty(),
            "{} {field}: {} cells differ, first {:?}",
            self.name,
            differ.len(),
            &differ[..differ.len().min(5)]
        );
    }

    fn code(&self, col: usize) -> &str {
        &self.store.codes()[col]
    }

    fn day(&self, row: usize) -> String {
        wq_store::date::iso(self.store.calendar()[row])
    }

    /// breaches.json: the bars Python's limit check finds, as cells.
    fn python_breaches(&self) -> Vec<Cell> {
        let text = fs::read_to_string(self.folder.join("breaches.json")).unwrap();
        let found: Vec<(String, String)> = serde_json::from_str(&text).unwrap();
        let column: HashMap<&str, usize> = self
            .store
            .codes()
            .iter()
            .enumerate()
            .map(|(c, s)| (s.as_str(), c))
            .collect();
        let calendar = self.store.calendar();
        let mut cells: Vec<Cell> = found
            .iter()
            .map(|(code, day)| {
                let row = calendar
                    .binary_search(&wq_store::date::parse_iso(day).unwrap())
                    .unwrap();
                (row, column[code.as_str()])
            })
            .collect();
        cells.sort_by_key(|&(r, c)| (c, r));
        cells
    }
}

#[test]
fn status_is_the_exporters() {
    for home in homes() {
        home.same("status", &home.derived.status);
    }
}

#[test]
fn list_days_and_their_bound_are_the_exporters() {
    for home in homes() {
        home.same("list_days", &home.derived.list_days);
        let stored: Vec<bool> = home
            .store
            .securities()
            .unwrap()
            .iter()
            .map(|s| s.as_ref().is_some_and(|s| s.list_days_bound))
            .collect();
        assert_eq!(home.derived.list_days_bound, stored, "{}", home.name);
    }
}

#[test]
fn delisting_periods_are_the_exporters() {
    for home in homes() {
        home.same("delisting", &home.derived.delisting);
        let stored: Vec<i16> = home
            .store
            .securities()
            .unwrap()
            .iter()
            .map(|s| s.as_ref().map_or(0, |s| s.delisting_days))
            .collect();
        assert_eq!(home.derived.delisting_days, stored, "{}", home.name);
    }
}

#[test]
fn delisting_kinds_are_the_exporters() {
    for home in homes() {
        let securities = home.store.securities().unwrap();
        let stored: Vec<_> = securities
            .iter()
            .map(|s| s.as_ref().and_then(|s| s.delisting.clone()))
            .collect();
        assert_eq!(home.derived.delistings, stored, "{}", home.name);
    }
}

#[test]
fn limits_are_the_exporters() {
    for home in homes() {
        home.same("limit_state", &home.derived.limit_state);
        home.same("limit_up", &home.derived.limit_up);
        home.same("limit_down", &home.derived.limit_down);
    }
}

#[test]
fn breaches_are_the_limit_checks() {
    for home in homes() {
        let mut found: Vec<Cell> = home.derived.breaches.iter().map(|b| b.cell).collect();
        found.sort_by_key(|&(r, c)| (c, r));
        assert_eq!(found, home.python_breaches(), "{}", home.name);
    }
}

/// Not a comparison: the fixtures still hold the cases the comparisons are for.
#[test]
fn the_fixtures_hold_every_case() {
    let homes = homes();
    let count = |f: &dyn Fn(&Home) -> usize| homes.iter().map(f).sum::<usize>();
    let cells = |grid: fn(&Derived) -> &Matrix<i8>, value: i8| {
        count(&|h: &Home| grid(&h.derived).data().iter().filter(|&&v| v == value).count())
    };
    for value in [NOT_LISTED, TRADED, SUSPENDED, MISSING] {
        assert!(cells(|d| &d.status, value) > 0, "no status {value}");
    }
    for value in [NO_BAR, LIMITED, FREE, UNKNOWN] {
        assert!(cells(|d| &d.limit_state, value) > 0, "no limit_state {value}");
    }
    let voided_breaches = count(&|h| {
        h.derived
            .breaches
            .iter()
            .filter(|b| h.inputs.voided.contains(&b.cell))
            .count()
    });
    let voids_alone = count(&|h| {
        h.inputs
            .voided
            .iter()
            .filter(|c| !h.derived.breaches.iter().any(|b| b.cell == **c))
            .count()
    });
    let dropped = count(&|h| h.inputs.dropped.len());
    let periods = count(&|h| h.derived.delisting_days.iter().filter(|&&d| d > 0).count());
    let bounds = count(&|h| h.derived.list_days_bound.iter().filter(|&&b| b).count());
    let unbound = count(&|h| h.derived.list_days_bound.iter().filter(|&&b| !b).count());
    let classified = |by: &'static str, kind: Option<&'static str>| {
        count(&move |h| {
            let found = h.derived.delistings.iter().flatten();
            found.filter(|d| d.by == by && kind.is_none_or(|k| d.kind == k)).count()
        })
    };
    let kinds = ["forced", "merger", "suspension", "unknown"].map(|k| (k, classified("rule", Some(k))));
    let overridden = classified("override", None);
    println!(
        "{} homes: {voided_breaches} breaches voided by their own record, {voids_alone} voids alone, {dropped} dropped bars, \
         {periods} delisting periods, list_days bound {bounds} / not {unbound}",
        homes.len()
    );
    for (what, n) in [
        ("voided breaches", voided_breaches),
        ("voids alone", voids_alone),
        ("dropped", dropped),
        ("periods", periods),
        ("bounds", bounds),
        ("unbound", unbound),
        ("overridden delistings", overridden),
    ] {
        assert!(n > 0, "the fixtures hold no {what}");
    }
    for (kind, n) in kinds {
        assert!(n > 0, "the fixtures hold no delisting the rule classifies {kind}");
    }
}
