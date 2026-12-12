//! Operators that carry state along each stock's bars: lags, smoothing, crossings and events.

use ndarray::ArrayView2;

use crate::drivers::{per_stock, per_stock2};
use crate::inputs::{KernelError, Value, truth, window};
use crate::logic::condition;
use crate::{Grid, Result};

/// REF: the value n bars back; a negative n would look ahead and is refused.
pub fn ref_(x: ArrayView2<f64>, n: i64) -> Result {
    let n = window(n, 0)?;
    Ok(per_stock(x, |v, out| lagged(v, out, n)))
}

/// EMA: exponential mean with weight 2 / (n + 1), from the first bar; it depends on the grid's first row.
pub fn ema(x: ArrayView2<f64>, n: i64) -> Result {
    let n = window(n, 1)? + 1;
    Ok(per_stock(x, |v, out| smoothed(v, out, n, 2)))
}

/// SMA: TDX's y = (m·x + (n − m)·y') / n from the first bar; it depends on the grid's first row.
pub fn sma(x: ArrayView2<f64>, n: i64, m: i64) -> Result {
    let (n, m) = (window(n, 1)?, window(m, 1)?);
    if m > n {
        return Err(KernelError::SmaWeight {
            m: m as i64,
            n: n as i64,
        });
    }
    Ok(per_stock(x, |v, out| smoothed(v, out, n, m)))
}

/// CROSS: 1 on the bar where a rises above b (a > b now, a <= b on the previous shared bar), else 0.
pub fn cross<'a>(a: ArrayView2<'a, f64>, b: impl Into<Value<'a>>) -> Result {
    per_stock2(a, b.into(), crossed)
}

/// BARSLAST: bars since cond was last true, NaN before it first is; counts from the grid's first row.
pub fn barslast(cond: ArrayView2<f64>) -> Result {
    Ok(per_stock(condition(cond)?.view(), since))
}

/// BARSCOUNT: bars so far, today included; counts from the grid's first row.
pub fn barscount(x: ArrayView2<f64>) -> Grid {
    per_stock(x, counted)
}

/// VALUEWHEN: x on the last bar where cond was true, NaN before it first is; depends on the grid's first row.
pub fn valuewhen<'a>(cond: ArrayView2<f64>, x: impl Into<Value<'a>>) -> Result {
    let cond = condition(cond)?;
    per_stock2(cond.view(), x.into(), last_value)
}

fn lagged(v: &[f64], out: &mut [f64], n: usize) {
    for k in 0..v.len() {
        out[k] = if k >= n { v[k - n] } else { f64::NAN };
    }
}

fn smoothed(v: &[f64], out: &mut [f64], n: usize, m: usize) {
    for k in 0..v.len() {
        out[k] = if k == 0 {
            v[k]
        } else {
            (m as f64 * v[k] + (n - m) as f64 * out[k - 1]) / n as f64
        };
    }
}

fn crossed(a: &[f64], b: &[f64], out: &mut [f64]) {
    for k in 0..a.len() {
        out[k] = truth(k > 0 && a[k] > b[k] && a[k - 1] <= b[k - 1]);
    }
}

fn since(cond: &[f64], out: &mut [f64]) {
    let mut last = None;
    for k in 0..cond.len() {
        if cond[k] != 0.0 {
            last = Some(k);
        }
        out[k] = last.map_or(f64::NAN, |last| (k - last) as f64);
    }
}

fn counted(v: &[f64], out: &mut [f64]) {
    for (k, cell) in out.iter_mut().enumerate().take(v.len()) {
        *cell = (k + 1) as f64;
    }
}

fn last_value(cond: &[f64], x: &[f64], out: &mut [f64]) {
    let mut value = f64::NAN;
    for k in 0..cond.len() {
        if cond[k] != 0.0 {
            value = x[k];
        }
        out[k] = value;
    }
}
