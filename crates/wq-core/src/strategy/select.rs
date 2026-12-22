//! A strategy's cross-section on a panel (wequant/strategy/select.py): its roots evaluated once on the whole panel, kept
//! on the decision rows.

use std::collections::HashMap;
use std::fmt;

use wq_kernels::ndarray::Array2;
use wq_store::Matrix;
use wq_store::date::iso;

use crate::expr::{Cache, EvalError, Expr, ExprError, Grid, evaluate_all};
use crate::panel::{Panel, PanelError};
use crate::strategy::compile::{Roots, comparison, contains};
use crate::strategy::errors::SpecError;
use crate::strategy::section::{Evaluated, Named, Section, cross_section};
use crate::strategy::strategy::Strategy;

/// Why a strategy has no cross-section on a panel.
#[derive(Debug)]
pub enum SelectError {
    /// The strategy does not fit the panel (admits_beijing).
    Spec(SpecError),
    Eval(EvalError),
    /// A root could not be built, which a checked strategy's always can.
    Expr(ExprError),
}

impl fmt::Display for SelectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SelectError::Spec(error) => error.fmt(f),
            SelectError::Eval(error) => error.fmt(f),
            SelectError::Expr(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for SelectError {}

impl From<SpecError> for SelectError {
    fn from(error: SpecError) -> SelectError {
        SelectError::Spec(error)
    }
}

impl From<EvalError> for SelectError {
    fn from(error: EvalError) -> SelectError {
        SelectError::Eval(error)
    }
}

impl From<PanelError> for SelectError {
    fn from(error: PanelError) -> SelectError {
        SelectError::Eval(error.into())
    }
}

impl From<ExprError> for SelectError {
    fn from(error: ExprError) -> SelectError {
        SelectError::Expr(error)
    }
}

/// The strategy's Section on the panel's rows: the pool and its parts evaluated together, then every other root, given
/// the pool's grid when one holds it, so the pool is computed once. values keeps each simple comparison's value side
/// too. SpecError admits_beijing when the pool admits a Beijing code on one of the rows.
pub fn select(
    strategy: &Strategy,
    panel: &Panel,
    rows: &[usize],
    cache: Option<&Cache>,
    values: bool,
) -> Result<Section, SelectError> {
    let roots = Roots::of(strategy)?;
    let (mut verdicts, seed) = family(&roots, panel, rows, cache)?;
    let mut sides = Vec::new();
    for (name, expr) in &roots.conditions {
        let side = if values { comparison(expr).map(|c| c.side) } else { None };
        let exprs: Vec<(&str, &Expr)> = [("condition", expr)]
            .into_iter()
            .chain(side.iter().map(|side| ("side", side)))
            .collect();
        let grids = evaluate_all(&exprs, panel, cache, &seed)?;
        verdicts.push((name.clone(), on_rows(&grids[0].1, rows, verdict)));
        if let Some((_, side)) = grids.get(1) {
            sides.push((name.clone(), on_rows(side, rows, |v| v)));
        }
    }
    let number = |expr: &Expr| -> Result<Array2<f64>, SelectError> {
        let grids = evaluate_all(&[("", expr)], panel, cache, &seed)?;
        Ok(on_rows(&grids[0].1, rows, |v| v))
    };
    let mut factors = Vec::new();
    for (name, expr) in &roots.factors {
        factors.push((name.clone(), number(expr)?));
    }
    let found = Evaluated {
        rows: rows.to_vec(),
        verdicts,
        factors,
        formula: roots.formula.as_ref().map(number).transpose()?,
        values: sides,
        listed: mask_on(panel.listed()?, rows),
        traded: mask_on(panel.traded()?, rows),
    };
    Ok(cross_section(strategy, found))
}

/// The universe's and the pool items' verdicts on rows, once the pool's are checked, and the pool's grid by its key when
/// a later root holds it; no other full grid outlives the call.
fn family<'p>(
    roots: &Roots,
    panel: &'p Panel,
    rows: &[usize],
    cache: Option<&Cache>,
) -> Result<(Named<i8>, HashMap<String, Grid<'p>>), SelectError> {
    let mut exprs: Vec<(&str, &Expr)> = roots.family.iter().map(|(name, expr)| (name.as_str(), expr)).collect();
    exprs.push(("pool", &roots.pool));
    let mut grids = evaluate_all(&exprs, panel, cache, &HashMap::new())?;
    let (_, pool) = grids.pop().expect("the pool");
    let field = if roots.family.len() > 1 { "pool" } else { "universe" };
    check_beijing(panel, rows, &on_rows(&pool, rows, verdict), field)?;
    let verdicts = grids
        .iter()
        .map(|(name, grid)| (name.clone(), on_rows(grid, rows, verdict)));
    let key = roots.pool.key();
    let mut later = roots
        .conditions
        .iter()
        .chain(&roots.factors)
        .map(|(_, expr)| expr)
        .chain(&roots.formula);
    let held = later.any(|expr| contains(expr, &key));
    Ok((verdicts.collect(), held.then_some((key, pool)).into_iter().collect()))
}

/// SpecError admits_beijing, naming the first day and code, when the pool passes a Beijing code.
fn check_beijing(panel: &Panel, rows: &[usize], pool: &Array2<i8>, field: &str) -> Result<(), SpecError> {
    let exchanges = panel.exchanges();
    let admitted = pool
        .indexed_iter()
        .find(|&((_, col), &v)| v == 1 && exchanges[col] == "BJ");
    let Some(((i, col), _)) = admitted else {
        return Ok(());
    };
    let (code, day) = (&panel.codes()[col], iso(panel.dates()[rows[i]]));
    let message = format!("admits {code} on {day}: the rule book has no Beijing rules; add ~exchange@BJ");
    Err(SpecError::new("admits_beijing", vec![field.into()], message))
}

/// A condition's value as a verdict: 1 passes, 0 fails, -1 no value.
fn verdict(value: f64) -> i8 {
    if value.is_nan() { -1 } else { i8::from(value == 1.0) }
}

/// grid's rows through f, row by row.
fn on_rows<T>(grid: &Grid, rows: &[usize], f: impl Fn(f64) -> T) -> Array2<T> {
    let grid = grid.view();
    Array2::from_shape_fn((rows.len(), grid.ncols()), |(i, col)| f(grid[[rows[i], col]]))
}

fn mask_on(mask: &Matrix<bool>, rows: &[usize]) -> Array2<bool> {
    Array2::from_shape_fn((rows.len(), mask.cols()), |(i, col)| mask.get(rows[i], col))
}
