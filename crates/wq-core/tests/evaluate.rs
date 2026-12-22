//! evaluate_all against Python's (tools/diff/evaluate_fixtures.py): the panel fixture's data exported to the App format,
//! every expression's grid compared cell for cell by its sha256 (LN within wq-kernels' one last bit), and the cache's
//! counts after each call.

mod common;

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::decode;
use serde_json::Value as Json;
use wq_core::expr::{Cache, Expr, Grid, evaluate, evaluate_all, from_form, panel_key, vocab};
use wq_core::panel::{Load, Panel, PanelError};
use wq_kernels::ndarray::Array2;
use wq_store::date::parse_iso;
use wq_store::{Store, VersionMeta, Writer, sha256_hex};

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/evaluate-fixtures");

/// How far LN may be from the fixtures (wq-kernels' LIBM_ULPS): the C libraries of two machines may round apart.
const LIBM_ULPS: u64 = 1;

/// The fixture's folder, or a failure that says how to generate it.
fn fixture() -> &'static Path {
    let root = Path::new(FIXTURE);
    for needed in ["data/manifest.json", "expected.json"] {
        assert!(
            root.join(needed).is_file(),
            "the test fixture {} is missing ({needed}): generate it with `uv run python -m tools.fixtures evaluate`",
            root.display(),
        );
    }
    root
}

fn expected() -> Json {
    serde_json::from_str(&fs::read_to_string(fixture().join("expected.json")).unwrap()).unwrap()
}

/// A copy of the fixture's data directory: opening a version writes its reader lock, which must not land in the
/// source tree.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let to = std::env::temp_dir().join(format!("wq-evaluate-{name}-{}-{nanos}", std::process::id()));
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

fn strings(found: &Json) -> Vec<String> {
    found
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect()
}

/// Loads a panel as load_panel(**load) does.
fn load<'s>(store: &'s Store, load: &Json) -> Result<Panel<'s>, PanelError> {
    let day = |found: &Json| found.as_str().map(|text| parse_iso(text).unwrap());
    let codes = load.get("codes").map(strings);
    let exclude = load.get("exclude").map(strings).unwrap_or_default();
    let exclude: Vec<&str> = exclude.iter().map(String::as_str).collect();
    let load = Load {
        start: day(&load["start"]),
        end: day(&load["end"]),
        codes: codes.as_deref(),
        exclude: &exclude,
        after: day(&load["after"]),
    };
    Panel::load(store, load)
}

fn expr(form: &Json) -> Expr {
    from_form(&decode(form)).expect("the fixture holds trees Python reads")
}

/// Named expressions as the fixture gives them, [[name, form]...], in their order.
fn named_exprs(pairs: &Json) -> Vec<(String, Expr)> {
    let pairs = pairs.as_array().unwrap().iter();
    pairs
        .map(|pair| (pair[0].as_str().unwrap().to_string(), expr(&pair[1])))
        .collect()
}

/// A seed as the fixture gives it ([[seeded form, form of its grid]...]): each seeded form's key with that grid.
fn seeded<'p>(panel: &'p Panel, pairs: &Json) -> HashMap<String, Grid<'p>> {
    let pairs = pairs.as_array().into_iter().flatten();
    let grid = |form| evaluate(&expr(form), panel, None, &HashMap::new()).unwrap();
    pairs.map(|pair| (expr(&pair[0]).key(), grid(&pair[1]))).collect()
}

/// sha256 of the cells column by column, as little-endian float64 (tools.app_export.fixture.digest).
fn digest(grid: &Grid) -> String {
    let bytes: Vec<u8> = grid.column_major().iter().flat_map(|v| v.to_le_bytes()).collect();
    sha256_hex(&bytes)
}

/// A float64 .npy file's cells, column by column.
fn npy(path: &Path) -> Vec<f64> {
    let bytes = fs::read(path).unwrap();
    let header = u16::from_le_bytes([bytes[8], bytes[9]]) as usize;
    let text = std::str::from_utf8(&bytes[10..10 + header]).unwrap();
    assert!(
        text.contains("'<f8'") && text.contains("'fortran_order': True"),
        "{text}"
    );
    let (cells, _) = bytes[10 + header..].as_chunks::<8>();
    cells.iter().map(|&cell| f64::from_le_bytes(cell)).collect()
}

/// Ordered distance between two floats in last-place units; NaN only near NaN.
fn ulps(a: f64, b: f64) -> u64 {
    if a.is_nan() || b.is_nan() {
        return if a.is_nan() && b.is_nan() { 0 } else { u64::MAX };
    }
    let key = |x: f64| {
        let bits = x.to_bits() as i64;
        if bits < 0 { i64::MIN - bits } else { bits }
    };
    key(a).abs_diff(key(b))
}

