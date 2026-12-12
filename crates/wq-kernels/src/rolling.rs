//! Window operators over each stock's last n bars; NaN until n bars exist.

use ndarray::ArrayView2;

use crate::Result;
use crate::drivers::{per_stock, per_stock2};
use crate::inputs::{Value, window};
use crate::logic::{condition, eq, gt};

/// MA: mean of the last n bars.
pub fn ma(x: ArrayView2<f64>, n: i64) -> Result {
    let n = window(n, 1)?;
    Ok(per_stock(x, |v, out| running_sum(v, out, n, n as f64)))
}

/// SUM: sum of the last n bars; n = 0 sums every bar since the grid's first row, so it depends on that anchor.
pub fn sum(x: ArrayView2<f64>, n: i64) -> Result {
    let n = window(n, 0)?;
    Ok(per_stock(x, |v, out| running_sum(v, out, n, 1.0)))
}

/// WMA: weighted mean of the last n bars, weights n for the latest down to 1.
pub fn wma(x: ArrayView2<f64>, n: i64) -> Result {
    let n = window(n, 1)?;
    Ok(per_stock(x, |v, out| weighted(v, out, n)))
}

/// STD: sample standard deviation of the last n bars.
pub fn std(x: ArrayView2<f64>, n: i64) -> Result {
    let n = window(n, 2)?;
    Ok(per_stock(x, |v, out| deviation(v, out, n, 1)))
}

/// STDP: population standard deviation of the last n bars.
pub fn stdp(x: ArrayView2<f64>, n: i64) -> Result {
    let n = window(n, 1)?;
    Ok(per_stock(x, |v, out| deviation(v, out, n, 0)))
}

/// AVEDEV: mean absolute deviation from the mean of the last n bars.
pub fn avedev(x: ArrayView2<f64>, n: i64) -> Result {
    let n = window(n, 1)?;
    Ok(per_stock(x, |v, out| absolute_deviation(v, out, n)))
}

/// SLOPE: least-squares slope per bar of the last n bars.
pub fn slope(x: ArrayView2<f64>, n: i64) -> Result {
    let n = window(n, 2)?;
    Ok(per_stock(x, |v, out| fitted_slope(v, out, n)))
}

/// HHV: highest of the last n bars; n = 0 looks back to the grid's first row, so it depends on that anchor.
pub fn hhv(x: ArrayView2<f64>, n: i64) -> Result {
    let n = window(n, 0)?;
    Ok(per_stock(x, |v, out| extreme(v, out, n, 1.0, false)))
}

/// LLV: lowest of the last n bars; n = 0 looks back to the grid's first row, so it depends on that anchor.
pub fn llv(x: ArrayView2<f64>, n: i64) -> Result {
    let n = window(n, 0)?;
    Ok(per_stock(x, |v, out| extreme(v, out, n, -1.0, false)))
}

/// HHVBARS: bars since the highest of the last n bars (the latest on ties); n = 0 depends on the grid's first row.
pub fn hhvbars(x: ArrayView2<f64>, n: i64) -> Result {
    let n = window(n, 0)?;
    Ok(per_stock(x, |v, out| extreme(v, out, n, 1.0, true)))
}

/// LLVBARS: bars since the lowest of the last n bars (the latest on ties); n = 0 depends on the grid's first row.
pub fn llvbars(x: ArrayView2<f64>, n: i64) -> Result {
    let n = window(n, 0)?;
    Ok(per_stock(x, |v, out| extreme(v, out, n, -1.0, true)))
}

/// TS_RANK: average rank of the latest bar among the last n, divided by n: 1 when it is the highest.
pub fn ts_rank(x: ArrayView2<f64>, n: i64) -> Result {
    let n = window(n, 1)?;
    Ok(per_stock(x, |v, out| latest_rank(v, out, n)))
}

/// CORR: correlation of x and y over their last n shared bars; NaN when either window is constant.
pub fn corr<'a>(x: ArrayView2<'a, f64>, y: impl Into<Value<'a>>, n: i64) -> Result {
    let n = window(n, 2)?;
    per_stock2(x, y.into(), |a, b, out| correlation(a, b, out, n))
}

/// COUNT: bars among the last n where cond is true (n = 0: since the grid's first row, so anchor-dependent).
pub fn count(cond: ArrayView2<f64>, n: i64) -> Result {
    sum(condition(cond)?.view(), n)
}

/// EVERY: cond was true on each of the last n bars.
pub fn every(cond: ArrayView2<f64>, n: i64) -> Result {
    let n = window(n, 1)? as i64;
    eq(&count(cond, n)?, n as f64)
}

/// EXIST: cond was true on at least one of the last n bars.
pub fn exist(cond: ArrayView2<f64>, n: i64) -> Result {
    gt(&count(cond, window(n, 1)? as i64)?, 0.0)
}

/// total + value rounded, and carry plus the exact rounding error of that sum (Neumaier).
fn compensated(total: f64, carry: f64, value: f64) -> (f64, f64) {
    let rounded = total + value;
    if total.abs() >= value.abs() {
        (rounded, carry + ((total - rounded) + value))
    } else {
        (rounded, carry + ((value - rounded) + total))
    }
}

