//! A section as tools/diff/section_fixtures.py writes it: a float its bits, None for NaN; a grid its cells row by row.

use std::fs;
use std::path::Path;

use serde_json::Value as Json;
use wq_core::strategy::{Choice, Evaluated, Strategy};
use wq_kernels::ndarray::Array2;

use super::decode;

/// A file of a fixture set, or a failure that says how to generate it.
pub fn fixture(set: &str, name: &str) -> Json {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/{set}-fixtures/{name}"));
    let text = fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "cannot read {}: {error}\ngenerate the fixture with `uv run python -m tools.fixtures {set}`",
            path.display()
        )
    });
    serde_json::from_str(&text).unwrap()
}

pub fn strategy(case: &Json) -> Strategy {
    Strategy::from_form(&decode(&case["strategy"])).unwrap()
}

/// Python's bits of a float, None for NaN.
pub fn bits(v: f64) -> Option<u64> {
    (!v.is_nan()).then(|| v.to_bits())
}

pub fn listed(found: &Json) -> &[Json] {
    found.as_array().unwrap()
}

pub fn all_bits(found: &Json) -> Vec<Option<u64>> {
    listed(found).iter().map(Json::as_u64).collect()
}

pub fn ints(found: &Json) -> Vec<i64> {
    listed(found).iter().map(|v| v.as_i64().unwrap()).collect()
}

pub fn text(found: &Json) -> String {
    found.as_str().unwrap().to_string()
}

/// What a case says of its section, as cells row by row.
pub struct Python<'a>(pub &'a Json);

impl Python<'_> {
    pub fn shape(&self) -> (usize, usize) {
        let rows = listed(&self.0["rows"]).len();
        (rows, self.0["columns"].as_u64().unwrap() as usize)
    }

    pub fn grid<T>(&self, cells: &Json, cell: impl Fn(&Json) -> T) -> Array2<T> {
        Array2::from_shape_vec(self.shape(), listed(cells).iter().map(cell).collect()).unwrap()
    }

    pub fn floats(&self, cells: &Json) -> Array2<f64> {
        self.grid(cells, |v| v.as_u64().map_or(f64::NAN, f64::from_bits))
    }

    pub fn mask(&self, name: &str) -> Array2<bool> {
        self.grid(&self.0[name], |v| v == 1)
    }

    pub fn named<T>(&self, name: &str, grid: impl Fn(&Json) -> Array2<T>) -> Vec<(String, Array2<T>)> {
        let pairs = listed(&self.0[name]).iter();
        pairs.map(|pair| (text(&pair[0]), grid(&pair[1]))).collect()
    }

    /// The grids the section was made from: the verdicts are its steps without the groups', which it makes.
    pub fn evaluated(&self) -> Evaluated {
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
}

/// A choice of n stocks.
pub fn choice(found: &Json, n: usize) -> Choice {
    let mask = |name: &str| -> Vec<bool> {
        let columns = ints(&found[name]);
        (0..n as i64).map(|col| columns.contains(&col)).collect()
    };
    let float = |v: &Json| v.as_u64().map_or(f64::NAN, f64::from_bits);
    let floats = |name: &str| listed(&found[name]).iter().map(float).collect();
    Choice {
        held: mask("held"),
        target: mask("target"),
        raw_weight: floats("raw_weight"),
        weight: floats("weight"),
        capped: mask("capped"),
        backup: mask("backup"),
        slots: mask("slots"),
        cash: float(&found["cash"]),
    }
}
