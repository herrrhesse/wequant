//! Arithmetic cell by cell, NaN where an input has no value or the result is not finite.

use crate::Result;
use crate::inputs::{Value, elementwise1, elementwise2};

/// MAX: the larger of a and b (b when they are equal, as numpy's maximum).
pub fn max<'a>(a: impl Into<Value<'a>>, b: impl Into<Value<'a>>) -> Result {
    elementwise2(a.into(), b.into(), |a, b| if a > b { a } else { b })
}

/// MIN: the smaller of a and b (b when they are equal, as numpy's minimum).
pub fn min<'a>(a: impl Into<Value<'a>>, b: impl Into<Value<'a>>) -> Result {
    elementwise2(a.into(), b.into(), |a, b| if a < b { a } else { b })
}

/// DIV: a / b; NaN where b is zero.
pub fn div<'a>(a: impl Into<Value<'a>>, b: impl Into<Value<'a>>) -> Result {
    elementwise2(a.into(), b.into(), |a, b| a / b)
}

/// ABS: |x|.
pub fn abs<'a>(x: impl Into<Value<'a>>) -> Result {
    elementwise1(x.into(), f64::abs)
}

/// LN: the natural logarithm from the platform's libm, as numpy's log; NaN where x <= 0.
pub fn ln<'a>(x: impl Into<Value<'a>>) -> Result {
    elementwise1(x.into(), f64::ln)
}

/// ADD: a + b.
pub fn add<'a>(a: impl Into<Value<'a>>, b: impl Into<Value<'a>>) -> Result {
    elementwise2(a.into(), b.into(), |a, b| a + b)
}

/// SUB: a − b.
pub fn sub<'a>(a: impl Into<Value<'a>>, b: impl Into<Value<'a>>) -> Result {
    elementwise2(a.into(), b.into(), |a, b| a - b)
}

/// MUL: a × b.
pub fn mul<'a>(a: impl Into<Value<'a>>, b: impl Into<Value<'a>>) -> Result {
    elementwise2(a.into(), b.into(), |a, b| a * b)
}
