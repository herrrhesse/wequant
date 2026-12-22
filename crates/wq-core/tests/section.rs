//! A strategy's cross-section, choice and weights against Python's (tools/diff/section_fixtures.py), every float bit
//! for bit: on grids made for each rule and drawn from a seed, and by select on the demo home with two Beijing stocks.

mod common;

use std::fs;
use std::path::Path;
use std::sync::Arc;

use common::{Scratch, decode};
use serde_json::Value as Json;
use wq_core::expr::{Cache, from_form, panel_key};
use wq_core::panel::{Load, Panel};
use wq_core::strategy::compile::{Roots, comparison};
use wq_core::strategy::{Evaluated, Section, SelectError, Strategy, choose, cross_section, percentiles, select};
use wq_kernels::ndarray::Array2;
use wq_store::Store;

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/section-fixtures");

/// A file of the fixture, or a failure that says how to generate it.
fn fixture(name: &str) -> Json {
    let path = Path::new(FIXTURE).join(name);
    let text = fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "cannot read {}: {error}\ngenerate the fixture with `uv run python -m tools.fixtures section`",
            path.display()
        )
    });
    serde_json::from_str(&text).unwrap()
}

fn strategy(case: &Json) -> Strategy {
    Strategy::from_form(&decode(&case["strategy"])).unwrap()
}

/// Python's bits of a float, None for NaN.
fn bits(v: f64) -> Option<u64> {
    (!v.is_nan()).then(|| v.to_bits())
}

fn listed(found: &Json) -> &[Json] {
    found.as_array().unwrap()
}

fn all_bits(found: &Json) -> Vec<Option<u64>> {
    listed(found).iter().map(Json::as_u64).collect()
}

fn ints(found: &Json) -> Vec<i64> {
    listed(found).iter().map(|v| v.as_i64().unwrap()).collect()
}

/// What a case says of its section, as cells row by row.
struct Python<'a>(&'a Json);

