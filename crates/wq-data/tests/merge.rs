//! The merge against its Python reference (tools/app_merge): each scenario of the merge fixtures
//! (tools/diff/merge_fixtures.py), merged step by step from a copy of its base, commits versions whose every data file
//! is byte for byte the Python export of the reference's merge; a step the reference stops at stops here with the
//! same kind, and the flag table is the reference's.
//!
//! The fixtures are generated, not committed (D20): `uv run python -m tools.fixtures merge` writes them (CI caches
//! them under a key of their generators). Without them these tests fail; they never pass by skipping.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::Value;
use wq_data::merge::{self, CHECKS, CONFLICTS, KINDS, MergeError, Params, RawInput, Refill};
use wq_source::Table;
use wq_store::date::parse_iso;
use wq_store::{GridElement, Store, read_version};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/merge-fixtures");
const STAMP: &str = "2026-01-01T00:00:00+00:00";

fn fixtures() -> &'static Path {
    let root = Path::new(FIXTURES);
    assert!(
        root.join("flags.json").is_file(),
        "the merge fixtures are missing ({}): generate them with `uv run python -m tools.fixtures merge`",
        root.display()
    );
    root
}

/// Every scenario directory, by name.
fn scenarios() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(fixtures())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.join("base").is_dir())
        .collect();
    found.sort();
    assert!(!found.is_empty(), "no scenario in {}", fixtures().display());
    found
}

/// A copy of a directory in the temporary folder, removed with it: opening a version writes its reader lock, and
/// a merge writes new versions, neither of which may land in the fixtures.
struct Scratch(PathBuf);

