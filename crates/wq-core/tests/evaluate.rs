//! evaluate_all against Python's (tools/diff/evaluate_fixtures.py): the panel fixture's data exported to the App format,
//! every expression's grid compared cell for cell by its sha256 (LN within wq-kernels' one last bit).

mod common;

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;

use common::{Scratch, decode};
use serde_json::Value as Json;
use wq_core::expr::{Expr, Grid, evaluate, evaluate_all, from_form, vocab};
use wq_core::panel::{Load, Panel, PanelError};
use wq_store::date::parse_iso;
use wq_store::{Store, sha256_hex};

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
    let grid = |form| evaluate(&expr(form), panel, &HashMap::new()).unwrap();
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

#[test]
fn every_expression_alone_gets_python_s_grid() {
    let copy = Scratch::of(&fixture().join("data"), "singles");
    let store = Store::open(&copy.0).unwrap();
    let mut failed = Vec::new();
    for case in expected()["panels"].as_array().unwrap() {
        let panel = load(&store, &case["load"]).unwrap();
        for single in case["singles"].as_array().unwrap() {
            let found = evaluate(&expr(&single["form"]), &panel, &HashMap::new()).unwrap();
            if let Some(why) = mismatch(&found, single) {
                failed.push(format!("{}: {:?}: {why}", case["name"], decode(&single["form"])));
            }
        }
    }
    assert!(failed.is_empty(), "{} differ:\n{}", failed.len(), failed.join("\n"));
}

#[test]
fn roots_sharing_subtrees_and_seeds_get_python_s_grids() {
    let copy = Scratch::of(&fixture().join("data"), "roots");
    let store = Store::open(&copy.0).unwrap();
    for case in expected()["panels"].as_array().unwrap() {
        let panel = load(&store, &case["load"]).unwrap();
        for roots in case["roots"].as_array().unwrap() {
            let exprs = named_exprs(&roots["roots"]);
            let named: Vec<(&str, &Expr)> = exprs.iter().map(|(name, e)| (name.as_str(), e)).collect();
            let found = evaluate_all(&named, &panel, &seeded(&panel, &roots["seed"])).unwrap();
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
