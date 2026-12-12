//! The fixtures tools/diff/kernel_fixtures.py writes: .npy grids and cases.json, and the operators called by name.

#![allow(dead_code)] // each test file uses part of this module

mod npy;

pub use npy::read_npy;

use std::path::{Path, PathBuf};

use ndarray::ArrayView2;
use serde_json::Value as Json;
use wq_kernels as k;
use wq_kernels::{Grid, Value};

/// They are generated, not committed (D20 keeps data files out of the repository).
pub fn fixtures() -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures");
    assert!(
        dir.join("cases.json").is_file(),
        "no fixtures in {}: they are generated, not committed (D20); run `uv run python -m tools.fixtures kernels` first",
        dir.display()
    );
    dir
}

/// One case of cases.json.
pub struct Case {
    pub name: String,
    pub op: String,
    pub args: Vec<Arg>,
    pub params: Vec<i64>,
    pub libm: bool,
}

/// A case's argument: a grid by name, or a number (NaN written "NaN").
#[derive(Clone)]
pub enum Arg {
    Grid(String),
    Scalar(f64),
}

pub fn cases() -> Vec<Case> {
    let text = std::fs::read_to_string(fixtures().join("cases.json")).expect("cases.json");
    let document: Json = serde_json::from_str(&text).expect("JSON");
    document["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .map(|c| Case {
            name: c["name"].as_str().unwrap().to_string(),
            op: c["op"].as_str().unwrap().to_string(),
            args: c["args"].as_array().unwrap().iter().map(arg).collect(),
            params: c["params"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p.as_i64().unwrap())
                .collect(),
            libm: c["libm"].as_bool().unwrap(),
        })
        .collect()
}

fn arg(value: &Json) -> Arg {
    match value {
        Json::String(s) if s == "NaN" => Arg::Scalar(f64::NAN),
        Json::String(s) => Arg::Grid(s.clone()),
        number => Arg::Scalar(number.as_f64().unwrap()),
    }
}

/// The operator op of wq-kernels on args and params.
pub fn call(op: &str, args: &[Value], params: &[i64]) -> Grid {
    let grid = |i: usize| match args[i] {
        Value::Grid(g) => g,
        Value::Scalar(_) => panic!("{op}: argument {i} must be a grid"),
    };
    let n = || params[0];
    let result = match op {
        "ADD" => k::add(args[0], args[1]),
        "SUB" => k::sub(args[0], args[1]),
        "MUL" => k::mul(args[0], args[1]),
        "DIV" => k::div(args[0], args[1]),
        "MAX" => k::max(args[0], args[1]),
        "MIN" => k::min(args[0], args[1]),
        "ABS" => k::abs(args[0]),
        "LN" => k::ln(args[0]),
        "GT" => k::gt(args[0], args[1]),
        "GE" => k::ge(args[0], args[1]),
        "LT" => k::lt(args[0], args[1]),
        "LE" => k::le(args[0], args[1]),
        "EQ" => k::eq(args[0], args[1]),
        "AND" => k::and(args[0], args[1]),
        "OR" => k::or(args[0], args[1]),
        "NOT" => k::not(args[0]),
        "IF" => k::if_(args[0], args[1], args[2]),
        "BETWEEN" => k::between(args[0], args[1], args[2]),
        "MA" => k::ma(grid(0), n()),
        "SUM" => k::sum(grid(0), n()),
        "WMA" => k::wma(grid(0), n()),
        "STD" => k::std(grid(0), n()),
        "STDP" => k::stdp(grid(0), n()),
        "AVEDEV" => k::avedev(grid(0), n()),
        "SLOPE" => k::slope(grid(0), n()),
        "HHV" => k::hhv(grid(0), n()),
        "LLV" => k::llv(grid(0), n()),
        "HHVBARS" => k::hhvbars(grid(0), n()),
        "LLVBARS" => k::llvbars(grid(0), n()),
        "TS_RANK" => k::ts_rank(grid(0), n()),
        "CORR" => k::corr(grid(0), args[1], n()),
        "COUNT" => k::count(grid(0), n()),
        "EVERY" => k::every(grid(0), n()),
        "EXIST" => k::exist(grid(0), n()),
        "REF" => k::ref_(grid(0), n()),
        "EMA" => k::ema(grid(0), n()),
        "SMA" => k::sma(grid(0), params[0], params[1]),
        "CROSS" => k::cross(grid(0), args[1]),
        "BARSLAST" => k::barslast(grid(0)),
        "BARSCOUNT" => Ok(k::barscount(grid(0))),
        "VALUEWHEN" => k::valuewhen(grid(0), args[1]),
        "CS_RANK" => Ok(k::cs_rank(grid(0))),
        "CS_PCT" => Ok(k::cs_pct(grid(0))),
        "CS_ZSCORE" => Ok(k::cs_zscore(grid(0))),
        "CS_DEMEAN" => Ok(k::cs_demean(grid(0))),
        other => panic!("no operator {other}"),
    };
    result.unwrap_or_else(|e| panic!("{op}: {e}"))
}

/// The grids of a case's arguments, with views built by make from each named input.
pub fn values<'a>(args: &[Arg], grids: &'a [(String, Grid)]) -> Vec<Value<'a>> {
    args.iter()
        .map(|a| match a {
            Arg::Scalar(s) => Value::Scalar(*s),
            Arg::Grid(name) => Value::Grid(
                grids
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, g)| g.view())
                    .expect("input"),
            ),
        })
        .collect()
}

/// The named inputs of the fixtures.
pub fn inputs() -> Vec<(String, Grid)> {
    ["prices", "volume", "cond", "cond2", "wide", "row", "column"]
        .iter()
        .map(|name| {
            (
                name.to_string(),
                read_npy(&fixtures().join(format!("input-{name}.npy"))),
            )
        })
        .collect()
}

/// The cells where two grids differ: not both NaN and not the same bits.
pub fn differences(actual: ArrayView2<f64>, expected: ArrayView2<f64>, ulps: u64) -> Vec<((usize, usize), f64, f64)> {
    assert_eq!(actual.dim(), expected.dim(), "shapes");
    actual
        .indexed_iter()
        .filter_map(|(at, &a)| {
            let e = expected[at];
            let same = a.is_nan() && e.is_nan() || a.to_bits() == e.to_bits() || within(a, e, ulps);
            (!same).then_some((at, a, e))
        })
        .collect()
}

/// a and e are finite, of the same sign, and at most ulps apart.
fn within(a: f64, e: f64, ulps: u64) -> bool {
    ulps > 0 && a.is_finite() && e.is_finite() && a.is_sign_negative() == e.is_sign_negative() && {
        let (x, y) = (a.to_bits(), e.to_bits());
        x.max(y) - x.min(y) <= ulps
    }
}
