//! Evaluating expressions on a panel (wequant/expr/evaluate.py): each distinct subexpression once, root results
//! cached.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use wq_kernels::KernelError;

use super::apply::{Operand, apply};
use super::cache::{Cache, panel_key};
use super::grid::{Grid, computed, to_matrix};
use super::leaves::Bars;
use super::tree::{Arg, Expr, Node};
use super::vocab::period_of;
use crate::panel::{Panel, PanelError, Period, PeriodView};

/// Why an expression could not be evaluated: a panel matrix that did not load, or arguments an operator refused (a
/// checked tree gives none).
#[derive(Debug)]
pub enum EvalError {
    Panel(PanelError),
    Kernel(KernelError),
}

impl fmt::Display for EvalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EvalError::Panel(error) => error.fmt(f),
            EvalError::Kernel(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for EvalError {}

impl From<PanelError> for EvalError {
    fn from(error: PanelError) -> EvalError {
        EvalError::Panel(error)
    }
}

impl From<KernelError> for EvalError {
    fn from(error: KernelError) -> EvalError {
        EvalError::Kernel(error)
    }
}

/// expr on panel, as evaluate_all evaluates it.
pub fn evaluate<'p>(
    expr: &Expr,
    panel: &'p Panel,
    cache: Option<&Cache>,
    seed: &HashMap<String, Grid<'p>>,
) -> Result<Grid<'p>, EvalError> {
    let mut found = evaluate_all(&[("", expr)], panel, cache, seed)?;
    Ok(found.pop().expect("one expression").1)
}

/// Each named expression's grid on panel, in their order. A subexpression used more than once among them is computed
/// once; a root whose key seed holds is that grid, never computed (seed maps keys to grids of this panel); a root the
/// cache holds for this panel is read from it, and every root computed goes into it.
pub fn evaluate_all<'p>(
    exprs: &[(&str, &Expr)],
    panel: &'p Panel,
    cache: Option<&Cache>,
    seed: &HashMap<String, Grid<'p>>,
) -> Result<Vec<(String, Grid<'p>)>, EvalError> {
    let cache = cache.map(|cache| (cache, panel_key(panel)));
    evaluate_on(exprs, Bars::Panel(panel), cache, seed)
}

/// Each named expression's (P, N) grid on a panel's ended weeks or months, one row a bar, in their order: what WEEK or
/// MONTH of it reads before its values are placed back on the days.
pub fn evaluate_periods<'a>(
    exprs: &[(&str, &Expr)],
    bars: &'a PeriodView<'_, '_>,
) -> Result<Vec<(String, Grid<'a>)>, EvalError> {
    evaluate_on(exprs, Bars::Period(bars), None, &HashMap::new())
}

/// evaluate_all with the leaves read from bars, and the cache with the panel's name in it.
fn evaluate_on<'a>(
    exprs: &[(&str, &Expr)],
    bars: Bars<'a, '_, '_>,
    cache: Option<(&Cache, String)>,
    seed: &HashMap<String, Grid<'a>>,
) -> Result<Vec<(String, Grid<'a>)>, EvalError> {
    let mut keys = Keys::default();
    let mut roots: Vec<(String, &Expr)> = Vec::new();
    for &(_, expr) in exprs {
        let key = keys.of(expr);
        if !roots.iter().any(|(seen, _)| *seen == key) {
            roots.push((key, expr));
        }
    }
    let mut memo: HashMap<String, Grid<'a>> = seed.clone();
    if let Some((cache, ident)) = &cache {
        for (key, _) in &roots {
            if !memo.contains_key(key)
                && let Some(grid) = cache.get(&format!("{ident} {key}"))
            {
                memo.insert(key.clone(), Grid::Computed(grid));
            }
        }
    }
    let todo: Vec<&(String, &Expr)> = roots.iter().filter(|(key, _)| !memo.contains_key(key)).collect();
    let mut keep = repeated(todo.iter().map(|(_, expr)| *expr), &mut keys);
    keep.extend(todo.iter().map(|(key, _)| key.clone()));
    let mut run = Run { bars, memo, keep, keys };
    for (key, expr) in todo {
        run.value(expr)?;
        if let Some((cache, ident)) = &cache {
            cache.put(&format!("{ident} {key}"), run.memo[key].shared());
        }
    }
    let mut found = Vec::with_capacity(exprs.len());
    for &(name, expr) in exprs {
        let key = run.keys.of(expr);
        found.push((name.to_string(), run.memo[&key].clone()));
    }
    Ok(found)
}

