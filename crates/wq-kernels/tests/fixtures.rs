//! Every case of tools/diff/kernel_fixtures.py: the Rust operators give the Python version's results bit for bit.

mod common;

use common::{Arg, call, cases, differences, fixtures, inputs, read_npy, values};
use ndarray::{ShapeBuilder, s};
use wq_kernels::{Grid, Value};

/// How far LN may be from the fixtures: Python's np.log picks its code by CPU (numpy's own AVX-512 log, else the C
/// library's) while Rust's ln is the C library's, and fixtures written on one machine may be read on another whose C
/// library rounds differently.
const LIBM_ULPS: u64 = 1;

#[test]
fn every_case_matches_the_python_result_bit_for_bit() {
    let grids = inputs();
    let mut failed = Vec::new();
    for case in cases() {
        let expected = read_npy(&fixtures().join(format!("{}.npy", case.name)));
        let actual = call(&case.op, &values(&case.args, &grids), &case.params);
        let ulps = if case.libm { LIBM_ULPS } else { 0 };
        let found = differences(actual.view(), expected.view(), ulps);
        if !found.is_empty() {
            failed.push(format!(
                "{}: {} cells, first {:?}",
                case.name,
                found.len(),
                &found[..found.len().min(3)]
            ));
        }
    }
    assert!(
        failed.is_empty(),
        "{} cases differ:\n{}",
        failed.len(),
        failed.join("\n")
    );
}

#[test]
fn the_fixtures_cover_all_45_operators() {
    let ops: std::collections::BTreeSet<String> = cases().into_iter().map(|c| c.op).collect();
    assert_eq!(ops.len(), 45, "{ops:?}");
}

#[test]
fn a_grid_gives_the_same_bits_in_any_layout() {
    let grids = inputs();
    let fortran: Vec<_> = grids.iter().map(|(n, g)| (n.clone(), column_major(g))).collect();
    let padded: Vec<_> = grids.iter().map(|(n, g)| (n.clone(), strided(g))).collect();
    for case in cases() {
        let expected = call(&case.op, &values(&case.args, &grids), &case.params);
        let column_major = call(&case.op, &values(&case.args, &fortran), &case.params);
        let every_other = call(&case.op, &strided_values(&case.args, &padded), &case.params);
        assert!(
            differences(column_major.view(), expected.view(), 0).is_empty(),
            "{} (column-major)",
            case.name
        );
        assert!(
            differences(every_other.view(), expected.view(), 0).is_empty(),
            "{} (strided)",
            case.name
        );
    }
}

/// Every case on row-major and on column-major grids: Python's bits either way, and the result in its inputs' order,
/// as numpy keeps an F-ordered input's; so a chain of operators on the panel's column-major grids never turns them.
#[test]
fn a_result_keeps_its_inputs_order_with_python_s_bits() {
    let grids = inputs();
    let fortran: Vec<_> = grids.iter().map(|(n, g)| (n.clone(), column_major(g))).collect();
    for case in cases() {
        let expected = read_npy(&fixtures().join(format!("{}.npy", case.name)));
        let ulps = if case.libm { LIBM_ULPS } else { 0 };
        for (grids, by_column) in [(&grids, false), (&fortran, true)] {
            let actual = call(&case.op, &values(&case.args, grids), &case.params);
            let order = if by_column { "column-major" } else { "row-major" };
            assert!(
                differences(actual.view(), expected.view(), ulps).is_empty(),
                "{} on {order} grids",
                case.name
            );
            let kept = if by_column {
                actual.t().is_standard_layout()
            } else {
                actual.is_standard_layout()
            };
            assert!(kept, "{}: the result of {order} grids is not {order}", case.name);
        }
    }
}

#[test]
fn the_thread_count_does_not_change_a_bit() {
    let grids = inputs();
    let one = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap();
    let four = rayon::ThreadPoolBuilder::new().num_threads(4).build().unwrap();
    for case in cases() {
        let run = |pool: &rayon::ThreadPool| pool.install(|| call(&case.op, &values(&case.args, &grids), &case.params));
        assert!(
            differences(run(&one).view(), run(&four).view(), 0).is_empty(),
            "{}",
            case.name
        );
    }
}

/// g laid out column by column.
fn column_major(g: &Grid) -> Grid {
    let mut f = Grid::zeros(g.dim().f());
    f.assign(g);
    assert!(f.t().is_standard_layout());
    f
}

/// g inside a grid twice its size, at every other row and column.
fn strided(g: &Grid) -> Grid {
    let mut big = Grid::from_elem((g.nrows() * 2, g.ncols() * 2), -7.0);
    big.slice_mut(s![..;2, ..;2]).assign(g);
    big
}

/// The case's arguments as views of every other row and column of the padded grids (strides of 2).
fn strided_values<'a>(args: &[Arg], padded: &'a [(String, Grid)]) -> Vec<Value<'a>> {
    values(args, padded)
        .into_iter()
        .map(|v| match v {
            Value::Grid(g) => Value::Grid(g.slice_move(s![..;2, ..;2])),
            scalar => scalar,
        })
        .collect()
}

#[test]
fn a_difference_of_one_bit_is_reported_and_nan_matches_nan() {
    let expected = ndarray::array![[1.0, f64::NAN, 0.0]];
    let actual = ndarray::array![[f64::from_bits(1.0f64.to_bits() + 1), f64::NAN, -0.0]];
    let found = differences(actual.view(), expected.view(), 0);
    assert_eq!(found.iter().map(|d| d.0).collect::<Vec<_>>(), vec![(0, 0), (0, 2)]);
    assert_eq!(differences(actual.view(), expected.view(), 1).len(), 1); // the sign of zero is never a rounding
}

/// No check: how many LN cells here differ from the fixtures in their last bit, for the report
/// (`cargo test -- --show-output` prints it; CI does).
#[test]
fn ln_cells_off_by_one_bit_here() {
    let grids = inputs();
    let (mut off, mut total) = (0, 0);
    for case in cases().into_iter().filter(|c| c.libm) {
        let expected = read_npy(&fixtures().join(format!("{}.npy", case.name)));
        let actual = call(&case.op, &values(&case.args, &grids), &case.params);
        off += differences(actual.view(), expected.view(), 0).len();
        total += expected.iter().filter(|v| v.is_finite()).count();
    }
    println!(
        "LN on {} {}: {off} of {total} finite cells differ from the fixtures",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
}
