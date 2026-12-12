//! Hand-computed values, from tests/ops/test_golden.py: one stock with a suspended day, masks, cross sections and a
//! TDX indicator.
//!
//! Each value pins a TDX convention independently of the fixtures: windows count bars, STD is the sample deviation,
//! EMA starts at the first bar, SUM(x, 0) is anchored at the first row, ties go to the latest bar and TS_RANK gives
//! ties their average rank. The tolerance is the Python test's (relative 1e-12); the fixtures check the bits.

use ndarray::{Array2, ArrayView2, array};
use wq_kernels as k;
use wq_kernels::Grid;

const NAN: f64 = f64::NAN;
const X: [f64; 8] = [10.0, 11.0, 12.0, 11.0, 13.0, NAN, 14.0, 12.0]; // row 5 suspended
const TIE: [f64; 5] = [5.0, 7.0, 7.0, NAN, 6.0]; // the highest of rows 1 and 2 is tied
const CLOSE: [f64; 10] = [10.00, 10.20, 10.10, 10.40, 10.30, 10.60, 10.50, 10.80, 10.70, 11.00];

/// One stock's bars as a one-column grid.
fn stock(values: &[f64]) -> Grid {
    Array2::from_shape_vec((values.len(), 1), values.to_vec()).unwrap()
}

fn same(actual: &Grid, expected: &[f64], rel: f64) {
    let actual: Vec<f64> = actual.iter().copied().collect();
    assert_eq!(actual.len(), expected.len(), "{actual:?}");
    for (a, e) in actual.iter().zip(expected) {
        let ok = a.is_nan() && e.is_nan() || (a - e).abs() <= rel * e.abs();
        assert!(ok, "{actual:?} != {expected:?}");
    }
}

fn windowed(op: fn(ArrayView2<f64>, i64) -> k::Result, n: i64, x: &[f64]) -> Grid {
    op(stock(x).view(), n).unwrap()
}

#[test]
fn windows_count_bars_not_rows() {
    let third: f64 = 1.0 / 3.0;
    same(
        &windowed(k::ma, 3, &X),
        &[NAN, NAN, 11.0, 34.0 / 3.0, 12.0, NAN, 38.0 / 3.0, 13.0],
        1e-12,
    );
    same(
        &windowed(k::sum, 0, &X),
        &[10.0, 21.0, 33.0, 44.0, 57.0, NAN, 71.0, 83.0],
        1e-12,
    );
    same(
        &windowed(k::ema, 3, &X),
        &[10.0, 10.5, 11.25, 11.125, 12.0625, NAN, 13.03125, 12.515625],
        1e-12,
    );
    let std = [NAN, NAN, 1.0, third.sqrt(), 1.0, NAN, (7.0f64 / 3.0).sqrt(), 1.0];
    same(&windowed(k::std, 3, &X), &std, 1e-12);
    same(
        &windowed(k::ts_rank, 3, &X),
        &[NAN, NAN, 1.0, 0.5, 1.0, NAN, 1.0, third],
        1e-12,
    );
    same(&windowed(k::hhvbars, 3, &TIE), &[NAN, NAN, 0.0, NAN, 1.0], 1e-12);
}

#[test]
fn window_sums_keep_no_rounding_error_from_older_bars() {
    let x = [10.23, 10.45, 9.87, 10.01, 10.33, 10.29, 10.5, 10.25, 10.25, 10.25];
    assert_eq!(windowed(k::ma, 1, &x), stock(&x));
    assert_eq!(windowed(k::sum, 1, &x), stock(&x));
    assert_eq!(windowed(k::ma, 3, &x)[[9, 0]], 10.25); // 3 × 10.25 is exact in binary
}

#[test]
fn a_mask_reaches_conditions_only_through_traded_days() {
    let (mask, traded) = (stock(&[1.0, 0.0, 1.0, 1.0]), stock(&[1.0, 1.0, 0.0, 1.0]));
    let on_bars = k::if_(&traded, &mask, NAN).unwrap();
    same(&on_bars, &[1.0, 0.0, NAN, 1.0], 1e-12);
    same(&k::count(on_bars.view(), 2).unwrap(), &[NAN, 1.0, NAN, 1.0], 1e-12);
}

#[test]
fn cross() {
    same(
        &k::cross(stock(&X).view(), 11.5).unwrap(),
        &[0.0, 0.0, 1.0, 0.0, 1.0, NAN, 0.0, 0.0],
        1e-12,
    );
    let (a, b) = (stock(&[1.0, 2.0, 2.0, 3.0]), stock(&[2.0, 2.0, 2.0, 2.0]));
    same(&k::cross(a.view(), &b).unwrap(), &[0.0, 0.0, 0.0, 1.0], 1e-12);
    let grid = Array2::from_shape_fn((6, 2), |(i, j)| (2 * i + j) as f64);
    let fired = k::cross(grid.view(), 5.0).unwrap();
    assert_eq!(
        fired,
        Array2::from_shape_fn((6, 2), |(i, _)| if i == 3 { 1.0 } else { 0.0 })
    );
}

#[test]
fn cross_sections() {
    let row = array![[3.0, 1.0, NAN, 3.0, 2.0]];
    same(&k::cs_rank(row.view()), &[3.5, 1.0, NAN, 3.5, 2.0], 1e-12);
    same(&k::cs_pct(row.view()), &[0.875, 0.25, NAN, 0.875, 0.5], 1e-12);
    let single = array![[NAN, 4.0, NAN]];
    same(&k::cs_rank(single.view()), &[NAN, 1.0, NAN], 1e-12);
    same(&k::cs_pct(single.view()), &[NAN, 1.0, NAN], 1e-12);
}

/// The mean of equal values like 0.1 is rounded, so their deviations are tiny but not 0.
#[test]
fn equal_values_have_no_spread() {
    let (a, b) = (stock(&[0.1, 0.1, 0.1, 1.0]), stock(&[2.0, 3.0, 4.0, 5.0]));
    same(
        &k::corr(a.view(), &b, 3).unwrap(),
        &[NAN, NAN, NAN, 3f64.sqrt() / 2.0],
        1e-12,
    );
    assert!(
        k::cs_zscore(Grid::from_elem((1, 3), 0.1).view())
            .iter()
            .all(|v| v.is_nan())
    );
}

#[test]
fn rsi() {
    let close = stock(&CLOSE);
    let change = k::sub(&close, &k::ref_(close.view(), 1).unwrap()).unwrap();
    let up = k::sma(k::max(&change, 0.0).unwrap().view(), 6, 1).unwrap();
    let moved = k::sma(k::abs(&change).unwrap().view(), 6, 1).unwrap();
    let rsi = k::mul(&k::div(&up, &moved).unwrap(), 100.0).unwrap();
    let expected = [
        NAN,
        100.0,
        90.9090909091,
        93.1506849315,
        84.7880299252,
        88.5035808519,
        80.6263306092,
        85.3276190278,
        77.7780516991,
        83.1462774992,
    ];
    same(&rsi, &expected, 1e-9);
}

#[test]
fn windows_below_their_minimum_are_refused() {
    let x = stock(&X);
    assert_eq!(k::ref_(x.view(), -1), Err(k::KernelError::Window { n: -1, minimum: 0 }));
    assert_eq!(k::std(x.view(), 1), Err(k::KernelError::Window { n: 1, minimum: 2 }));
    assert_eq!(k::sma(x.view(), 3, 4), Err(k::KernelError::SmaWeight { m: 4, n: 3 }));
    assert!(matches!(
        k::add(&x, &Grid::zeros((3, 1))),
        Err(k::KernelError::Shapes(_))
    ));
}
