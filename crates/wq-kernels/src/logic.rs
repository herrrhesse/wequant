//! Comparisons and logic, cell by cell: 1.0 true, 0.0 false, NaN where an input has no value.

use ndarray::ArrayView2;

use crate::Result;
use crate::inputs::{Value, cellwise3, defined, elementwise1, elementwise2, elementwise3, truth};

/// GT: a > b.
pub fn gt<'a>(a: impl Into<Value<'a>>, b: impl Into<Value<'a>>) -> Result {
    elementwise2(a.into(), b.into(), |a, b| truth(a > b))
}

/// GE: a >= b.
pub fn ge<'a>(a: impl Into<Value<'a>>, b: impl Into<Value<'a>>) -> Result {
    elementwise2(a.into(), b.into(), |a, b| truth(a >= b))
}

/// LT: a < b.
pub fn lt<'a>(a: impl Into<Value<'a>>, b: impl Into<Value<'a>>) -> Result {
    elementwise2(a.into(), b.into(), |a, b| truth(a < b))
}

/// LE: a <= b.
pub fn le<'a>(a: impl Into<Value<'a>>, b: impl Into<Value<'a>>) -> Result {
    elementwise2(a.into(), b.into(), |a, b| truth(a <= b))
}

/// EQ: a == b.
pub fn eq<'a>(a: impl Into<Value<'a>>, b: impl Into<Value<'a>>) -> Result {
    elementwise2(a.into(), b.into(), |a, b| truth(a == b))
}

/// AND: both a and b are nonzero.
pub fn and<'a>(a: impl Into<Value<'a>>, b: impl Into<Value<'a>>) -> Result {
    elementwise2(a.into(), b.into(), |a, b| truth(a != 0.0 && b != 0.0))
}

/// OR: a or b is nonzero.
pub fn or<'a>(a: impl Into<Value<'a>>, b: impl Into<Value<'a>>) -> Result {
    elementwise2(a.into(), b.into(), |a, b| truth(a != 0.0 || b != 0.0))
}

/// NOT: a is zero.
pub fn not<'a>(a: impl Into<Value<'a>>) -> Result {
    elementwise1(a.into(), |a| truth(a == 0.0))
}

/// IF: a where cond is nonzero, b where it is zero; NaN where cond, or the value picked, has none.
pub fn if_<'a>(cond: impl Into<Value<'a>>, a: impl Into<Value<'a>>, b: impl Into<Value<'a>>) -> Result {
    cellwise3(cond.into(), a.into(), b.into(), |cond, a, b| {
        defined(if cond != 0.0 { a } else { b }, &[cond])
    })
}

/// BETWEEN: x lies between lo and hi inclusive, in either order.
pub fn between<'a>(x: impl Into<Value<'a>>, lo: impl Into<Value<'a>>, hi: impl Into<Value<'a>>) -> Result {
    elementwise3(x.into(), lo.into(), hi.into(), |x, lo, hi| {
        truth(lo <= x && x <= hi || hi <= x && x <= lo)
    })
}

/// A time-series condition as 1.0 (finite and nonzero) or 0.0, NaN without a bar.
pub(crate) fn condition(cond: ArrayView2<f64>) -> Result {
    elementwise1(Value::Grid(cond), |c| truth(c != 0.0))
}
