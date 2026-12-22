//! The targets of one decision row given the holdings at its close (wequant/strategy/choose.py): who to hold, at what
//! weight, and the stand-ins. What the sell rules keep or block (Python's forced and blocked) is not here yet.

use crate::numpy;
use crate::strategy::section::Section;
use crate::strategy::strategy::Strategy;

/// Targets × cap equal to the total leaves about 1e-16 of excess, which is not cash.
const ROUNDING: f64 = 1e-12;

/// One decision row's choice: masks over the panel's columns, and the weights of its targets in column order.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// Shares at the decision day's close.
    pub held: Vec<bool>,
    pub target: Vec<bool>,
    /// Each target's weight of equity before max_weight.
    pub raw_weight: Vec<f64>,
    /// Each target's weight after max_weight.
    pub weight: Vec<f64>,
    /// A target max_weight cut, directly or after taking an excess.
    pub capped: Vec<bool>,
    /// Stands in, best rank first, for a new target that gets no shares.
    pub backup: Vec<bool>,
    /// Held and within hold_rank but left out, as top_n held stocks rank higher.
    pub slots: Vec<bool>,
    /// The weight max_weight left in cash because no target could take it.
    pub cash: f64,
}

/// Decision row i given the codes held at its close: without hold_rank the top_n ranks whatever is held; with it a held
/// stock stays while ranked within hold_rank, the best top_n of them, and new stocks fill the rest by rank.
pub fn choose(strategy: &Strategy, section: &Section, i: usize, held: &[bool]) -> Choice {
    let ranked = section.ranked(i);
    let (targets, slots) = targets(strategy, &ranked, held);
    let target = mask(held.len(), &targets);
    let buffered = strategy.hold_rank.is_some();
    let stand_ins = ranked.iter().filter(|&&col| !target[col] && !(buffered && held[col]));
    let backups: Vec<usize> = stand_ins.take(strategy.backups.count()).copied().collect();
    let raw_weight = weights(strategy, section, i, &target);
    let (weight, cut, cash) = capped(&raw_weight, strategy.max_weight);
    let columns = (0..held.len()).filter(|&col| target[col]);
    let capped: Vec<usize> = columns.zip(cut).filter_map(|(col, cut)| cut.then_some(col)).collect();
    Choice {
        held: held.to_vec(),
        capped: mask(held.len(), &capped),
        backup: mask(held.len(), &backups),
        slots: mask(held.len(), &slots),
        target,
        raw_weight,
        weight,
        cash,
    }
}

/// The columns of the targets, and those held within hold_rank that top_n leaves out, from the scored columns in rank
/// order.
fn targets(strategy: &Strategy, ranked: &[usize], held: &[bool]) -> (Vec<usize>, Vec<usize>) {
    let n = strategy.top_n.as_ref().map_or(ranked.len(), |n| n.count());
    let Some(hold_rank) = &strategy.hold_rank else {
        return (ranked.iter().take(n).copied().collect(), Vec::new());
    };
    let within = ranked.iter().take(hold_rank.count());
    let mut kept: Vec<usize> = within.copied().filter(|&col| held[col]).collect();
    let slots = kept.split_off(n.min(kept.len()));
    let new = ranked.iter().copied().filter(|&col| !held[col]);
    kept.extend(new.take(n - kept.len()));
    (kept, slots)
}

/// Each target's weight in slots of 1/top_n (1/targets without top_n): one slot each, or n slots shared by score or
/// formula; unfilled slots stay in cash.
fn weights(strategy: &Strategy, section: &Section, i: usize, target: &[bool]) -> Vec<f64> {
    let n = target.iter().filter(|&&t| t).count();
    let slot = match &strategy.top_n {
        Some(top_n) => top_n.reciprocal(),
        None => 1.0 / n.max(1) as f64,
    };
    let value = match (strategy.weighting, &section.formula) {
        ("equal", _) => return vec![slot; n],
        ("formula", Some(formula)) => formula.row(i),
        _ => section.score.row(i),
    };
    // every stock's place counts in the order numpy adds in: the others are zeros there
    let shared = value.iter().zip(target).map(|(&v, &t)| if t { v } else { 0.0 });
    let total = numpy::sum(&shared.collect::<Vec<_>>());
    let targets = value.iter().zip(target).filter(|&(_, &t)| t);
    targets
        .map(|(&v, _)| if total > 0.0 { n as f64 * slot * v / total } else { 0.0 })
        .collect()
}

/// The weights with none above cap, which of them were cut, and what stays in cash: each round cuts the weights above
/// cap and shares the excess among the others in proportion to their weight, until none can take it.
fn capped(weight: &[f64], cap: Option<f64>) -> (Vec<f64>, Vec<bool>, f64) {
    let (mut weight, mut cut) = (weight.to_vec(), vec![false; weight.len()]);
    let Some(cap) = cap else {
        return (weight, cut, 0.0);
    };
    let sum =
        |weight: &[f64], of: &[usize], less: f64| numpy::sum(&of.iter().map(|&k| weight[k] - less).collect::<Vec<_>>());
    loop {
        let over: Vec<usize> = (0..weight.len()).filter(|&k| weight[k] > cap).collect();
        if over.is_empty() {
            return (weight, cut, 0.0);
        }
        let excess = sum(&weight, &over, cap);
        for k in over {
            (weight[k], cut[k]) = (cap, true);
        }
        let free: Vec<usize> = (0..weight.len()).filter(|&k| weight[k] > 0.0 && !cut[k]).collect();
        if free.is_empty() {
            return (weight, cut, if excess > ROUNDING { excess } else { 0.0 });
        }
        let total = sum(&weight, &free, 0.0);
        for k in free {
            weight[k] += excess * weight[k] / total;
        }
    }
}

fn mask(n: usize, columns: &[usize]) -> Vec<bool> {
    let mut mask = vec![false; n];
    for &col in columns {
        mask[col] = true;
    }
    mask
}
