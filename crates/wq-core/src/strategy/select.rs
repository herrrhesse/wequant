//! A strategy's cross-section on a panel (wequant/strategy/select.py): its roots evaluated over the panel's whole
//! history, kept on the decision rows.

use std::fmt;
use std::sync::Arc;

use wq_kernels::ndarray::Array2;
use wq_store::Matrix;
use wq_store::date::iso;

use crate::expr::{Ask, Cache, Cells, EvalError, Expr, ExprError, GoOn, evaluate_market};
use crate::panel::{Panel, PanelError};
use crate::strategy::compile::{Roots, comparison};
use crate::strategy::errors::SpecError;
use crate::strategy::section::{Evaluated, Section, section_by};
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

/// What to compute a cross-section with.
#[derive(Clone, Copy)]
pub struct Way<'a> {
    pub cache: Option<&'a Cache>,
    pub go_on: GoOn<'a>,
}

/// The strategy's Section on some rows of a panel of every stock, and more expressions' values, all in one pass over
/// the data. shown keeps each simple comparison's value side too. SpecError not_a_trading_day when the panel does not
/// start at the strategy's anchor, admits_beijing when the pool admits a Beijing code on one of the rows.
pub fn select(
    strategy: &Strategy,
    panel: &Panel,
    rows: &[usize],
    shown: bool,
    more: &[Ask],
    way: Way,
) -> Result<(Section, Vec<Arc<Cells>>), SelectError> {
    let plan = Plan::of(strategy, panel, shown)?;
    let mut asks = plan.asks(rows);
    asks.extend(more);
    let mut found = evaluate_market(&asks, panel, way.cache, way.go_on)?.into_iter();
    let section = plan.section(panel, rows, &mut found)?;
    Ok((section, found.collect()))
}

/// What a strategy's Section is made from, to be evaluated along with other expressions.
pub struct Plan<'s> {
    strategy: &'s Strategy,
    roots: Roots,
    /// The value side of each simple comparison, where it is shown.
    sides: Vec<(String, Expr)>,
}

impl<'s> Plan<'s> {
    pub fn of(strategy: &'s Strategy, panel: &Panel, shown: bool) -> Result<Plan<'s>, SelectError> {
        check_anchor(strategy, panel)?;
        let roots = Roots::of(strategy)?;
        let compared = roots.conditions.iter().filter(|_| shown);
        let sides = compared.filter_map(|(name, expr)| Some((name.clone(), comparison(expr)?.side)));
        Ok(Plan {
            sides: sides.collect(),
            strategy,
            roots,
        })
    }

    fn verdicts(&self) -> impl Iterator<Item = &(String, Expr)> {
        self.roots.family.iter().chain(&self.roots.conditions)
    }

    /// What to evaluate for the decisions of rows, in the order section takes the values.
    pub fn asks<'e>(&'e self, rows: &'e [usize]) -> Vec<Ask<'e>> {
        let ask = |expr, verdicts| Ask { expr, rows, verdicts };
        let mut asks: Vec<Ask> = vec![ask(&self.roots.pool, true)];
        asks.extend(self.verdicts().map(|(_, expr)| ask(expr, true)));
        asks.extend(self.roots.factors.iter().map(|(_, expr)| ask(expr, false)));
        asks.extend(self.sides.iter().map(|(_, side)| ask(side, false)));
        asks.extend(self.roots.formula.iter().map(|formula| ask(formula, false)));
        asks
    }

    /// The Section on rows, from the values of its asks, which come first in found.
    pub fn section(
        &self,
        panel: &Panel,
        rows: &[usize],
        found: &mut impl Iterator<Item = Arc<Cells>>,
    ) -> Result<Section, SelectError> {
        let (section, factors) = self.ranked(panel, rows, found)?;
        let names = self.roots.factors.iter().map(|(name, _)| name.clone());
        let values = factors.into_iter().map(|value| Arc::unwrap_or_clone(value).numbers());
        Ok(Section {
            factors: names.zip(values).collect(),
            ..section
        })
    }

    /// The Section without its factors, and their values: they are large, and only what is told of a decision reads
    /// them.
    pub fn ranked(
        &self,
        panel: &Panel,
        rows: &[usize],
        found: &mut impl Iterator<Item = Arc<Cells>>,
    ) -> Result<(Section, Vec<Arc<Cells>>), SelectError> {
        let mut next = || found.next().expect("a value of each ask");
        let pool = Arc::unwrap_or_clone(next()).verdicts();
        let family = self.roots.family.len() > 1;
        check_beijing(panel, rows, &pool, if family { "pool" } else { "universe" })?;
        let first = rows.iter().min().copied().unwrap_or(0);
        let after = rows.iter().max().map_or(first, |last| last + 1);
        let near = panel.days(first..after)?; // enough: masks do not look back
        let named = |(name, _): &(String, Expr)| name.clone();
        let verdicts = self
            .verdicts()
            .map(|root| (named(root), Arc::unwrap_or_clone(next()).verdicts()))
            .collect();
        let factors: Vec<Arc<Cells>> = self.roots.factors.iter().map(|_| next()).collect();
        let evaluated = Evaluated {
            rows: rows.to_vec(),
            verdicts,
            factors: Vec::new(),
            values: (self.sides.iter())
                .map(|side| (named(side), Arc::unwrap_or_clone(next()).numbers()))
                .collect(),
            formula: (self.roots.formula.is_some()).then(|| Arc::unwrap_or_clone(next()).numbers()),
            listed: on_rows(near.listed()?, rows, first),
            traded: on_rows(near.traded()?, rows, first),
        };
        let values: Vec<_> = factors.iter().map(|value| value.as_numbers()).collect();
        Ok((section_by(self.strategy, evaluated, &values), factors))
    }
}

/// A strategy with an anchor counts its days from it, so its panel starts there.
fn check_anchor(strategy: &Strategy, panel: &Panel) -> Result<(), SpecError> {
    let first = panel.dates()[0];
    match strategy.anchor {
        Some(anchor) if anchor.0 != first => {
            let message = format!(
                "the strategy counts from {}, the panel from {}",
                anchor.iso(),
                iso(first)
            );
            Err(SpecError::new("not_a_trading_day", vec!["anchor".into()], message))
        }
        _ => Ok(()),
    }
}

/// mask, a panel's that starts at row first, on some rows.
fn on_rows(mask: &Matrix<bool>, rows: &[usize], first: usize) -> Array2<bool> {
    Array2::from_shape_fn((rows.len(), mask.cols()), |(i, col)| mask.get(rows[i] - first, col))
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