impl Python<'_> {
    fn shape(&self) -> (usize, usize) {
        let rows = listed(&self.0["rows"]).len();
        (rows, self.0["columns"].as_u64().unwrap() as usize)
    }

    fn grid<T>(&self, cells: &Json, cell: impl Fn(&Json) -> T) -> Array2<T> {
        Array2::from_shape_vec(self.shape(), listed(cells).iter().map(cell).collect()).unwrap()
    }

    fn floats(&self, cells: &Json) -> Array2<f64> {
        self.grid(cells, |v| v.as_u64().map_or(f64::NAN, f64::from_bits))
    }

    fn mask(&self, name: &str) -> Array2<bool> {
        self.grid(&self.0[name], |v| v == 1)
    }

    fn named<T>(&self, name: &str, grid: impl Fn(&Json) -> Array2<T>) -> Vec<(String, Array2<T>)> {
        let pairs = listed(&self.0[name]).iter();
        pairs.map(|pair| (text(&pair[0]), grid(&pair[1]))).collect()
    }

    /// The grids the section was made from: the verdicts are its steps without the groups', which it makes.
    fn evaluated(&self) -> Evaluated {
        let groups: Vec<String> = listed(&self.0["groups"]).iter().map(text).collect();
        let mut verdicts = self.named("steps", |cells| self.grid(cells, |v| v.as_i64().unwrap() as i8));
        verdicts.retain(|(name, _)| !groups.contains(name));
        Evaluated {
            rows: ints(&self.0["rows"]).iter().map(|&row| row as usize).collect(),
            verdicts,
            factors: self.named("factors", |cells| self.floats(cells)),
            formula: self.0["formula"].is_array().then(|| self.floats(&self.0["formula"])),
            values: self.named("values", |cells| self.floats(cells)),
            listed: self.mask("listed"),
            traded: self.mask("traded"),
        }
    }

    /// Every field of found that is not the case's.
    fn differing(&self, strategy: &Strategy, found: &Section) -> Vec<String> {
        let mut differ = Vec::new();
        let mut check = |name: &str, same: bool| {
            if !same {
                differ.push(name.to_string());
            }
        };
        let case = self.0;
        let ints_of = |cells: &Json, found: Vec<i64>| ints(cells) == found;
        let floats_of =
            |cells: &Json, found: &Array2<f64>| all_bits(cells) == found.mapv(bits).into_iter().collect::<Vec<_>>();
        let masks = [
            ("listed", &found.listed),
            ("traded", &found.traded),
            ("eligible", &found.eligible),
            ("scored", &found.scored),
        ];
        for (name, mask) in masks {
            check(name, ints_of(&case[name], mask.iter().map(|&m| i64::from(m)).collect()));
        }
        for (name, grid) in [("rank", &found.rank), ("order", &found.order)] {
            check(name, ints_of(&case[name], grid.iter().map(|&v| i64::from(v)).collect()));
        }
        check(
            "rows",
            ints_of(&case["rows"], found.rows.iter().map(|&row| row as i64).collect()),
        );
        check("score", floats_of(&case["score"], &found.score));
        check("steps", {
            let steps = listed(&case["steps"]);
            let same = |(python, (name, grid)): (&Json, &(String, Array2<i8>))| {
                text(&python[0]) == *name && ints_of(&python[1], grid.iter().map(|&v| i64::from(v)).collect())
            };
            steps.len() == found.steps.len() && steps.iter().zip(&found.steps).all(same)
        });
        for (name, grids) in [("factors", &found.factors), ("values", &found.values)] {
            let python = listed(&case[name]);
            let same = |(python, (name, grid)): (&Json, &(String, Array2<f64>))| {
                text(&python[0]) == *name && floats_of(&python[1], grid)
            };
            check(name, python.len() == grids.len() && python.iter().zip(grids).all(same));
        }
        check(
            "formula",
            match &found.formula {
                None => case["formula"].is_null(),
                Some(grid) => case["formula"].is_array() && floats_of(&case["formula"], grid),
            },
        );
        let shares = percentiles(strategy, found);
        let python = listed(&case["percentiles"]);
        check(
            "percentiles",
            python.len() == shares.len()
                && python.iter().zip(&shares).all(|(python, share)| {
                    text(&python[0]) == share.name
                        && floats_of(&python[1], &share.value)
                        && floats_of(&python[2], &share.ranked)
                }),
        );
        differ
    }

    /// Each choice of the case that choose does not make, with the fields that differ.
    fn choices_differing(&self, strategy: &Strategy, section: &Section) -> Vec<String> {
        let mut differ = Vec::new();
        for (k, python) in listed(&self.0["choices"]).iter().enumerate() {
            let columns = ints(&python["held"]);
            let held: Vec<bool> = (0..self.shape().1 as i64).map(|col| columns.contains(&col)).collect();
            let found = choose(strategy, section, python["row"].as_u64().unwrap() as usize, &held);
            let masks = [
                ("held", &found.held),
                ("target", &found.target),
                ("capped", &found.capped),
                ("backup", &found.backup),
                ("slots", &found.slots),
            ];
            for (name, mask) in masks {
                let columns: Vec<i64> = (0..).zip(mask).filter_map(|(col, &m)| m.then_some(col)).collect();
                if columns != ints(&python[name]) {
                    differ.push(format!("choice {k}: {name} {columns:?}, Python {}", python[name]));
                }
            }
            for (name, weights) in [("raw_weight", &found.raw_weight), ("weight", &found.weight)] {
                if weights.iter().map(|&w| bits(w)).collect::<Vec<_>>() != all_bits(&python[name]) {
                    differ.push(format!("choice {k}: {name} {weights:?}"));
                }
            }
            if bits(found.cash) != python["cash"].as_u64() {
                differ.push(format!("choice {k}: cash {}", found.cash));
            }
        }
        differ
    }
}

fn text(found: &Json) -> String {
    found.as_str().unwrap().to_string()
}

#[test]
fn every_section_of_given_grids_is_python_s() {
    let cases = fixture("section.json");
    let mut differ = Vec::new();
    for case in listed(&cases) {
        let (python, strategy) = (Python(case), strategy(case));
        let found = cross_section(&strategy, python.evaluated());
        let fields = python.differing(&strategy, &found);
        if !fields.is_empty() {
            differ.push(format!("{}: {}", case["name"], fields.join(", ")));
        }
    }
    common::report("sections", listed(&cases).len(), &differ);
}

#[test]
fn every_choice_and_weight_is_python_s() {
    let cases = fixture("section.json");
    let mut differ = Vec::new();
    for case in listed(&cases) {
        let (python, strategy) = (Python(case), strategy(case));
        let section = cross_section(&strategy, python.evaluated());
        let found = python.choices_differing(&strategy, &section);
        differ.extend(found.into_iter().map(|what| format!("{}: {what}", case["name"])));
    }
    common::report("cases' choices", listed(&cases).len(), &differ);
}

