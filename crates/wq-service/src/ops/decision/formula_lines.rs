//! The lines shown for a condition written as a formula (S4.1): the variables its output line uses, then its other
//! numbers, each on the bar the condition read.

use std::sync::Arc;

use indexmap::IndexMap;
use wq_core::expr::{Ask, Cells, Expr, ExprError, Input};
use wq_core::formula::{Term, compile_formula};
use wq_core::strategy::compile::{pool_expr, wrap};
use wq_core::strategy::{Condition, Filter, Source, Strategy};

use crate::models::ExprKind;
use crate::ops::expr::kind;
use crate::ops::panel::finite;

/// The most variables of the output line shown, and the most lines in all.
const DIRECT: usize = 8;
const TOTAL: usize = 12;

/// A line with its value for each stock.
pub struct Line {
    pub name: String,
    pub kind: ExprKind,
    /// The output line uses it.
    pub direct: bool,
    values: Vec<f64>,
}

impl Line {
    /// None where the stock has none.
    pub fn value(&self, col: usize) -> Option<f64> {
        finite(self.values[col])
    }
}

/// The lines of a strategy's formula conditions, each with the condition's name and to be computed.
pub struct Asked(Vec<(String, Line, Expr)>);

impl Asked {
    pub fn of(strategy: &Strategy) -> Result<Asked, ExprError> {
        let pool = pool_expr(strategy)?;
        let mut found = Vec::new();
        for condition in conditions(strategy) {
            let lines = condition.expr.source.iter().flat_map(|source| lines(source, &pool));
            found.extend(lines.map(|(line, expr)| (condition.name.clone(), line, expr)));
        }
        Ok(Asked(found))
    }

    pub fn asks<'a>(&'a self, rows: &'a [usize]) -> Vec<Ask<'a>> {
        let ask = |(_, _, expr): &'a (String, Line, Expr)| Ask {
            expr,
            rows,
            verdicts: false,
        };
        self.0.iter().map(ask).collect()
    }

    /// The lines with their values on the one row asked for, by condition.
    pub fn with(self, values: Vec<Arc<Cells>>) -> IndexMap<String, Vec<Line>> {
        let mut found: IndexMap<String, Vec<Line>> = IndexMap::new();
        for ((name, line, _), values) in self.0.into_iter().zip(values) {
            let values = Arc::unwrap_or_clone(values).numbers().row(0).to_vec();
            found.entry(name).or_default().push(Line { values, ..line });
        }
        found
    }
}

/// The strategy's enabled conditions, those of a group too.
fn conditions(strategy: &Strategy) -> impl Iterator<Item = &Condition> {
    let enabled = strategy.filters.iter().filter(|filter| filter.enabled());
    let own = enabled.flat_map(|filter| match filter {
        Filter::Condition(condition) => std::slice::from_ref(condition),
        Filter::Group(group) => &group.conditions,
    });
    own.filter(|condition| condition.enabled)
}

/// The lines shown for a formula: those its output line uses first, then the other numbers in the order they are
/// defined. A line that cannot stand alone, too deep once in its week or month, is left out.
fn lines(source: &Source, pool: &Expr) -> Vec<(Line, Expr)> {
    let Ok(compiled) = compile_formula(&source.text, source.period, None) else {
        unreachable!("a strategy's formula was compiled when it was read");
    };
    let tree = |name: &str| {
        let variable = compiled.variables.iter().find(|variable| variable.name == name)?;
        match &variable.value {
            Term::Tree(tree) => Some(tree),
            _ => None,
        }
    };
    let direct = compiled.direct.iter().filter(|name| tree(name).is_some()).take(DIRECT);
    let direct: Vec<&String> = direct.collect();
    let numbers = compiled.variables.iter().map(|variable| &variable.name).filter(|name| {
        let number = tree(name).is_some_and(|tree| kind(tree.kind()) == ExprKind::Num);
        number && !direct.contains(name)
    });
    let shown = direct.iter().map(|&name| (name, true));
    let shown = shown.chain(numbers.map(|name| (name, false))).take(TOTAL);
    let line = |(name, direct): (&String, bool)| {
        let tree = tree(name)?;
        let line = Line {
            name: name.clone(),
            kind: kind(tree.kind()),
            direct,
            values: Vec::new(),
        };
        Some((line, as_read(tree, source.period, pool).ok()?))
    };
    shown.filter_map(line).collect()
}

/// A line as its condition reads it: ranking within the pool, on the last bar of the formula's period.
fn as_read(tree: &Expr, period: &str, pool: &Expr) -> Result<Expr, ExprError> {
    let tree = wrap(tree, pool)?;
    match period {
        "day" => Ok(tree),
        period => Expr::op(&period.to_uppercase(), vec![Input::Expr(tree)]),
    }
}
