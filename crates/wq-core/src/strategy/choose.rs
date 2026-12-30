//! The targets of one decision row given the holdings at its close: who to hold, at what weight, and the stand-ins.

use std::iter::zip;

use crate::numpy;
use crate::strategy::section::Section;
use crate::strategy::strategy::Strategy;

/// Targets × cap equal to the total leaves about 1e-16 of excess, which is not cash.
const ROUNDING: f64 = 1e-12;

/// One decision row's choice: masks over the panel's columns, and the weights of its targets in column order.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// Shares at the decision day's close, but not of a stock a sell rule has marked: its sale is decided already.
    pub held: Vec<bool>,
    pub target: Vec<bool>,
    /// Each target's weight of equity before max_weight; NaN for one kept without a score where scores or a formula
    /// weigh: its holding is left alone.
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
    /// Nothing may be bought: no target is new, nothing stands in, and no holding is added to.
    pub sells_only: bool,
}

impl Choice {
    /// The decision when nothing may be bought: a held target stays at its weight, and every other slot is cash.
    pub fn without_buys(self) -> Choice {
        let kept: Vec<bool> = (0..self.held.len())
            .filter(|&col| self.target[col])
            .map(|col| self.held[col])
            .collect();
        let of_kept = |weights: &[f64]| {
            zip(weights, &kept)
                .filter_map(|(&w, &kept)| kept.then_some(w))
                .collect()
        };
        let held = |mask: &[bool]| zip(mask, &self.held).map(|(&m, &held)| m && held).collect();
        Choice {
            target: held(&self.target),
            raw_weight: of_kept(&self.raw_weight),
            weight: of_kept(&self.weight),
            capped: held(&self.capped),
            backup: vec![false; self.held.len()],
            cash: 0.0,
            sells_only: true,
            ..self
        }
    }
}

/// Decision row i given the codes held at its close: without hold_rank the top_n ranks whatever is held; with it a held
/// stock stays while ranked within hold_rank, the best top_n of them, and new stocks fill the rest by rank.
pub fn choose(strategy: &Strategy, section: &Section, i: usize, held: &[bool]) -> Choice {
    let none = vec![false; held.len()];
    choose_with_rules(strategy, section, i, held, &none, &none)
}

/// [`choose`] under the sell rules. The forced, held stocks that must stay, are targets whatever their rank and take
/// their slots first; top_n leaves the others what is left of it. The blocked become neither targets nor backups.
///
/// Every target takes a slot of 1/top_n, or 1/targets when more than top_n must stay, so the weights never add up to
/// more than 1. A forced stock without a score takes its slot from the others too, whatever weighs them.
pub fn choose_with_rules(
    strategy: &Strategy,
    section: &Section,
    i: usize,
    held: &[bool],
    forced: &[bool],
    blocked: &[bool],
) -> Choice {
    let ranked = section.ranked(i);
    let free: Vec<usize> = ranked
        .iter()
        .copied()
        .filter(|&col| !forced[col] && !blocked[col])
        .collect();
    let within = &ranked[..hold_rank(strategy).min(ranked.len())];
    let kept = |col: &&usize| held[**col] && !forced[**col] && !blocked[**col];
    let mut stay: Vec<usize> = within.iter().filter(kept).copied().collect();
    let must = forced.iter().filter(|&&f| f).count();
    let left = strategy
        .top_n
        .as_ref()
        .map_or(usize::MAX, |n| n.count())
        .saturating_sub(must);
    let slots = stay.split_off(left.min(stay.len()));
    let buffered = strategy.hold_rank.is_some();
    let new = free
        .iter()
        .filter(|&&col| !(buffered && held[col]))
        .take(left - stay.len());
    let mut target = forced.to_vec();
    for &col in stay.iter().chain(new) {
        target[col] = true;
    }
    // a held stock that is no target is sold tomorrow: it may be bought back only when it need not cool down
    let sold = |col: usize| held[col] && (buffered || strategy.sell.cooldown_days != 0);
    let stand_ins = free.iter().filter(|&&col| !target[col] && !sold(col));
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
        sells_only: false,
    }
}

/// How high a held stock must rank to stay for its rank alone; 0 when only top_n decides.
fn hold_rank(strategy: &Strategy) -> usize {
    strategy.hold_rank.as_ref().map_or(0, |rank| rank.count())
}

/// Each target's weight in slots of 1/top_n, or 1/targets without top_n or with more targets than it: one slot each,
/// or the slots of those with a score shared by score or formula, and NaN for one without. Unfilled slots stay in cash.
fn weights(strategy: &Strategy, section: &Section, i: usize, target: &[bool]) -> Vec<f64> {
    let n = target.iter().filter(|&&t| t).count();
    let slot = match &strategy.top_n {
        Some(top_n) if top_n.count() >= n => top_n.reciprocal(),
        _ => 1.0 / n.max(1) as f64,
    };
    let value = match (strategy.weighting, &section.formula) {
        ("equal", _) => return vec![slot; n],
        ("formula", Some(formula)) => formula.row(i),
        _ => section.score.row(i),
    };
    let scored = section.scored.row(i);
    let shares = |col: usize| target[col] && scored[col];
    // every stock's place counts in the order numpy adds in: the others are zeros there
    let shared: Vec<f64> = (0..target.len())
        .map(|col| if shares(col) { value[col] } else { 0.0 })
        .collect();
    let total = numpy::sum(&shared);
    let sharing = (0..target.len()).filter(|&col| shares(col)).count();
    let weight = |col: usize| match (scored[col], total > 0.0) {
        (false, _) => f64::NAN,
        (true, true) => sharing as f64 * slot * value[col] / total,
        (true, false) => 0.0,
    };
    (0..target.len()).filter(|&col| target[col]).map(weight).collect()
}

/// The weights with none above cap, which of them were cut, and what stays in cash: each round cuts the weights above
/// cap and shares the excess among the others in proportion to their weight, until none can take it. A NaN stays one.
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
