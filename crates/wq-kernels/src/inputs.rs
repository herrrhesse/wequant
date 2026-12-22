//! Operator inputs: grids and scalars, numpy's broadcasting, windows, and the rule that NaN and ±inf mean no value.

use std::fmt;

use ndarray::{ArrayView2, ShapeBuilder, Zip};

use crate::drivers::fortran;
use crate::{Grid, Result};

/// An operator argument: a grid, or a number that has a value every day.
#[derive(Clone, Copy, Debug)]
pub enum Value<'a> {
    Grid(ArrayView2<'a, f64>),
    Scalar(f64),
}

impl Value<'_> {
    /// The same value, borrowed for a shorter time (grid views do not shorten on their own).
    pub fn reborrow(&self) -> Value<'_> {
        match self {
            Value::Grid(g) => Value::Grid(g.view()),
            Value::Scalar(s) => Value::Scalar(*s),
        }
    }
}

impl From<f64> for Value<'_> {
    fn from(value: f64) -> Self {
        Value::Scalar(value)
    }
}

impl<'a> From<ArrayView2<'a, f64>> for Value<'a> {
    fn from(grid: ArrayView2<'a, f64>) -> Self {
        Value::Grid(grid)
    }
}

impl<'a> From<&'a Grid> for Value<'a> {
    fn from(grid: &'a Grid) -> Self {
        Value::Grid(grid.view())
    }
}

/// Why an operator refused its arguments; the messages are the Python version's.
#[derive(Clone, Debug, PartialEq)]
pub enum KernelError {
    /// A window below the operator's minimum (a negative one included).
    Window { n: i64, minimum: i64 },
    /// Grids whose shapes do not broadcast to one.
    Shapes(Vec<(usize, usize)>),
    /// SMA's weight m above its n.
    SmaWeight { m: i64, n: i64 },
}

impl fmt::Display for KernelError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            KernelError::Window { n, minimum } => {
                write!(f, "window {n} is below the minimum {minimum}")
            }
            KernelError::Shapes(shapes) => write!(f, "shapes {shapes:?} do not broadcast together"),
            KernelError::SmaWeight { m, n } => write!(f, "SMA weight m = {m} exceeds n = {n}"),
        }
    }
}

impl std::error::Error for KernelError {}

/// n as a window length; refused below minimum.
pub(crate) fn window(n: i64, minimum: i64) -> Result<usize> {
    if n < minimum {
        return Err(KernelError::Window { n, minimum });
    }
    Ok(n as usize)
}

/// The shape numpy broadcasts the grids among values to; (1, 1) when all are scalars.
pub(crate) fn broadcast_shape(values: &[Value]) -> Result<(usize, usize)> {
    let shapes: Vec<(usize, usize)> = values
        .iter()
        .filter_map(|v| match v {
            Value::Grid(g) => Some(g.dim()),
            Value::Scalar(_) => None,
        })
        .collect();
    let rows = common(shapes.iter().map(|s| s.0));
    let cols = common(shapes.iter().map(|s| s.1));
    rows.zip(cols).ok_or(KernelError::Shapes(shapes))
}

/// The length the lengths of one axis broadcast to: they agree, or are 1.
fn common(lengths: impl Iterator<Item = usize>) -> Option<usize> {
    let mut length = 1;
    for next in lengths.filter(|&n| n != 1) {
        if length != 1 && length != next {
            return None;
        }
        length = next;
    }
    Some(length)
}

/// value seen as a grid of shape: a scalar, or a grid of length 1 along an axis, repeated along it.
pub(crate) fn spread<'b>(value: &'b Value<'_>, shape: (usize, usize)) -> ArrayView2<'b, f64> {
    match value {
        Value::Grid(g) => g.broadcast(shape).expect("shapes checked by broadcast_shape"),
        Value::Scalar(s) => ArrayView2::from_shape(shape.strides((0, 0)), std::slice::from_ref(s)).expect("one cell"),
    }
}

/// A cell-by-cell operator's result, still zeros: column-major when every grid among values is, as numpy keeps such
/// inputs' order, else row-major. The order never changes a cell.
fn output(shape: (usize, usize), values: &[&Value]) -> Grid {
    let column_major = values.iter().all(|value| match value {
        Value::Grid(grid) => fortran(grid),
        Value::Scalar(_) => true,
    });
    Grid::zeros(shape.set_f(column_major))
}

/// op over one value, NaN wherever the input or the result is not finite.
pub(crate) fn elementwise1(a: Value<'_>, op: impl Fn(f64) -> f64 + Sync) -> Result {
    let shape = broadcast_shape(&[a])?;
    let mut out = output(shape, &[&a]);
    Zip::from(&mut out)
        .and(spread(&a, shape))
        .par_for_each(|o, &a| *o = defined(op(a), &[a]));
    Ok(out)
}

/// op over two values, NaN wherever an input or the result is not finite.
pub(crate) fn elementwise2<'a>(a: Value<'a>, b: Value<'a>, op: impl Fn(f64, f64) -> f64 + Sync) -> Result {
    let shape = broadcast_shape(&[a, b])?;
    let mut out = output(shape, &[&a, &b]);
    Zip::from(&mut out)
        .and(spread(&a, shape))
        .and(spread(&b, shape))
        .par_for_each(|o, &a, &b| *o = defined(op(a, b), &[a, b]));
    Ok(out)
}

/// op over three values, NaN wherever an input or the result is not finite.
pub(crate) fn elementwise3<'a>(
    a: Value<'a>,
    b: Value<'a>,
    c: Value<'a>,
    op: impl Fn(f64, f64, f64) -> f64 + Sync,
) -> Result {
    cellwise3(a, b, c, |a, b, c| defined(op(a, b, c), &[a, b, c]))
}

/// op over three values as they are, finite or not.
pub(crate) fn cellwise3<'a>(
    a: Value<'a>,
    b: Value<'a>,
    c: Value<'a>,
    op: impl Fn(f64, f64, f64) -> f64 + Sync,
) -> Result {
    let shape = broadcast_shape(&[a, b, c])?;
    let mut out = output(shape, &[&a, &b, &c]);
    Zip::from(&mut out)
        .and(spread(&a, shape))
        .and(spread(&b, shape))
        .and(spread(&c, shape))
        .par_for_each(|o, &a, &b, &c| *o = op(a, b, c));
    Ok(out)
}

/// result, or NaN when it or one of inputs is not finite.
pub(crate) fn defined(result: f64, inputs: &[f64]) -> f64 {
    if result.is_finite() && inputs.iter().all(|x| x.is_finite()) {
        result
    } else {
        f64::NAN
    }
}

/// A comparison's or a logical operator's answer as a number.
pub(crate) fn truth(yes: bool) -> f64 {
    if yes { 1.0 } else { 0.0 }
}
