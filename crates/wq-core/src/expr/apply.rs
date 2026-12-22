//! An operator applied to its evaluated arguments (vocab.py's OPERATORS): the wq-kernels function of its name.

use wq_kernels::ndarray::{Array2, ArrayView2};
use wq_kernels::{self as k, KernelError, Value};

use super::grid::Grid;

/// An evaluated argument: a grid, a constant (NaN for None) or a count.
pub(crate) enum Operand<'p> {
    Grid(Grid<'p>),
    Float(f64),
    Int(i64),
}

/// The operator name on args, as wequant.ops computes it. The tree was checked, so each argument has the role its
/// operator gives it.
pub(crate) fn apply(name: &str, args: &[Operand]) -> Result<Array2<f64>, KernelError> {
    let s = |i: usize| series(&args[i]);
    let x = |i: usize| value(&args[i]);
    let n = |i: usize| count(&args[i]);
    match name {
        "REF" => k::ref_(s(0), n(1)),
        "MA" => k::ma(s(0), n(1)),
        "EMA" => k::ema(s(0), n(1)),
        "SMA" => k::sma(s(0), n(1), n(2)),
        "WMA" => k::wma(s(0), n(1)),
        "SUM" => k::sum(s(0), n(1)),
        "HHV" => k::hhv(s(0), n(1)),
        "LLV" => k::llv(s(0), n(1)),
        "HHVBARS" => k::hhvbars(s(0), n(1)),
        "LLVBARS" => k::llvbars(s(0), n(1)),
        "STD" => k::std(s(0), n(1)),
        "STDP" => k::stdp(s(0), n(1)),
        "AVEDEV" => k::avedev(s(0), n(1)),
        "SLOPE" => k::slope(s(0), n(1)),
        "COUNT" => k::count(s(0), n(1)),
        "EVERY" => k::every(s(0), n(1)),
        "EXIST" => k::exist(s(0), n(1)),
        "TS_RANK" => k::ts_rank(s(0), n(1)),
        "CORR" => k::corr(s(0), x(1), n(2)),
        "CROSS" => k::cross(s(0), x(1)),
        "BARSLAST" => k::barslast(s(0)),
        "BARSCOUNT" => Ok(k::barscount(s(0))),
        "VALUEWHEN" => k::valuewhen(s(0), x(1)),
        "CS_RANK" => Ok(k::cs_rank(s(0))),
        "CS_PCT" => Ok(k::cs_pct(s(0))),
        "CS_ZSCORE" => Ok(k::cs_zscore(s(0))),
        "CS_DEMEAN" => Ok(k::cs_demean(s(0))),
        "GT" => k::gt(x(0), x(1)),
        "GE" => k::ge(x(0), x(1)),
        "LT" => k::lt(x(0), x(1)),
        "LE" => k::le(x(0), x(1)),
        "EQ" => k::eq(x(0), x(1)),
        "AND" => k::and(x(0), x(1)),
        "OR" => k::or(x(0), x(1)),
        "NOT" => k::not(x(0)),
        "IF" => k::if_(x(0), x(1), x(2)),
        "BETWEEN" => k::between(x(0), x(1), x(2)),
        "MAX" => k::max(x(0), x(1)),
        "MIN" => k::min(x(0), x(1)),
        "ABS" => k::abs(x(0)),
        "DIV" => k::div(x(0), x(1)),
        "LN" => k::ln(x(0)),
        "ADD" => k::add(x(0), x(1)),
        "SUB" => k::sub(x(0), x(1)),
        "MUL" => k::mul(x(0), x(1)),
        _ => unreachable!("a checked tree names an operator of the vocabulary, not {name}"),
    }
}

/// A series or condition argument: always an expression in a checked tree.
fn series<'a>(arg: &'a Operand) -> ArrayView2<'a, f64> {
    match arg {
        Operand::Grid(grid) => grid.view(),
        _ => unreachable!("a checked tree gives a series here"),
    }
}

/// A value argument: a series or a constant.
fn value<'a>(arg: &'a Operand) -> Value<'a> {
    match arg {
        Operand::Grid(grid) => Value::Grid(grid.view()),
        Operand::Float(x) => Value::Scalar(*x),
        Operand::Int(n) => Value::Scalar(*n as f64),
    }
}

/// A count or weight argument: always an integer constant in a checked tree.
fn count(arg: &Operand) -> i64 {
    match arg {
        Operand::Int(n) => *n,
        _ => unreachable!("a checked tree gives an integer constant here"),
    }
}
