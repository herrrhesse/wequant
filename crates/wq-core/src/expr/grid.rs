//! The grids an evaluation reads and makes: the panel's own matrices, borrowed, and the operators' results, shared.

use std::sync::Arc;

use wq_kernels::ndarray::{Array2, ArrayView2, ShapeBuilder};
use wq_store::Matrix;

/// A (T, N) float64 grid of an expression's values on a panel's days × codes, NaN where there is none. Read-only, as
/// Python's are.
#[derive(Clone, Debug)]
pub enum Grid<'p> {
    /// A matrix the panel holds (a raw or back-adjusted field, a limit price): never copied.
    Panel(&'p Matrix<f64>),
    /// A grid computed for the evaluation, shared between the expressions that use it and the cache.
    Computed(Arc<Array2<f64>>),
}

impl Grid<'_> {
    /// The grid as an array view: a panel matrix seen column by column, as it is stored.
    pub fn view(&self) -> ArrayView2<'_, f64> {
        match self {
            Grid::Panel(matrix) => matrix_view(matrix),
            Grid::Computed(grid) => grid.view(),
        }
    }

    /// Its (rows, columns).
    pub fn shape(&self) -> (usize, usize) {
        self.view().dim()
    }

    /// The grid as one the cache can keep beyond the panel: a panel matrix copied once.
    pub fn shared(&self) -> Arc<Array2<f64>> {
        match self {
            Grid::Panel(matrix) => Arc::new(matrix_view(matrix).to_owned()),
            Grid::Computed(grid) => Arc::clone(grid),
        }
    }

    /// The cells column by column, the order a matrix keeps them in.
    pub fn column_major(&self) -> Vec<f64> {
        self.view().t().iter().copied().collect()
    }
}

/// matrix as an array view, without copying: its cells are column by column (Fortran order).
pub(crate) fn matrix_view(matrix: &Matrix<f64>) -> ArrayView2<'_, f64> {
    ArrayView2::from_shape((matrix.rows(), matrix.cols()).f(), matrix.data()).expect("a matrix holds rows × cols")
}

/// grid as a matrix (a copy, column by column).
pub(crate) fn to_matrix(grid: ArrayView2<f64>) -> Matrix<f64> {
    let (rows, cols) = grid.dim();
    Matrix::new(rows, cols, grid.t().iter().copied().collect())
}

/// matrix as a computed grid, its cells taken over without copying.
pub(crate) fn computed(matrix: Matrix<f64>) -> Grid<'static> {
    let shape = (matrix.rows(), matrix.cols()).f();
    let grid = Array2::from_shape_vec(shape, matrix.into_data()).expect("a matrix holds rows × cols");
    Grid::Computed(Arc::new(grid))
}
