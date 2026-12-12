//! Cross-sectional operators over each date's stocks with a value.

use ndarray::ArrayView2;

use crate::Grid;
use crate::drivers::per_date;

/// CS_RANK: rank within the date from 1 (lowest); ties share their average rank.
pub fn cs_rank(x: ArrayView2<f64>) -> Grid {
    per_date(x, |v, out| ranked(v, out, false))
}

/// CS_PCT: CS_RANK divided by the number of stocks with a value that date: 1 for the highest.
pub fn cs_pct(x: ArrayView2<f64>) -> Grid {
    per_date(x, |v, out| ranked(v, out, true))
}

/// CS_ZSCORE: (x − mean) / population std within the date; NaN for the date when fewer than 2 values or all equal.
pub fn cs_zscore(x: ArrayView2<f64>) -> Grid {
    per_date(x, zscored)
}

/// CS_DEMEAN: x minus the date's mean.
pub fn cs_demean(x: ArrayView2<f64>) -> Grid {
    per_date(x, |v, out| {
        let m = mean(v);
        for (o, &value) in out.iter_mut().zip(v) {
            *o = value - m;
        }
    })
}

/// Ranks with ties averaged, from a stable sort as numpy's mergesort.
fn ranked(v: &[f64], out: &mut [f64], pct: bool) {
    let mut order: Vec<usize> = (0..v.len()).collect();
    order.sort_by(|&i, &j| v[i].partial_cmp(&v[j]).expect("finite values"));
    let mut start = 0;
    while start < v.len() {
        let mut end = start + 1;
        while end < v.len() && v[order[end]] == v[order[start]] {
            end += 1;
        }
        let rank = (start + 1 + end) as f64 / 2.0; // the mean of the 1-based ranks start + 1 .. end
        for &i in &order[start..end] {
            out[i] = if pct { rank / v.len() as f64 } else { rank };
        }
        start = end;
    }
}

fn zscored(v: &[f64], out: &mut [f64]) {
    let (high, low) = v
        .iter()
        .fold((f64::NEG_INFINITY, f64::INFINITY), |(h, l), &x| (h.max(x), l.min(x)));
    if v.len() < 2 || high == low {
        out.fill(f64::NAN);
        return;
    }
    let m = mean(v);
    let deviation = population_std(v);
    for (o, &value) in out.iter_mut().zip(v) {
        *o = (value - m) / deviation;
    }
}

/// The mean, summed in order as numba's mean.
fn mean(v: &[f64]) -> f64 {
    let mut total = 0.0;
    for &value in v {
        total += value;
    }
    total / v.len() as f64
}

/// numba's std: the square root of the mean squared deviation (its var ** 0.5 compiles to a square root).
fn population_std(v: &[f64]) -> f64 {
    let m = mean(v);
    let mut squares = 0.0;
    for &value in v {
        squares += (value - m) * (value - m);
    }
    (squares / v.len() as f64).sqrt()
}
