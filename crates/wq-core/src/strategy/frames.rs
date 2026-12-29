//! Decisions as tables (wequant/strategy/frames.py): the picks, every considered or held stock's verdicts and action.
//! A stock is its column on the panel, a day its row; rows and fields come in the order of Python's frames. The tables
//! read the choice as it is, so one the sell rules made needs nothing more of them.

use wq_kernels::ndarray::Array2;

use crate::strategy::choose::Choice;
use crate::strategy::form::Int;
use crate::strategy::funnel::{Verdicts, missing};
use crate::strategy::section::Section;
use crate::strategy::strategy::Strategy;

/// A target or backup of a decision row.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub row: usize,
    pub col: usize,
    /// target or backup.
    pub role: &'static str,
    /// 0 without a score.
    pub rank: u32,
    /// NaN without one.
    pub score: f64,
    /// None for a backup and for a target without a weight.
    pub weight: Option<f64>,
    pub raw_weight: Option<f64>,
    pub capped: bool,
}

/// Each decision row's targets by rank, then its backups by rank.
pub fn picks(section: &Section, choices: &[Choice]) -> Vec<Pick> {
    let mut picks = Vec::new();
    for (i, choice) in choices.iter().enumerate() {
        let (weight, raw_weight) = (
            on_targets(choice, &choice.weight),
            on_targets(choice, &choice.raw_weight),
        );
        let chosen = (0..choice.target.len()).filter(|&col| choice.target[col] || choice.backup[col]);
        let mut chosen: Vec<usize> = chosen.collect();
        chosen.sort_by_key(|&col| (!choice.target[col], section.rank[(i, col)]));
        picks.extend(chosen.into_iter().map(|col| Pick {
            row: section.rows[i],
            col,
            role: if choice.target[col] { "target" } else { "backup" },
            rank: section.rank[(i, col)],
            score: section.score[(i, col)],
            weight: weight[col],
            raw_weight: raw_weight[col],
            capped: choice.capped[col],
        }));
    }
    picks
}

/// Each decision row's universe stocks and held stocks, by column.
#[derive(Clone, Debug)]
pub struct Detail<'a> {
    /// Each row's (day, stock).
    pub cells: Vec<(usize, usize)>,
    /// Of "universe", each pool item and each enabled step: None without a value.
    pub verdicts: Vec<(&'a str, Vec<Option<bool>>)>,
    pub scored: Vec<bool>,
    pub rank: Vec<Option<u32>>,
    pub held: Vec<bool>,
    /// buy, keep, sell, wait or none.
    pub action: Vec<&'static str>,
    /// Why each sell.
    pub sell: Vec<Option<SellReason<'a>>>,
}

/// Why a held stock is no target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SellReason<'a> {
    /// universe, filter, no_score, rank or slots.
    pub kind: &'static str,
    /// The first pool item, chain step or factor (or "formula") it fails; None when only the universe is.
    pub step: Option<&'a str>,
    /// For rank and slots, its rank and the limit it is beyond.
    pub rank: Option<u32>,
    pub limit: Option<&'a Int>,
}

/// The Detail of the decision rows, given each one's choice.
pub fn detail<'a>(strategy: &'a Strategy, section: &'a Section, choices: &[Choice]) -> Detail<'a> {
    let universe = Verdicts::of(strategy, section).universe;
    detail_of(strategy, section, choices, |i, col| {
        universe[(i, col)] == 1 || choices[i].held[col]
    })
}

/// The Detail's rows of the stocks held, targets or backups: a run's record keeps these.
pub fn decided<'a>(strategy: &'a Strategy, section: &'a Section, choices: &[Choice]) -> Detail<'a> {
    detail_of(strategy, section, choices, |i, col| {
        let choice = &choices[i];
        choice.held[col] || choice.target[col] || choice.backup[col]
    })
}

fn detail_of<'a>(
    strategy: &'a Strategy,
    section: &'a Section,
    choices: &[Choice],
    considered: impl Fn(usize, usize) -> bool,
) -> Detail<'a> {
    let verdicts = Verdicts::of(strategy, section);
    let all = (0..choices.len()).flat_map(|i| (0..choices[i].held.len()).map(move |col| (i, col)));
    let cells: Vec<(usize, usize)> = all.filter(|&(i, col)| considered(i, col)).collect();
    let action = |&(i, col): &(usize, usize)| action(&choices[i], section.traded[(i, col)], col);
    let sell = |cell: &(usize, usize)| {
        let slots = choices[cell.0].slots[cell.1];
        (action(cell) == "sell").then(|| sell_reason(strategy, section, &verdicts, *cell, slots))
    };
    let verdict = |(name, grid): &'a (String, Array2<i8>)| {
        let known = cells.iter().map(|&cell| known(grid[cell]));
        (name.as_str(), known.collect())
    };
    Detail {
        verdicts: section.steps.iter().map(verdict).collect(),
        scored: cells.iter().map(|&cell| section.scored[cell]).collect(),
        rank: cells
            .iter()
            .map(|&cell| Some(section.rank[cell]).filter(|&rank| rank > 0))
            .collect(),
        held: cells.iter().map(|&(i, col)| choices[i].held[col]).collect(),
        action: cells.iter().map(action).collect(),
        sell: cells.iter().map(sell).collect(),
        cells: cells.iter().map(|&(i, col)| (section.rows[i], col)).collect(),
    }
}

/// A target is kept or bought; a held stock that is none is sold, or waits without a bar.
fn action(choice: &Choice, traded: bool, col: usize) -> &'static str {
    match (choice.target[col], choice.held[col]) {
        (true, true) => "keep",
        (true, false) => "buy",
        (false, true) if traded => "sell",
        (false, true) => "wait",
        (false, false) => "none",
    }
}

/// The first reason that applies to a sold cell: universe (and which pool item), filter, no_score, rank or slots.
fn sell_reason<'a>(
    strategy: &'a Strategy,
    section: &'a Section,
    verdicts: &Verdicts<'a>,
    cell: (usize, usize),
    slots: bool,
) -> SellReason<'a> {
    let fails = |verdict: &Array2<i8>| verdict[cell] != 1;
    let failed = |kind, step| SellReason {
        kind,
        step,
        rank: None,
        limit: None,
    };
    let item = verdicts.pool.iter().find(|(_, verdict)| fails(verdict));
    if item.is_some() || fails(verdicts.universe) {
        return failed("universe", item.map(|(name, _)| name.as_str()));
    }
    let mut chain = verdicts.own.iter().filter(|(step, _)| step.chain);
    if let Some((step, _)) = chain.find(|(_, verdict)| fails(verdict)) {
        return failed("filter", Some(step.name));
    }
    if !section.scored[cell] {
        return failed("no_score", Some(missing(section, cell)));
    }
    let (kind, limit) = if slots {
        ("slots", strategy.top_n.as_ref())
    } else {
        ("rank", strategy.hold_rank.as_ref().or(strategy.top_n.as_ref()))
    };
    SellReason {
        kind,
        step: None,
        rank: Some(section.rank[cell]),
        limit,
    }
}

/// values, one per target in column order, by column: None off the targets and for NaN.
fn on_targets(choice: &Choice, values: &[f64]) -> Vec<Option<f64>> {
    let mut values = values.iter();
    let targets = choice.target.iter();
    targets
        .map(|&target| if target { values.next() } else { None })
        .map(|value| value.copied().filter(|v| !v.is_nan()))
        .collect()
}

/// A verdict as passed or not; None without a value.
fn known(verdict: i8) -> Option<bool> {
    (verdict >= 0).then_some(verdict == 1)
}
