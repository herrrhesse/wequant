//! The operators over a window, against their definitions worked out anew for every bar: slow, and with nothing carried
//! from one bar to the next.

mod common;

use common::inputs;
use ndarray::ArrayView2;
use wq_kernels as k;
use wq_kernels::Grid;

/// What a window of bars, the latest last, gives.
type Definition = fn(&[f64]) -> f64;
type Operator = fn(ArrayView2<f64>, i64) -> k::Result;

fn mean(w: &[f64]) -> f64 {
    w.iter().sum::<f64>() / w.len() as f64
}

/// The squared deviations from the mean, summed.
fn squares(w: &[f64]) -> f64 {
    w.iter().map(|v| (v - mean(w)).powi(2)).sum()
}

fn constant(w: &[f64]) -> bool {
    w.iter().all(|v| *v == w[0])
}

fn slope(w: &[f64]) -> f64 {
    let middle = (w.len() - 1) as f64 / 2.0;
    let (mut shared, mut spread) = (0.0, 0.0);
    for (i, v) in w.iter().enumerate() {
        shared += (i as f64 - middle) * (v - mean(w));
        spread += (i as f64 - middle).powi(2);
    }
    shared / spread
}

fn highest(w: &[f64]) -> f64 {
    w.iter().copied().fold(f64::NEG_INFINITY, f64::max)
}

fn lowest(w: &[f64]) -> f64 {
    w.iter().copied().fold(f64::INFINITY, f64::min)
}

fn since(w: &[f64], value: f64) -> f64 {
    w.iter().rev().position(|v| *v == value).unwrap() as f64
}

fn rank(w: &[f64]) -> f64 {
    let last = w[w.len() - 1];
    let (below, equal) = (
        w.iter().filter(|v| **v < last).count(),
        w.iter().filter(|v| **v == last).count(),
    );
    (below as f64 + (equal as f64 + 1.0) / 2.0) / w.len() as f64
}

const WINDOWS: &[(&str, Operator, Definition)] = &[
    ("MA", k::ma, mean),
    ("SUM", k::sum, |w| w.iter().sum()),
    ("WMA", k::wma, |w| {
        let weights = 1..=w.len();
        weights.clone().zip(w).map(|(i, v)| i as f64 * v).sum::<f64>() / weights.sum::<usize>() as f64
    }),
    ("STD", k::std, |w| {
        if constant(w) {
            0.0
        } else {
            (squares(w) / (w.len() - 1) as f64).sqrt()
        }
    }),
    ("STDP", k::stdp, |w| {
        if constant(w) {
            0.0
        } else {
            (squares(w) / w.len() as f64).sqrt()
        }
    }),
    ("AVEDEV", k::avedev, |w| {
        w.iter().map(|v| (v - mean(w)).abs()).sum::<f64>() / w.len() as f64
    }),
    ("SLOPE", k::slope, slope),
    ("HHV", k::hhv, highest),
    ("LLV", k::llv, lowest),
    ("HHVBARS", k::hhvbars, |w| since(w, highest(w))),
    ("LLVBARS", k::llvbars, |w| since(w, lowest(w))),
    ("TS_RANK", k::ts_rank, rank),
    ("COUNT", k::count, |w| w.iter().filter(|v| **v != 0.0).count() as f64),
    ("EVERY", k::every, |w| f64::from(w.iter().all(|v| *v != 0.0))),
    ("EXIST", k::exist, |w| f64::from(w.iter().any(|v| *v != 0.0))),
    ("REF", |x, n| k::ref_(x, n - 1), |w| w[0]),
];

/// definition over the last n bars of each stock; a day without a bar, and one before the nth, has no value.
fn by_definition(x: &Grid, n: usize, definition: Definition) -> Grid {
    let mut out = Grid::from_elem(x.dim(), f64::NAN);
    for (column, mut result) in x.columns().into_iter().zip(out.columns_mut()) {
        let bars: Vec<(usize, f64)> = column
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, v)| v.is_finite())
            .collect();
        for end in n..=bars.len() {
            let window: Vec<f64> = bars[end - n..end].iter().map(|(_, v)| *v).collect();
            result[bars[end - 1].0] = definition(&window);
        }
    }
    out
}

fn close(a: f64, e: f64) -> bool {
    a.is_nan() && e.is_nan() || (a - e).abs() <= 1e-9 * (1.0 + e.abs())
}

#[test]
fn an_operator_over_a_window_is_its_definition() {
    let grids = inputs();
    for (name, operator, definition) in WINDOWS {
        for (input, x) in grids.iter().filter(|(input, _)| ["prices", "cond"].contains(input)) {
            for n in [2, 5, 20] {
                let (actual, expected) = (
                    operator(x.view(), n).unwrap(),
                    by_definition(x, n as usize, *definition),
                );
                assert!(expected.iter().any(|v| v.is_finite()));
                for ((at, a), e) in actual.indexed_iter().zip(&expected) {
                    assert!(
                        close(*a, *e),
                        "{name}({input}, {n}) at {at:?}: {a}, by its definition {e}"
                    );
                }
            }
        }
    }
}

/// Over the days both stocks' columns have a value; without one while either is constant.
#[test]
fn corr_is_its_definition() {
    let grids = inputs();
    let grid = |name: &str| &grids.iter().find(|(n, _)| *n == name).unwrap().1;
    let (x, y) = (grid("prices"), grid("volume"));
    for n in [2, 5, 20] {
        let actual = k::corr(x.view(), y, n as i64).unwrap();
        let mut compared = 0;
        for column in 0..x.ncols() {
            let mut pairs: Vec<(f64, f64)> = Vec::new();
            for row in 0..x.nrows() {
                let (a, b, found) = (x[[row, column]], y[[row, column]], actual[[row, column]]);
                if !(a.is_finite() && b.is_finite()) {
                    assert!(found.is_nan());
                    continue;
                }
                pairs.push((a, b));
                let (left, right): (Vec<f64>, Vec<f64>) =
                    pairs[pairs.len().saturating_sub(n)..].iter().copied().unzip();
                if pairs.len() < n || constant(&left) || constant(&right) {
                    assert!(found.is_nan(), "CORR({n}) at {row}, {column}: {found}");
                    continue;
                }
                let shared: f64 = left
                    .iter()
                    .zip(&right)
                    .map(|(a, b)| (a - mean(&left)) * (b - mean(&right)))
                    .sum();
                let expected = shared / (squares(&left) * squares(&right)).sqrt();
                assert!(
                    close(found, expected),
                    "CORR({n}) at {row}, {column}: {found}, by its definition {expected}"
                );
                compared += 1;
            }
        }
        assert!(compared > 1000);
    }
}
