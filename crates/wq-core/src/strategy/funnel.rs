//! The funnel (wequant/strategy/frames.py's levels, funnel and rejects): how many stocks each of its levels leaves on a
//! decision row, and which stocks each turns away. A stock is its column on the panel, a day its row.

use std::iter::zip;

use wq_kernels::ndarray::Array2;

use crate::strategy::choose::Choice;
use crate::strategy::section::Section;
use crate::strategy::strategy::{Step, Strategy};

/// A section's verdicts by what they judge.
pub(super) struct Verdicts<'a> {
    pub universe: &'a Array2<i8>,
    /// Each pool item's.
    pub pool: &'a [(String, Array2<i8>)],
    /// Each enabled step's, a group after its members.
    pub own: Vec<(Step<'a>, &'a Array2<i8>)>,
}

impl<'a> Verdicts<'a> {
    pub fn of(strategy: &'a Strategy, section: &'a Section) -> Verdicts<'a> {
        let steps = strategy.steps();
        let (family, own) = section.steps.split_at(section.steps.len() - steps.len());
        Verdicts {
            universe: &family[0].1,
            pool: &family[1..],
            own: zip(steps, own.iter().map(|(_, verdict)| verdict)).collect(),
        }
    }
}

/// One step of the funnel on one decision row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunnelRow<'a> {
    pub row: usize,
    /// listed, bar, universe, a pool item, a condition or group, scored, targets or backups.
    pub step: &'a str,
    /// A pool item's alone within the universe, a condition's or group's alone within the pool, else as left.
    pub passed: usize,
    /// Left along the chain; None for a condition inside a group.
    pub left: Option<usize>,
}

/// Each decision row's steps in order, given its choice.
pub fn funnel<'a>(strategy: &'a Strategy, section: &'a Section, choices: &[Choice]) -> Vec<FunnelRow<'a>> {
    let verdicts = Verdicts::of(strategy, section);
    let days = choices.iter().enumerate();
    days.flat_map(|(i, choice)| day(&verdicts, section, i, choice))
        .collect()
}

fn day<'a>(verdicts: &Verdicts<'a>, section: &Section, i: usize, choice: &Choice) -> Vec<FunnelRow<'a>> {
    let mut rows = Vec::new();
    let mut add = |step: &'a str, passed: &[bool], left: Option<&[bool]>| {
        let (row, passed, left) = (section.rows[i], count(passed), left.map(count));
        rows.push(FunnelRow {
            row,
            step,
            passed,
            left,
        });
    };
    let passing = |within: &[bool], verdict: &Array2<i8>| -> Vec<bool> {
        zip(within, verdict.row(i)).map(|(&w, &v)| w && v == 1).collect()
    };
    let listed = section.listed.row(i).to_vec();
    let bar = both(&listed, &section.traded.row(i).to_vec());
    let universe = passing(&bar, verdicts.universe);
    for (step, left) in [("listed", &listed), ("bar", &bar), ("universe", &universe)] {
        add(step, left, Some(left));
    }
    let mut left = universe.clone();
    for (item, verdict) in verdicts.pool {
        let passed = passing(&universe, verdict);
        left = both(&left, &passed);
        add(item, &passed, Some(&left));
    }
    let pool = left.clone();
    for (step, verdict) in &verdicts.own {
        let passed = passing(&pool, verdict);
        if step.chain {
            left = both(&left, &passed);
        }
        add(step.name, &passed, step.chain.then_some(&left));
    }
    let scored = section.scored.row(i).to_vec();
    for (step, left) in [
        ("scored", &scored),
        ("targets", &choice.target),
        ("backups", &choice.backup),
    ] {
        add(step, left, Some(left));
    }
    rows
}

fn count(mask: &[bool]) -> usize {
    mask.iter().filter(|&&m| m).count()
}

fn both(a: &[bool], b: &[bool]) -> Vec<bool> {
    zip(a, b).map(|(&a, &b)| a && b).collect()
}