/// Why grid is not the fixture's result, or None.
fn mismatch(grid: &Grid, result: &Json) -> Option<String> {
    let shape = grid.shape();
    if [shape.0, shape.1]
        != [
            result["shape"][0].as_u64().unwrap() as usize,
            result["shape"][1].as_u64().unwrap() as usize,
        ]
    {
        return Some(format!("shape {shape:?}, not {}", result["shape"]));
    }
    if digest(grid) == result["sha256"].as_str().unwrap() {
        return None;
    }
    let Some(file) = result["npy"].as_str() else {
        return Some("other cells".into());
    };
    let python = npy(&fixture().join("ln").join(file));
    let off = grid
        .column_major()
        .iter()
        .zip(&python)
        .filter(|&(&a, &b)| ulps(a, b) > LIBM_ULPS)
        .count();
    (off > 0).then(|| format!("{off} cells more than {LIBM_ULPS} ulp from Python's"))
}

/// Every expression on every panel, all through one cache: a key that left out what tells two panels apart would
/// give one the other's grid.
#[test]
fn every_expression_alone_gets_python_s_grid() {
    let copy = Scratch::new("singles");
    let store = Store::open(&copy.0).unwrap();
    let cache = Cache::default();
    let mut failed = Vec::new();
    for case in expected()["panels"].as_array().unwrap() {
        let panel = load(&store, &case["load"]).unwrap();
        for single in case["singles"].as_array().unwrap() {
            let found = evaluate(&expr(&single["form"]), &panel, Some(&cache), &HashMap::new()).unwrap();
            if let Some(why) = mismatch(&found, single) {
                failed.push(format!("{}: {:?}: {why}", case["name"], decode(&single["form"])));
            }
        }
    }
    assert!(failed.is_empty(), "{} differ:\n{}", failed.len(), failed.join("\n"));
}

#[test]
fn roots_sharing_subtrees_and_seeds_get_python_s_grids() {
    let copy = Scratch::new("roots");
    let store = Store::open(&copy.0).unwrap();
    for case in expected()["panels"].as_array().unwrap() {
        let panel = load(&store, &case["load"]).unwrap();
        for roots in case["roots"].as_array().unwrap() {
            let exprs = named_exprs(&roots["roots"]);
            let named: Vec<(&str, &Expr)> = exprs.iter().map(|(name, e)| (name.as_str(), e)).collect();
            let found = evaluate_all(&named, &panel, None, &seeded(&panel, &roots["seed"])).unwrap();
            let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
            assert_eq!(
                names,
                named.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
                "in the order given"
            );
            for (name, grid) in &found {
                let why = mismatch(grid, &roots["results"][name]);
                assert!(why.is_none(), "{}: {} {name}: {why:?}", case["name"], roots["roots"]);
            }
        }
    }
}

#[test]
fn the_cache_counts_and_keeps_as_python_s() {
    let copy = Scratch::new("cache");
    let store = Store::open(&copy.0).unwrap();
    for sequence in expected()["cache"].as_array().unwrap() {
        let panel = load(&store, &sequence["load"]).unwrap();
        let cache = Cache::new(sequence["max_bytes"].as_u64().unwrap() as usize);
        for call in sequence["calls"].as_array().unwrap() {
            let exprs = named_exprs(&call["roots"]);
            let named: Vec<(&str, &Expr)> = exprs.iter().map(|(name, e)| (name.as_str(), e)).collect();
            let found = evaluate_all(&named, &panel, Some(&cache), &seeded(&panel, &call["seed"])).unwrap();
            for (name, grid) in &found {
                assert_eq!(digest(grid), call["digests"][name].as_str().unwrap(), "{name}");
            }
            let counts = (cache.hits(), cache.misses(), cache.nbytes() as u64);
            let python = (
                call["hits"].as_u64().unwrap(),
                call["misses"].as_u64().unwrap(),
                call["nbytes"].as_u64().unwrap(),
            );
            assert_eq!(counts, python, "{}: after {}", sequence["name"], call["roots"]);
        }
    }
}

