//! What a run's uses of anomalous data come to (wequant/backtest/anomalies.py, anomaly_params).

use std::collections::{BTreeMap, HashSet};

use crate::record::Use;

/// How much anomalous data a run used. A cell is a stock's day with a kind of anomaly.
#[derive(Clone, Debug, PartialEq)]
pub struct Used<'u> {
    pub codes: usize,
    pub cells: usize,
    /// The cells of each level and of each kind that was used.
    pub levels: BTreeMap<&'u str, usize>,
    pub kinds: BTreeMap<&'u str, usize>,
    /// Decisions whose signals read one.
    pub decisions: usize,
    /// Orders on one.
    pub fills: usize,
    /// The largest share of the equity held on one, and the first day of it; None when none was held.
    pub largest: Option<(f64, usize)>,
    /// Uses of an excluded level: what leaving out a day cannot take back.
    pub unavoidable: usize,
}

/// What uses come to in a run that leaves out the days of the excluded levels.
pub fn used<'u>(uses: &'u [Use], excluded: &[&str]) -> Used<'u> {
    let of = |channel: &'static str| uses.iter().filter(move |used| &*used.channel == channel);
    let cells: HashSet<_> = uses
        .iter()
        .map(|u| (u.col, u.anomaly_date, &*u.kind, &*u.level))
        .collect();
    let shares = of("valuation").filter_map(|used| Some((used.share?, used.row)));
    Used {
        codes: uses.iter().map(|used| used.col).collect::<HashSet<_>>().len(),
        cells: cells.len(),
        levels: counted(cells.iter().map(|&(.., level)| level)),
        kinds: counted(cells.iter().map(|&(.., kind, _)| kind)),
        decisions: of("signal")
            .map(|used| (used.row, used.col))
            .collect::<HashSet<_>>()
            .len(),
        fills: of("fill").count(),
        largest: shares.max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1))),
        unavoidable: uses.iter().filter(|used| excluded.contains(&&*used.level)).count(),
    }
}

/// How often each name comes.
pub fn counted<'n>(names: impl Iterator<Item = &'n str>) -> BTreeMap<&'n str, usize> {
    let mut counts = BTreeMap::new();
    for name in names {
        *counts.entry(name).or_default() += 1;
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a_use(row: usize, channel: &str, kind: &str, level: &str, share: Option<f64>) -> Use {
        Use {
            row,
            col: 0,
            channel: channel.into(),
            anomaly_date: 100,
            kind: kind.into(),
            class: "price".into(),
            level: level.into(),
            root: None,
            full_history: None,
            decision: None,
            order_status: None,
            seq: 0,
            value: None,
            share,
        }
    }

    /// Of two days with the same share the earlier one is told, in whichever order they come.
    #[test]
    fn the_largest_holding_is_of_its_first_day() {
        let held = |row, share| a_use(row, "valuation", "stale_volume", "error", Some(share));
        let uses = [held(3, 0.5), held(1, 0.25), held(2, 0.5)];
        assert_eq!(used(&uses, &[]).largest, Some((0.5, 2)));
        assert_eq!(
            used(&[a_use(1, "fill", "stale_volume", "error", None)], &[]).largest,
            None
        );
    }

    /// Seen twice, by two channels or on two days, a cell counts once; each use of an excluded level counts.
    #[test]
    fn a_cell_counts_once_and_every_use_of_an_excluded_level() {
        let uses = [
            a_use(1, "signal", "stale_volume", "error", None),
            a_use(2, "signal", "stale_volume", "error", None),
            a_use(2, "fill", "stale_volume", "error", None),
            a_use(2, "signal", "amount_carried", "notice", None),
        ];
        let found = used(&uses, &["error"]);
        assert_eq!((found.codes, found.cells, found.decisions, found.fills), (1, 2, 2, 1));
        assert_eq!(found.levels, BTreeMap::from([("error", 1), ("notice", 1)]));
        assert_eq!(
            found.kinds,
            BTreeMap::from([("amount_carried", 1), ("stale_volume", 1)])
        );
        assert_eq!(found.unavoidable, 3);
    }
}