/// A level of the funnel's chain.
struct Level<'a> {
    step: &'a str,
    kind: &'static str,
    passes: Passes<'a>,
}

/// Who passes a level.
enum Passes<'a> {
    Mask(&'a Array2<bool>),
    Verdict(&'a Array2<i8>),
}

impl Level<'_> {
    fn passes(&self, cell: (usize, usize)) -> bool {
        match self.passes {
            Passes::Mask(mask) => mask[cell],
            Passes::Verdict(verdict) => verdict[cell] == 1,
        }
    }
}

/// The chain levels in funnel order: listed, bar, universe, each pool item, each chain step, scored.
fn levels<'a>(strategy: &'a Strategy, section: &'a Section) -> Vec<Level<'a>> {
    let verdicts = Verdicts::of(strategy, section);
    let mask = |step, mask| Level {
        step,
        kind: step,
        passes: Passes::Mask(mask),
    };
    let verdict = |step, kind, verdict| Level {
        step,
        kind,
        passes: Passes::Verdict(verdict),
    };
    let mut levels = vec![
        mask("listed", &section.listed),
        mask("bar", &section.traded),
        verdict("universe", "universe", verdicts.universe),
    ];
    levels.extend(verdicts.pool.iter().map(|(item, passes)| verdict(item, "pool", passes)));
    let chain = verdicts.own.into_iter().filter(|(step, _)| step.chain);
    levels.extend(chain.map(|(step, passes)| {
        let kind = if step.expr.is_some() { "condition" } else { "group" };
        verdict(step.name, kind, passes)
    }));
    levels.push(mask("scored", &section.scored));
    levels
}

/// A listed stock without a score, at the first chain level it fails.
#[derive(Clone, Debug, PartialEq)]
pub struct Reject<'a> {
    pub col: usize,
    pub step: &'a str,
    /// bar, universe, pool, condition, group or scored.
    pub kind: &'static str,
    /// Its verdict there: Some(false), or None without a value.
    pub passed: Option<bool>,
    /// The value side of a simple comparison, when finite.
    pub value: Option<f64>,
    /// At scored: the first factor without a finite value, else "formula".
    pub missing: Option<&'a str>,
}

/// Decision row i's rejects, by column.
pub fn rejects<'a>(strategy: &'a Strategy, section: &'a Section, i: usize) -> Vec<Reject<'a>> {
    let levels = levels(strategy, section);
    let failed = |col| levels.iter().position(|level| !level.passes((i, col)));
    let stocks = (0..section.listed.ncols()).filter_map(|col| Some((col, failed(col)?)));
    stocks
        .filter(|&(_, at)| at > 0) // a stock not listed is no reject
        .map(|(col, at)| reject(section, &levels[at], (i, col)))
        .collect()
}

fn reject<'a>(section: &'a Section, level: &Level<'a>, cell: (usize, usize)) -> Reject<'a> {
    let missing = (level.kind == "scored").then(|| missing(section, cell));
    let known = match level.passes {
        Passes::Verdict(verdict) => verdict[cell] >= 0,
        // a formula's value of 0 or less is one; a factor or formula without a value has none
        Passes::Mask(_) if level.kind == "scored" => {
            missing == Some("formula") && section.formula.as_ref().is_some_and(|f| f[cell].is_finite())
        }
        Passes::Mask(_) => true,
    };
    let side = section.values.iter().find(|(name, _)| name == level.step);
    Reject {
        col: cell.1,
        step: level.step,
        kind: level.kind,
        passed: known.then_some(false),
        value: side.map(|(_, value)| value[cell]).filter(|v| v.is_finite()),
        missing,
    }
}

/// The first enabled factor without a finite value at a cell, else "formula".
pub(super) fn missing(section: &Section, cell: (usize, usize)) -> &str {
    let mut factors = section.factors.iter();
    let without = factors.find(|(_, value)| !value[cell].is_finite());
    without.map_or("formula", |(name, _)| name)
}