/// One cache read in turn on two data directories that each hold a version 2 of other data, then on the first one
/// rebuilt in place with yet other data: each panel gets its own values, as the key holds the version's content, not
/// its id or its directory.
#[test]
fn one_cache_tells_apart_versions_of_the_same_id() {
    let (first, second) = (Scratch::new("first"), Scratch::new("second"));
    commit_changing_close(&first.0, 100);
    commit_changing_close(&second.0, 200);
    let ma = expr(&serde_json::json!([{"list": 3}, "MA", "close", {"int": "5"}]));
    let cache = Cache::default();
    let mut digests = Vec::new();
    let mut evaluate_on = |root: &Path| {
        let store = Store::open(root).unwrap();
        assert_eq!(store.id(), 2, "every directory holds a version 2");
        let panel = Panel::load(&store, Load::default()).unwrap();
        let cached = evaluate(&ma, &panel, Some(&cache), &HashMap::new()).unwrap();
        let fresh = evaluate(&ma, &panel, None, &HashMap::new()).unwrap();
        assert_eq!(digest(&cached), digest(&fresh), "{}", root.display());
        digests.push(digest(&cached));
    };
    for root in [&first.0, &second.0, &first.0, &second.0] {
        evaluate_on(root);
    }
    fs::remove_dir_all(&first.0).unwrap();
    copy_dir(&fixture().join("data"), &first.0);
    commit_changing_close(&first.0, 300);
    evaluate_on(&first.0);
    assert_ne!(digests[0], digests[1], "the two directories' data differ");
    assert_ne!(digests[4], digests[0], "the rebuilt directory's data differ");
    let counts = (cache.hits(), cache.misses());
    assert_eq!(counts, (2, 3), "each version computed once, then read from the cache");
}

/// A root the cache holds for the panel is read from it, not computed: a grid planted under its key comes back.
#[test]
fn a_cached_root_is_read_not_computed() {
    let copy = Scratch::new("planted");
    let store = Store::open(&copy.0).unwrap();
    let panel = Panel::load(&store, Load::default()).unwrap();
    let ma = expr(&serde_json::json!([{"list": 3}, "MA", "close", {"int": "5"}]));
    let cache = Cache::default();
    let planted = Array2::from_elem((panel.dates().len(), panel.codes().len()), 7.0);
    cache.put(&format!("{} {}", panel_key(&panel), ma.key()), Arc::new(planted));
    let found = evaluate(&ma, &panel, Some(&cache), &HashMap::new()).unwrap();
    assert!(found.view().iter().all(|&v| v == 7.0));
}

/// Commits version 2 of root: version 1 with every close raised by shift.
fn commit_changing_close(root: &Path, shift: i32) {
    let base = Store::open(root).unwrap();
    assert_eq!(base.id(), 1, "the fixture holds one version");
    let mut writer = Writer::begin(root).unwrap();
    for key in base
        .doc()
        .files
        .keys()
        .chain(base.doc().grid.keys())
        .filter(|key| *key != "close")
    {
        writer.keep(key).unwrap();
    }
    let all = 0..base.calendar().len();
    let close = base.field::<i32>("close").unwrap().matrix(all).unwrap();
    writer
        .put_field(
            "close",
            &close.map(|price| if price > 0 { price + shift } else { price }),
        )
        .unwrap();
    writer.commit(VersionMeta::new("test")).unwrap();
}

#[test]
fn the_fixture_covers_every_operator_field_period_and_excluded_panel() {
    let expected = expected();
    let panels = expected["panels"].as_array().unwrap();
    let mut ops = BTreeSet::new();
    let mut leaves = BTreeSet::new();
    for single in panels[0]["singles"].as_array().unwrap() {
        collect(&expr(&single["form"]), &mut ops, &mut leaves);
    }
    let vocabulary: BTreeSet<String> = vocab::OPERATORS.iter().map(|(name, ..)| name.to_string()).collect();
    assert!(
        vocabulary.is_subset(&ops),
        "missing {:?}",
        vocabulary.difference(&ops).collect::<Vec<_>>()
    );
    assert!(ops.contains("WEEK") && ops.contains("MONTH"));
    for name in vocab::field_names() {
        assert!(leaves.contains(&name), "{name}");
    }
    assert!(leaves.contains("CODES"));
    assert!(
        panels
            .iter()
            .any(|p| p["load"]["exclude"].as_array().is_some_and(|levels| levels.len() == 3))
    );
}

fn collect(expr: &Expr, ops: &mut BTreeSet<String>, leaves: &mut BTreeSet<String>) {
    match expr.node() {
        wq_core::expr::Node::Field { name, .. } => {
            leaves.insert(name.clone());
        }
        wq_core::expr::Node::Codes(_) => {
            leaves.insert("CODES".into());
        }
        wq_core::expr::Node::Op { name, args, .. } => {
            ops.insert(name.to_string());
            for arg in args {
                if let wq_core::expr::Arg::Expr(child) = arg {
                    collect(child, ops, leaves);
                }
            }
        }
    }
}