/// Sums of the last n bars (n = 0: all of them) over divisor, NaN until n bars exist; compensated, so the rounding
/// errors of bars that have left the window do not stay in it.
fn running_sum(v: &[f64], out: &mut [f64], n: usize, divisor: f64) {
    let (mut total, mut carry) = (0.0, 0.0);
    for k in 0..v.len() {
        (total, carry) = compensated(total, carry, v[k]);
        if n > 0 && n <= k {
            (total, carry) = compensated(total, carry, -v[k - n]);
        }
        out[k] = if k + 1 >= n {
            (total + carry) / divisor
        } else {
            f64::NAN
        };
    }
}

/// NaN in the first n − 1 results, for the windows not yet full.
fn not_full(out: &mut [f64], n: usize) {
    let end = n.saturating_sub(1).min(out.len());
    out[..end].fill(f64::NAN);
}

/// The mean of w, summed in order as numba's mean.
fn mean(w: &[f64]) -> f64 {
    let mut total = 0.0;
    for &value in w {
        total += value;
    }
    total / w.len() as f64
}

/// Whether all of w are equal (its highest is its lowest).
fn constant(w: &[f64]) -> bool {
    let (mut high, mut low) = (w[0], w[0]);
    for &value in &w[1..] {
        high = if value > high { value } else { high };
        low = if value < low { value } else { low };
    }
    high == low
}

fn weighted(v: &[f64], out: &mut [f64], n: usize) {
    not_full(out, n);
    for k in n.saturating_sub(1)..v.len() {
        let mut total = 0.0;
        for i in 0..n {
            total += (n - i) as f64 * v[k - i];
        }
        out[k] = total / ((n * (n + 1)) as f64 / 2.0);
    }
}

fn deviation(v: &[f64], out: &mut [f64], n: usize, ddof: usize) {
    not_full(out, n);
    for k in n.saturating_sub(1)..v.len() {
        let w = &v[k + 1 - n..=k];
        let m = mean(w);
        let mut squares = 0.0;
        for &value in w {
            squares += (value - m) * (value - m);
        }
        out[k] = (squares / (n - ddof) as f64).sqrt();
    }
}

fn absolute_deviation(v: &[f64], out: &mut [f64], n: usize) {
    not_full(out, n);
    for k in n.saturating_sub(1)..v.len() {
        let w = &v[k + 1 - n..=k];
        let m = mean(w);
        let mut total = 0.0;
        for &value in w {
            total += (value - m).abs();
        }
        out[k] = total / n as f64;
    }
}

fn fitted_slope(v: &[f64], out: &mut [f64], n: usize) {
    let middle = (n - 1) as f64 / 2.0;
    not_full(out, n);
    for k in n.saturating_sub(1)..v.len() {
        let w = &v[k + 1 - n..=k];
        let mut moment = 0.0;
        for (i, &value) in w.iter().enumerate() {
            moment += (i as f64 - middle) * value;
        }
        out[k] = moment / ((n * (n * n - 1)) as f64 / 12.0);
    }
}

/// Highest (sign 1) or lowest (sign −1) of the last n bars, or the bars since it, from a monotonic deque.
fn extreme(v: &[f64], out: &mut [f64], n: usize, sign: f64, bars: bool) {
    let mut queue = vec![0usize; v.len()];
    let (mut head, mut tail) = (0, 0);
    for k in 0..v.len() {
        while tail > head && sign * v[queue[tail - 1]] <= sign * v[k] {
            tail -= 1;
        }
        queue[tail] = k;
        tail += 1;
        if n > 0 && queue[head] + n <= k {
            head += 1;
        }
        let best = queue[head];
        out[k] = if k + 1 < n {
            f64::NAN
        } else if bars {
            (k - best) as f64
        } else {
            v[best]
        };
    }
}

fn latest_rank(v: &[f64], out: &mut [f64], n: usize) {
    not_full(out, n);
    for k in n.saturating_sub(1)..v.len() {
        let (mut less, mut equal) = (0i64, 0i64);
        for &value in &v[k + 1 - n..=k] {
            less += (value < v[k]) as i64;
            equal += (value == v[k]) as i64;
        }
        out[k] = (less as f64 + (equal + 1) as f64 / 2.0) / n as f64;
    }
}

fn correlation(x: &[f64], y: &[f64], out: &mut [f64], n: usize) {
    not_full(out, n);
    for k in n.saturating_sub(1)..x.len() {
        let (a, b) = (&x[k + 1 - n..=k], &y[k + 1 - n..=k]);
        if constant(a) || constant(b) {
            out[k] = f64::NAN;
            continue;
        }
        let (mean_a, mean_b) = (mean(a), mean(b));
        let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
        for i in 0..n {
            ab += (a[i] - mean_a) * (b[i] - mean_b);
            aa += (a[i] - mean_a) * (a[i] - mean_a);
            bb += (b[i] - mean_b) * (b[i] - mean_b);
        }
        out[k] = ab / (aa * bb).sqrt();
    }
}