/// Stocks with the same score rank by their column, whatever the sort: 200 stocks share four values.
#[test]
fn equal_scores_rank_the_lower_column_first() {
    let form = serde_json::json!([
        {"dict": 2}, "factors", {"list": 1}, {"dict": 2}, "name", "x", "expr", "close", "top_n", {"int": "60"}
    ]);
    let strategy = Strategy::from_form(&decode(&form)).unwrap();
    let all = Array2::from_elem((1, 200), true);
    let found = Evaluated {
        rows: vec![0],
        verdicts: vec![("universe".into(), Array2::ones((1, 200)))],
        factors: vec![("x".into(), Array2::from_shape_fn((1, 200), |(_, col)| (col % 4) as f64))],
        formula: None,
        values: Vec::new(),
        listed: all.clone(),
        traded: all,
    };
    let section = cross_section(&strategy, found);
    let best_first: Vec<usize> = (0..4).flat_map(|k| (0..50).map(move |i| 4 * i + 3 - k)).collect();
    assert_eq!(section.ranked(0), best_first);
    let choice = choose(&strategy, &section, 0, &[false; 200]);
    let targets: Vec<usize> = (0..200).filter(|&col| choice.target[col]).collect();
    let mut expected = best_first[..60].to_vec(); // every stock of the highest value, then the first ten of the next
    expected.sort_unstable();
    assert_eq!(targets, expected);
}

/// select on the demo home, one cache through every strategy, as a screen and a backtest share one.
#[test]
fn every_strategy_selects_as_python_does() {
    let copy = Scratch::of(&Path::new(FIXTURE).join("data"), "select");
    let store = Store::open(&copy.0).unwrap();
    let panel = Panel::load(&store, Load::default()).unwrap();
    let expected = fixture("select.json");
    assert_eq!(
        panel.codes(),
        listed(&expected["codes"]).iter().map(text).collect::<Vec<_>>()
    );
    let rows: Vec<usize> = ints(&expected["rows"]).iter().map(|&row| row as usize).collect();
    let cache = Cache::default();
    let mut differ = Vec::new();
    for case in listed(&expected["cases"]) {
        let (python, strategy) = (Python(case), strategy(case));
        let roots = Roots::of(&strategy).unwrap();
        let named: Vec<Json> = roots
            .all()
            .iter()
            .map(|(name, expr)| serde_json::json!([name, expr.key()]))
            .collect();
        if named != listed(&case["roots"]) {
            differ.push(format!("{}: roots {named:?}", case["name"]));
        }
        let section = select(&strategy, &panel, &rows, Some(&cache), true).unwrap();
        let fields = python.differing(&strategy, &section).into_iter();
        let found = fields.chain(python.choices_differing(&strategy, &section));
        differ.extend(found.map(|what| format!("{}: {what}", case["name"])));
        assert!(
            select(&strategy, &panel, &rows, None, false).unwrap().values.is_empty(),
            "values only when asked for"
        );
    }
    common::report("strategies", listed(&expected["cases"]).len(), &differ);
    for case in listed(&expected["refused"]) {
        let error = match select(&strategy(case), &panel, &rows, None, false) {
            Err(SelectError::Spec(error)) => error,
            other => panic!("{}: {other:?}", case["name"]),
        };
        let loc: Vec<String> = error.loc.iter().map(ToString::to_string).collect();
        assert_eq!(
            serde_json::json!([error.code, loc, error.message]),
            serde_json::json!([case["code"], case["loc"], case["message"]])
        );
    }
}

#[test]
fn a_simple_comparison_has_its_constant_on_the_right() {
    for pair in listed(&fixture("select.json")["comparisons"]) {
        let expr = from_form(&decode(&pair[0])).unwrap();
        let found = comparison(&expr).map_or(Json::Null, |c| {
            serde_json::json!([c.side.key(), c.op, bits(c.threshold), c.threshold_hi.and_then(bits)])
        });
        assert_eq!(found, pair[1], "{}", pair[0]);
    }
}

/// The pool is evaluated once: a later root that ranks within it gets the grid the pool's own evaluation gave, here one
/// planted in the cache that admits no stock.
#[test]
fn a_root_that_ranks_within_the_pool_gets_the_pool_s_grid() {
    let copy = Scratch::of(&Path::new(FIXTURE).join("data"), "pool");
    let store = Store::open(&copy.0).unwrap();
    let panel = Panel::load(&store, Load::default()).unwrap();
    let form = serde_json::json!([
        {"dict": 2}, "pool", {"dict": 1}, "exclude_st", true,
        "factors", {"list": 1}, {"dict": 2}, "name", "x", "expr", {"list": 2}, "CS_PCT", "close"
    ]);
    let strategy = Strategy::from_form(&decode(&form)).unwrap();
    let pool = Roots::of(&strategy).unwrap().pool;
    let cache = Cache::default();
    let nobody = Array2::zeros((panel.dates().len(), panel.codes().len()));
    cache.put(&format!("{} {}", panel_key(&panel), pool.key()), Arc::new(nobody));
    let scored = |cache: Option<&Cache>| select(&strategy, &panel, &[500], cache, false).unwrap().ranked(0).len();
    assert_eq!(
        (scored(None), scored(Some(&cache))),
        (59, 0),
        "60 stocks, one of them ST"
    );
}
