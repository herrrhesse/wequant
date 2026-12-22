//! Drivers that run a kernel over each stock's bars or each date's values: the one home of the skip-NaN rule.
//!
//! A kernel sees only the finite cells of its column (or row), in order; its results go back to their positions and
//! every other cell is NaN. Columns and rows are independent, so the result does not depend on the thread count.
//!
//! The grid is worked through in tiles of TILE columns, copied to column-major buffers: one pass over the rows of a
//! date-major grid then serves TILE stocks, and each kernel reads and writes contiguous slices.

use ndarray::{ArrayView2, ArrayViewMut2, Axis, ShapeBuilder, Slice};
use rayon::prelude::*;

use crate::inputs::{Value, broadcast_shape, spread};
use crate::{Grid, Result};

/// Columns per tile: rows × TILE cells of each buffer stay in the cache while their columns run.
const TILE: usize = 32;

/// kern(bars, result) over each column's finite cells; NaN on days without a bar.
pub(crate) fn per_stock(x: ArrayView2<f64>, kern: impl Fn(&[f64], &mut [f64]) + Sync) -> Grid {
    run(x, None, &|xs, _, result| kern(xs, result))
}

/// kern(xs, ys, result) over the rows where both x and y have a value, column by column; y may be a scalar.
pub(crate) fn per_stock2(x: ArrayView2<f64>, y: Value, kern: impl Fn(&[f64], &[f64], &mut [f64]) + Sync) -> Result {
    let shape = broadcast_shape(&[Value::Grid(x.view()), y.reborrow()])?;
    let (xs, ys) = (x.broadcast(shape).expect("checked"), spread(&y, shape));
    Ok(run(xs, Some(ys), &kern)) // a broadcast x is not column-major, so neither is the result, as in numpy
}

/// kern(values, result) over each date's finite values: per_stock on the transposed grid.
pub(crate) fn per_date(x: ArrayView2<f64>, kern: impl Fn(&[f64], &mut [f64]) + Sync) -> Grid {
    per_stock(x.reversed_axes(), kern).reversed_axes()
}

type Kernel2<'k> = dyn Fn(&[f64], &[f64], &mut [f64]) + Sync + 'k;

/// The driver: tiles of columns in parallel; the result column-major when x is.
fn run(x: ArrayView2<f64>, y: Option<ArrayView2<f64>>, kern: &Kernel2) -> Grid {
    let mut out = Grid::zeros(x.dim().set_f(fortran(&x)));
    out.axis_chunks_iter_mut(Axis(1), TILE)
        .into_par_iter()
        .zip(x.axis_chunks_iter(Axis(1), TILE))
        .enumerate()
        .for_each_init(Tile::default, |tile, (t, (mut out, x))| {
            let y = y.map(|mut y| {
                y.slice_axis_inplace(Axis(1), Slice::from(t * TILE..t * TILE + x.ncols()));
                y
            });
            tile.run(x, y, kern);
            out.assign(&tile.result());
        });
    out
}

/// One thread's buffers: a tile of x (and y) column-major, the kept cells of a column, and the tile's results.
#[derive(Default)]
struct Tile {
    rows: usize,
    cols: usize,
    x: Vec<f64>,
    y: Vec<f64>,
    xs: Vec<f64>,
    ys: Vec<f64>,
    kept: Vec<f64>,
    out: Vec<f64>,
}

impl Tile {
    /// kern on each column of x (and y), into self.out.
    fn run(&mut self, x: ArrayView2<f64>, y: Option<ArrayView2<f64>>, kern: &Kernel2) {
        (self.rows, self.cols) = x.dim();
        let cells = self.rows * self.cols;
        for buffer in [&mut self.x, &mut self.y, &mut self.out] {
            buffer.resize(cells, 0.0);
        }
        for buffer in [&mut self.xs, &mut self.ys, &mut self.kept] {
            buffer.resize(self.rows, 0.0);
        }
        load(&mut self.x[..cells], x);
        if let Some(y) = y {
            load(&mut self.y[..cells], y);
        }
        for c in 0..self.cols {
            let column = c * self.rows..(c + 1) * self.rows;
            let ys = y.map(|_| &self.y[column.clone()]);
            let m = gather(&self.x[column.clone()], ys, &mut self.xs, &mut self.ys);
            let paired = if ys.is_some() { m } else { 0 };
            kern(&self.xs[..m], &self.ys[..paired], &mut self.kept[..m]);
            scatter(&self.kept[..m], &self.x[column.clone()], ys, &mut self.out[column]);
        }
    }

    /// The results as a column-major view.
    fn result(&self) -> ArrayView2<'_, f64> {
        ArrayView2::from_shape((self.rows, self.cols).f(), &self.out[..self.rows * self.cols]).expect("sized")
    }
}

/// grid copied into buffer, column after column.
fn load(buffer: &mut [f64], grid: ArrayView2<f64>) {
    ArrayViewMut2::from_shape(grid.dim().f(), buffer)
        .expect("sized")
        .assign(&grid);
}

/// The cells where x (and y, if given) are finite, in order, to the front of xs (and ys); how many there are.
/// Branch-free, as the Python version: every cell is written and only a kept one advances the count.
fn gather(x: &[f64], y: Option<&[f64]>, xs: &mut [f64], ys: &mut [f64]) -> usize {
    let mut m = 0;
    match y {
        None => {
            for &v in x {
                xs[m] = v;
                m += usize::from(v.is_finite());
            }
        }
        Some(y) => {
            for (&v, &w) in x.iter().zip(y) {
                xs[m] = v;
                ys[m] = w;
                m += usize::from(v.is_finite() && w.is_finite());
            }
        }
    }
    m
}

/// Every cell of out: the next result where x (and y) are finite, NaN elsewhere.
fn scatter(result: &[f64], x: &[f64], y: Option<&[f64]>, out: &mut [f64]) {
    let mut k = 0;
    for (i, cell) in out.iter_mut().enumerate() {
        let kept = x[i].is_finite() && y.is_none_or(|y| y[i].is_finite());
        *cell = if kept { result[k] } else { f64::NAN };
        k += usize::from(kept);
    }
}

/// Whether x is laid out column by column (numpy's f_contiguous).
pub(crate) fn fortran(x: &ArrayView2<f64>) -> bool {
    x.t().is_standard_layout()
}
