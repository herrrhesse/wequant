//! Every operator gives the same bits however its grids lie in memory and however many threads run.

mod common;

use common::{Arg, call, cases, inputs, same, values};
use ndarray::{ShapeBuilder, s};
use wq_kernels::{Grid, Value};

#[test]
fn the_cases_have_every_operator() {
    let ops: std::collections::BTreeSet<&str> = cases().into_iter().map(|(op, ..)| op).collect();
    assert_eq!(ops.len(), 45, "{ops:?}");
}

/// The result has its inputs' order, so a chain of operators on the panel's column-major grids never turns them.
#[test]
fn a_grid_gives_the_same_bits_in_any_layout_and_the_result_keeps_it() {
    let grids = inputs();
    let by_column: Vec<_> = grids.iter().map(|(n, g)| (*n, column_major(g))).collect();
    let padded: Vec<_> = grids.iter().map(|(n, g)| (*n, strided(g))).collect();
    for (op, args, params) in cases() {
        let plain = call(op, &values(&args, &grids), &params);
        let turned = call(op, &values(&args, &by_column), &params);
        let apart = call(op, &strided_values(&args, &padded), &params);
        assert!(plain.is_standard_layout(), "{op} {args:?}: row by row");
        assert!(turned.t().is_standard_layout(), "{op} {args:?}: column by column");
        assert!(same(turned.view(), plain.view()), "{op} {args:?}: column by column");
        assert!(same(apart.view(), plain.view()), "{op} {args:?}: with gaps");
    }
}

#[test]
fn the_thread_count_does_not_change_a_bit() {
    let grids = inputs();
    let pool = |n| rayon::ThreadPoolBuilder::new().num_threads(n).build().unwrap();
    let (one, four) = (pool(1), pool(4));
    for (op, args, params) in cases() {
        let run = |pool: &rayon::ThreadPool| pool.install(|| call(op, &values(&args, &grids), &params));
        assert!(same(run(&one).view(), run(&four).view()), "{op} {args:?}");
    }
}

fn column_major(g: &Grid) -> Grid {
    let mut f = Grid::zeros(g.dim().f());
    f.assign(g);
    f
}

/// g inside a grid twice its size, at every other row and column.
fn strided(g: &Grid) -> Grid {
    let mut big = Grid::from_elem((g.nrows() * 2, g.ncols() * 2), -7.0);
    big.slice_mut(s![..;2, ..;2]).assign(g);
    big
}

fn strided_values<'a>(args: &[Arg], padded: &'a [(&'static str, Grid)]) -> Vec<Value<'a>> {
    values(args, padded)
        .into_iter()
        .map(|v| match v {
            Value::Grid(g) => Value::Grid(g.slice_move(s![..;2, ..;2])),
            scalar => scalar,
        })
        .collect()
}
