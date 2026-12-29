//! Made-up grids, every operator with typical arguments, and the comparison of two grids' bits.

#![allow(dead_code)] // each test file uses part of this module

use ndarray::ArrayView2;
use wq_kernels as k;
use wq_kernels::{Grid, Value};

const ROWS: usize = 90;
/// More than one tile of the drivers' 32 columns.
const COLS: usize = 70;

/// An argument of a case: a grid by name, or a number.
#[derive(Clone, Copy, Debug)]
pub enum Arg {
    Grid(&'static str),
    Scalar(f64),
}

/// An operator, its arguments and its integer parameters.
pub type Case = (&'static str, Vec<Arg>, Vec<i64>);

/// Every operator of wq-kernels, those of two grids also with a number, a row and a column.
pub fn cases() -> Vec<Case> {
    use Arg::{Grid as G, Scalar as S};
    let mut found: Vec<Case> = Vec::new();
    for op in ["ADD", "SUB", "MUL", "DIV", "MAX", "MIN", "GT", "GE", "LT", "LE", "EQ"] {
        for other in [G("volume"), S(10.5), G("row"), G("column")] {
            found.push((op, vec![G("prices"), other], vec![]));
        }
    }
    for op in ["AND", "OR"] {
        found.push((op, vec![G("cond"), G("cond2")], vec![]));
    }
    found.push(("NOT", vec![G("cond")], vec![]));
    found.push(("ABS", vec![G("prices")], vec![]));
    found.push(("LN", vec![G("prices")], vec![]));
    found.push(("IF", vec![G("cond"), G("prices"), G("volume")], vec![]));
    found.push(("IF", vec![G("cond"), G("prices"), S(f64::NAN)], vec![]));
    found.push(("BETWEEN", vec![G("prices"), S(10.5), S(9.5)], vec![]));
    for op in [
        "MA", "SUM", "WMA", "STD", "STDP", "AVEDEV", "SLOPE", "HHV", "LLV", "HHVBARS", "LLVBARS", "TS_RANK", "REF",
        "EMA",
    ] {
        for n in [2, 5, 20] {
            found.push((op, vec![G("prices")], vec![n]));
        }
    }
    for op in ["SUM", "HHV", "LLV", "HHVBARS", "LLVBARS"] {
        found.push((op, vec![G("prices")], vec![0])); // since the first row
    }
    for other in [G("volume"), G("row")] {
        found.push(("CORR", vec![G("prices"), other], vec![5]));
        found.push(("CROSS", vec![G("prices"), other], vec![]));
    }
    for op in ["COUNT", "EVERY", "EXIST"] {
        found.push((op, vec![G("cond")], vec![3]));
    }
    found.push(("SMA", vec![G("prices")], vec![6, 1]));
    found.push(("BARSLAST", vec![G("cond")], vec![]));
    found.push(("BARSCOUNT", vec![G("prices")], vec![]));
    found.push(("VALUEWHEN", vec![G("cond"), G("prices")], vec![]));
    for op in ["CS_RANK", "CS_PCT", "CS_ZSCORE", "CS_DEMEAN"] {
        found.push((op, vec![G("prices")], vec![]));
    }
    found
}

/// Numbers from 0 to 1, the same ones every time.
struct Random(u64);

impl Random {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// The grids the cases name. prices: walks in fen with days missing, a stock without a bar, one with a few, one of
/// equal values, one of whole numbers with many ties, one with infinities.
pub fn inputs() -> Vec<(&'static str, Grid)> {
    let mut random = Random(20_260_101);
    let mut prices = Grid::zeros((ROWS, COLS));
    for mut column in prices.columns_mut() {
        let mut level = 10.0;
        for cell in &mut column {
            level *= 1.0 + (random.next() - 0.5) * 0.06;
            let missing = random.next() < 0.1;
            *cell = if missing {
                f64::NAN
            } else {
                (level * 100.0).round() / 100.0
            };
        }
    }
    for row in 0..ROWS {
        prices[[row, 1]] = f64::NAN;
        prices[[row, 2]] = if [3, 20, 50].contains(&row) { 9.5 } else { f64::NAN };
        prices[[row, 3]] = 0.1;
        prices[[row, 4]] = 8.0 + (random.next() * 4.0).floor();
        prices[[row, 5]] = [f64::INFINITY, f64::NEG_INFINITY, 0.0, -0.0, -1.5, 2.0][(random.next() * 6.0) as usize];
    }
    let mut some = |shape, values: &[f64]| {
        Grid::from_shape_simple_fn(shape, || values[(random.next() * values.len() as f64) as usize])
    };
    let volume = some((ROWS, COLS), &[100.3, 200.0, 300.1, 400.7, 500.2, f64::NAN]);
    let conditions = [0.0, 0.0, 0.0, 1.0, 2.5, -1.0, f64::NAN];
    let (cond, cond2) = (some((ROWS, COLS), &conditions), some((ROWS, COLS), &conditions));
    let row = some((1, COLS), &[9.0, 10.0, 11.0, f64::NAN]);
    let column = some((ROWS, 1), &[9.0, 10.0, 11.0, f64::NAN]);
    vec![
        ("prices", prices),
        ("volume", volume),
        ("cond", cond),
        ("cond2", cond2),
        ("row", row),
        ("column", column),
    ]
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

/// A case's arguments: views of the named grids.
pub fn values<'a>(args: &[Arg], grids: &'a [(&'static str, Grid)]) -> Vec<Value<'a>> {
    let grid = |name| grids.iter().find(|(n, _)| *n == name).expect("input").1.view();
    args.iter()
        .map(|a| match a {
            Arg::Scalar(s) => Value::Scalar(*s),
            Arg::Grid(name) => Value::Grid(grid(*name)),
        })
        .collect()
}

/// Whether two grids hold the same bits, NaN counting as NaN.
pub fn same(actual: ArrayView2<f64>, expected: ArrayView2<f64>) -> bool {
    actual.dim() == expected.dim()
        && actual
            .iter()
            .zip(expected)
            .all(|(a, e)| a.is_nan() && e.is_nan() || a.to_bits() == e.to_bits())
}