/// Keys of the nodes that occur more than once among the trees of roots; a repeated node's subtree counts once.
fn repeated<'e>(roots: impl Iterator<Item = &'e Expr>, keys: &mut Keys) -> HashSet<String> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut stack: Vec<&Expr> = roots.collect();
    while let Some(node) = stack.pop() {
        let count = counts.entry(keys.of(node)).or_default();
        *count += 1;
        if *count == 1
            && let Node::Op { args, .. } = node.node()
        {
            stack.extend(args.iter().filter_map(|arg| match arg {
                Arg::Expr(child) => Some(child),
                _ => None,
            }));
        }
    }
    counts.into_iter().filter(|&(_, n)| n > 1).map(|(key, _)| key).collect()
}

/// Each node's key, computed once (a key is its subtree's canonical form, so it costs as much as the subtree).
#[derive(Default)]
struct Keys(HashMap<*const Node, String>);

impl Keys {
    fn of(&mut self, expr: &Expr) -> String {
        self.0
            .entry(expr.node() as *const Node)
            .or_insert_with(|| expr.key())
            .clone()
    }
}

/// One evaluation: where leaves are read, the grids kept, and which to keep.
struct Run<'a, 'p, 's> {
    bars: Bars<'a, 'p, 's>,
    memo: HashMap<String, Grid<'a>>,
    keep: HashSet<String>,
    keys: Keys,
}

impl<'a> Run<'a, '_, '_> {
    /// expr's grid, kept in memo when its key is in keep.
    fn value(&mut self, expr: &Expr) -> Result<Grid<'a>, EvalError> {
        let key = self.keys.of(expr);
        if let Some(grid) = self.memo.get(&key) {
            return Ok(grid.clone());
        }
        let grid = match expr.node() {
            Node::Field { name, .. } => self.bars.field(name)?,
            Node::Codes(codes) => self.bars.codes(codes)?,
            Node::Op { name, args, .. } => match period_of(name) {
                Some(period) => self.period(period, args)?,
                None => {
                    let operands = args
                        .iter()
                        .map(|arg| self.operand(arg))
                        .collect::<Result<Vec<_>, _>>()?;
                    Grid::Computed(Arc::new(apply(name, &operands)?))
                }
            },
        };
        if self.keep.contains(&key) {
            self.memo.insert(key, grid.clone());
        }
        Ok(grid)
    }

    /// An argument evaluated: a grid for an expression, NaN for None, a number as it is.
    fn operand(&mut self, arg: &Arg) -> Result<Operand<'a>, EvalError> {
        Ok(match arg {
            Arg::Expr(expr) => Operand::Grid(self.value(expr)?),
            Arg::Float(x) => Operand::Float(*x),
            Arg::Int(n) => Operand::Int(*n),
            Arg::Empty => Operand::Float(f64::NAN),
        })
    }

    /// A WEEK or MONTH: its argument evaluated on the panel's weekly or monthly bars, placed back on the days.
    fn period(&mut self, period: &str, args: &[Arg]) -> Result<Grid<'a>, EvalError> {
        let Bars::Panel(panel) = self.bars else {
            unreachable!("a checked tree nests no period inside another")
        };
        let Arg::Expr(inner) = &args[0] else {
            unreachable!("a period's argument is a series")
        };
        let view = panel.periods(if period == "week" { Period::Week } else { Period::Month });
        let mut run = Run {
            bars: Bars::Period(&view),
            memo: HashMap::new(),
            keep: HashSet::new(),
            keys: Keys::default(),
        };
        run.keep = repeated(std::iter::once(inner), &mut run.keys);
        let values = to_matrix(run.value(inner)?.view());
        Ok(computed(view.to_days(&values)?))
    }
}