impl Scratch {
    fn copy(from: &Path, name: &str) -> Scratch {
        // Tests run in parallel and the clock can read the same on two of them: the counter keeps their copies apart.
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let to = std::env::temp_dir().join(format!("wq-merge-{name}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&to); // left by a run that crashed under the same pid
        copy_dir(from, &to);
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

fn json(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// One step of a scenario: what to merge, the raw answers, and the stop the reference reached, if any.
struct Step {
    params: Params,
    raw: RawInput,
    stop: Option<String>,
    /// The days are the version's: refill them.
    refill: bool,
}

fn steps(scenario: &Path) -> Vec<Step> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(scenario.join("steps"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    dirs.sort_by_key(|d| d.file_name().unwrap().to_string_lossy().parse::<u32>().unwrap());
    dirs.iter().map(|dir| step(dir)).collect()
}

fn step(dir: &Path) -> Step {
    let merge = json(&dir.join("merge.json"));
    let strings = |key: &str| -> Vec<String> {
        merge[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect()
    };
    let raw = dir.join("raw");
    Step {
        params: Params {
            days: strings("days").iter().map(|d| parse_iso(d).unwrap()).collect(),
            factor_codes: strings("factor_codes"),
        },
        raw: RawInput {
            client: merge["client"].as_str().unwrap().to_string(),
            snapshots: tables(&raw.join("daily"), |stem| parse_iso(stem).unwrap()),
            daily_factors: tables(&raw.join("daily_factor"), |stem| parse_iso(stem).unwrap()),
            factors: tables(&raw.join("adjust_factor"), str::to_string),
            stock_basic: raw
                .join("stock_basic.json")
                .exists()
                .then(|| table(&raw.join("stock_basic.json"))),
            index_bars: tables(&raw.join("index_bars"), str::to_string),
            members: tables(&raw.join("members"), str::to_string),
        },
        stop: merge["stop"].as_str().map(str::to_string),
        refill: merge["refill"].as_bool().unwrap(),
    }
}

/// The JSON tables of a folder, keyed by their file stems.
fn tables<K: Ord>(dir: &Path, key: impl Fn(&str) -> K) -> BTreeMap<K, Table> {
    let Ok(entries) = fs::read_dir(dir) else {
        return BTreeMap::new();
    };
    entries
        .map(|e| e.unwrap().path())
        .map(|path| (key(path.file_stem().unwrap().to_str().unwrap()), table(&path)))
        .collect()
}

/// One JSON table: {"fields", "rows"}.
fn table(path: &Path) -> Table {
    let value = json(path);
    let texts = |v: &Value| -> Vec<String> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_str().unwrap().into())
            .collect()
    };
    Table {
        fields: texts(&value["fields"]),
        rows: value["rows"].as_array().unwrap().iter().map(texts).collect(),
    }
}

/// Plan and commit one step on root.
fn run(root: &Path, step: &Step) -> Result<u64, MergeError> {
    let store = Store::open(root).unwrap();
    let plan = if step.refill {
        let mut refill = Refill::begin(&store, &step.raw.client, &step.params.days)?;
        for day in refill.days().to_vec() {
            refill.day(step.raw.snapshots.get(&day), step.raw.daily_factors.get(&day))?;
        }
        refill.finish()?
    } else {
        merge::plan(&store, &step.raw, &step.params)?
    };
    drop(store);
    merge::commit(root, plan, Some(STAMP.into()))
}

#[test]
fn every_version_is_the_python_bytes() {
    let (mut differences, mut versions, mut stops, mut files) = (Vec::new(), 0, 0, 0);
    for scenario in scenarios() {
        let name = scenario.file_name().unwrap().to_string_lossy().to_string();
        let scratch = Scratch::copy(&scenario.join("base"), &name);
        let expected = scenario.join("expected");
        for (k, step) in steps(&scenario).iter().enumerate() {
            match (run(&scratch.0, step), &step.stop) {
                (Ok(version), None) => {
                    let reason = if step.refill { "refill" } else { "daily_update" };
                    differences.extend(compare(&name, &scratch.0, &expected, (version, reason)));
                    versions += 1;
                    files += read_version(&expected, version).unwrap().all_files().len();
                }
                (Err(MergeError::Stop(stop)), Some(kind)) if stop.kind() == kind => stops += 1,
                (outcome, stop) => {
                    differences.push(format!("{name} step {}: {outcome:?}, the reference: {stop:?}", k + 1))
                }
            }
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
    println!("{versions} versions merged with all {files} data files the reference's, {stops} stops the reference's");
    assert!(
        versions >= 8 && stops >= 8,
        "the fixtures hold fewer merges or stops than they should"
    );
}

/// The data files of version in root against the same version of expected, and its reason: one line per difference.
fn compare(name: &str, root: &Path, expected: &Path, (version, reason): (u64, &str)) -> Vec<String> {
    let (ours, theirs) = (
        read_version(root, version).unwrap(),
        read_version(expected, version).unwrap(),
    );
    let mut found = Vec::new();
    for (role, entry) in &theirs.files {
        match ours.files.get(role) {
            Some(mine) if mine.sha256 == entry.sha256 => {}
            _ => found.push(format!(
                "{name} v{version} {role}: {}",
                file_difference(root, expected, version, role)
            )),
        }
    }
    for (field, entry) in &theirs.grid {
        let blocks = |e: &wq_store::version::GridEntry| -> Vec<(i32, u64, String)> {
            e.blocks.iter().map(|b| (b.year, b.cols, b.sha256.clone())).collect()
        };
        if ours.grid.get(field).map(blocks) != Some(blocks(entry)) {
            found.push(format!(
                "{name} v{version} grid {field}: {}",
                cell_difference(root, expected, version, field)
            ));
        }
    }
    if ours.reason.code != reason {
        found.push(format!("{name} v{version}: reason {}", ours.reason.code));
    }
    found
}

/// Where a file differs: the first differing line of an issues or securities file, else the sizes.
fn file_difference(root: &Path, expected: &Path, version: u64, role: &str) -> String {
    let bytes = |dir: &Path| {
        let doc = read_version(dir, version).unwrap();
        doc.files
            .get(role)
            .map(|f| fs::read(dir.join(&f.path)).unwrap())
            .unwrap_or_default()
    };
    let (ours, theirs) = (bytes(root), bytes(expected));
    if role == "issues" || role == "meta/securities" {
        let (a, b) = (String::from_utf8_lossy(&ours), String::from_utf8_lossy(&theirs));
        let split = |text: &str| -> Vec<String> { text.replace("},{", "},\n{").lines().map(str::to_string).collect() };
        let (a, b) = (split(&a), split(&b));
        let only_ours: Vec<&String> = a.iter().filter(|l| !b.contains(l)).take(5).collect();
        let only_theirs: Vec<&String> = b.iter().filter(|l| !a.contains(l)).take(5).collect();
        return format!("ours only {only_ours:#?}\n  the reference's only {only_theirs:#?}");
    }
    format!("{} bytes, the reference's {}", ours.len(), theirs.len())
}

/// The first few cells where a grid field differs.
fn cell_difference(root: &Path, expected: &Path, version: u64, field: &str) -> String {
    let open = |dir: &Path| {
        let copy = Scratch::copy(dir, "cells");
        let store = Store::open_version(&copy.0, version).unwrap();
        (copy, store)
    };
    let ((_a, ours), (_b, theirs)) = (open(root), open(expected));
    let spec = wq_store::fields::spec(field).unwrap();
    match spec.dtype {
        wq_store::DType::I8 => cells::<i8>(&ours, &theirs, field),
        wq_store::DType::I16 => cells::<i16>(&ours, &theirs, field),
        wq_store::DType::I32 => cells::<i32>(&ours, &theirs, field),
        wq_store::DType::I64 => cells::<i64>(&ours, &theirs, field),
        _ => cells::<f64>(&ours, &theirs, field),
    }
}

fn cells<T: GridElement + std::fmt::Debug>(ours: &Store, theirs: &Store, field: &str) -> String {
    let (a, b) = (ours.field::<T>(field).unwrap(), theirs.field::<T>(field).unwrap());
    if a.shape() != b.shape() {
        return format!("shape {:?}, the reference's {:?}", a.shape(), b.shape());
    }
    let (rows, cols) = a.shape();
    let mut found = Vec::new();
    for col in 0..cols {
        for row in 0..rows {
            let (x, y) = (a.get(row, col), b.get(row, col));
            let (u, v) = (x.as_f64(), y.as_f64());
            if u == v || (u.is_nan() && v.is_nan()) {
                continue;
            }
            let code = &ours.codes()[col];
            found.push(format!(
                "{code} {}: {x:?} vs {y:?}",
                wq_store::date::iso(ours.calendar()[row])
            ));
        }
    }
    format!("{} cells, {:?}", found.len(), &found[..found.len().min(5)])
}

#[test]
fn the_flag_table_is_the_references() {
    let flags = json(&fixtures().join("flags.json"));
    let kinds: Vec<Vec<String>> = serde_json::from_value(flags["kinds"].clone()).unwrap();
    let ours: Vec<Vec<String>> = KINDS
        .iter()
        .map(|(k, t, a)| vec![k.to_string(), t.to_string(), a.to_string()])
        .collect();
    assert_eq!(ours, kinds);
    let checks: Vec<(String, String, Vec<String>)> = serde_json::from_value(flags["checks"].clone()).unwrap();
    let ours: Vec<(String, String, Vec<String>)> = CHECKS
        .iter()
        .map(|c| {
            (
                c.kind.into(),
                c.name.into(),
                c.fields.iter().map(|f| f.to_string()).collect(),
            )
        })
        .collect();
    assert_eq!(ours, checks);
    let conflicts: Vec<(String, Vec<String>)> = serde_json::from_value(flags["conflicts"].clone()).unwrap();
    let ours: Vec<(String, Vec<String>)> = CONFLICTS
        .iter()
        .map(|(kind, fields)| (kind.to_string(), fields.iter().map(|f| f.to_string()).collect()))
        .collect();
    assert_eq!(ours, conflicts);
}

#[test]
fn a_plan_made_before_another_commit_stops_and_writes_nothing() {
    let scenario = fixtures().join("plain");
    let scratch = Scratch::copy(&scenario.join("base"), "stale");
    let first = &steps(&scenario)[0];
    let plan = |root: &Path| merge::plan(&Store::open(root).unwrap(), &first.raw, &first.params).unwrap();
    let (early, late) = (plan(&scratch.0), plan(&scratch.0));
    let version = merge::commit(&scratch.0, early, Some(STAMP.into())).unwrap();
    match merge::commit(&scratch.0, late, Some(STAMP.into())) {
        Err(MergeError::Stop(stop)) => assert_eq!(stop.kind(), "stale_plan"),
        other => panic!("the stale plan gave {other:?}"),
    }
    assert_eq!(Store::open(&scratch.0).unwrap().id(), version);
}
