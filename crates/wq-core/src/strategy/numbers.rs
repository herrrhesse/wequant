//! The numbers in a strategy's expressions that can be tried with other values.

use super::errors::Key;
use super::form::Source;
use super::strategy::Strategy;
use crate::expr::{Arg, Expr};
use crate::formula::{
    CompileError, MARKET, Written, compile_formula, format_formula, numbers, with_number, written_numbers,
};

/// A number of an expression in use.
#[derive(Clone, Debug, PartialEq)]
pub struct Number {
    /// Where the strategy's form has it: in a formula "text" and which of its numbers, from 0; else its place in the
    /// tree.
    pub at: Vec<Key>,
    pub written: Written,
    /// Only a whole number can stand there, such as a count of days.
    pub is_whole: bool,
    /// Part of what the form means by its metric, such as the 1 of a gain: not what a user chose.
    pub is_fixed: bool,
}

impl Strategy {
    /// The numbers of its expressions in use, in their order.
    pub fn numbers(&self) -> Vec<Number> {
        let market = self
            .market()
            .map(|market| (&market.expr, vec!["market".into(), "expr".into()]));
        let stocks = self.formulas().into_iter().map(|(formula, at)| (formula, at, None));
        let all = stocks.chain(market.map(|(formula, at)| (formula, at, Some(MARKET))));
        all.flat_map(|(formula, at, role)| match &formula.source {
            Some(source) => of_text(source, role, &at),
            None => of_tree(&formula.expr, &at),
        })
        .collect()
    }
}

/// role: what the formula is compiled as.
fn of_text(source: &Source, role: Option<&str>, at: &[Key]) -> Vec<Number> {
    let number = |(k, written): (usize, Written)| Number {
        at: [at, &["text".into(), Key::Index(k)]].concat(),
        is_whole: written.value.fract() == 0.0 && takes_no_fraction(source, k, written.value, role),
        is_fixed: false,
        written,
    };
    let found = numbers(&source.text).expect("a strategy's formula reads");
    found.into_iter().enumerate().map(number).collect()
}

/// Whether the formula does not compile with a fraction for its k-th number, which may be a count of days that a
/// variable takes to where it is used.
fn takes_no_fraction(source: &Source, k: usize, value: f64, role: Option<&str>) -> bool {
    let text = with_number(&source.text, k, value + 0.5).expect("it reads");
    let code = match compile_formula(&text, source.period, role) {
        Ok(_) => return false,
        Err(CompileError::Formula(error)) => error.code,
        Err(CompileError::Expr(error)) => error.code,
    };
    code == "needs_integer"
}

fn of_tree(expr: &Expr, at: &[Key]) -> Vec<Number> {
    let text = format_formula(expr).map(|(text, _)| text).unwrap_or_default();
    let shown = numbers(&text).expect("a written formula reads");
    let found = written_numbers(expr).into_iter().zip(shown);
    let number = |((places, arg), written): ((Vec<usize>, &Arg), Written)| Number {
        at: at
            .iter()
            .cloned()
            .chain(places.iter().map(|&k| Key::Index(k + 1)))
            .collect(),
        is_whole: matches!(arg, Arg::Int(_)),
        is_fixed: is_fixed(expr, &places, written.value),
        written,
    };
    found.map(number).collect()
}

/// Whether the number at places of a tree is one the strategy page's form writes into every such metric: a gain or a
/// distance is a ratio less 1, volatility is of gains over 1 day, and a rank from the top is of the metric times -1.
fn is_fixed(expr: &Expr, places: &[usize], value: f64) -> bool {
    let mut around = Vec::new();
    let mut inner = expr;
    for &k in places {
        around.push((inner.op_name().unwrap_or_default(), k));
        if let Arg::Expr(next) = &inner.args()[k] {
            inner = next;
        }
    }
    let is_ratio = |expr: &Expr| matches!(&expr.args()[0], Arg::Expr(of) if of.op_name() == Some("DIV"));
    match around.as_slice() {
        [.., ("SUB", 1)] => value == 1.0 && is_ratio(inner),
        [.., ("CS_RANK", 0), ("MUL", 1)] => value == -1.0,
        [.., ("STD", 0), ("SUB", 0), ("DIV", 1), ("REF", 1)] => value == 1.0,
        _ => false,
    }
}
