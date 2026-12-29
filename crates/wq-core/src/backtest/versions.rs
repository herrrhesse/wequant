//! Which algorithms a run was computed with. A number always means the same algorithm, whichever program ran it.

use wq_store::issue_kinds::ANOMALY_VERSION;

use crate::account::execution::EXECUTION_VERSION;
use crate::analytics::METRICS_VERSION;
use crate::expr::vocab::EXPR_VERSION;
use crate::strategy::{STRATEGY_VERSION, Sell, Strategy};

/// The engine of a strategy without sell rules, and how it makes orders of decisions.
pub const REBALANCE: &str = "rebalance";
pub const REBALANCE_VERSION: i64 = 1;
/// The same with a band: 2 sizes a holding's order by today's price for all of it, 1 for what is off the goal at
/// yesterday's (Python's). Only Python ran 1, so no run needs to be told outdated for it.
pub const BAND_VERSION: i64 = 2;
/// The engine of a strategy with sell rules, and how these decide sales. 1 is Python's: it held more than top_n, gave
/// the slot of a holding without a score away, and could buy back what a rule was to keep out.
pub const HOLDING: &str = "holding";
pub const HOLDING_VERSION: i64 = 2;

/// Each algorithm by its name in a run's inputs, as the App computes it. A run names those it used, so of the engines
/// only its own.
const CURRENT: [(&str, i64); 7] = [
    (REBALANCE, REBALANCE_VERSION),
    (HOLDING, HOLDING_VERSION),
    ("strategy", STRATEGY_VERSION),
    ("expr", EXPR_VERSION as i64),
    ("execution", EXECUTION_VERSION),
    ("metrics", METRICS_VERSION as i64),
    ("anomaly", ANOMALY_VERSION),
];

/// The engine a strategy runs on, and its version.
pub fn engine(strategy: &Strategy) -> (&'static str, i64) {
    match (strategy.sell == Sell::default(), strategy.band) {
        (false, _) => (HOLDING, HOLDING_VERSION),
        (true, Some(_)) => (REBALANCE, BAND_VERSION),
        (true, None) => (REBALANCE, REBALANCE_VERSION),
    }
}

/// The algorithms a run of the strategy uses, by name and version: its engine first.
pub fn used(strategy: &Strategy) -> Vec<(&'static str, i64)> {
    let engines = [REBALANCE, HOLDING];
    let others = CURRENT.into_iter().filter(|(name, _)| !engines.contains(name));
    [engine(strategy)].into_iter().chain(others).collect()
}

/// Whether one of the algorithms a run used, by name and version, has changed since.
pub fn outdated<'v>(used: impl IntoIterator<Item = (&'v str, i64)>) -> bool {
    let current = |name: &str| CURRENT.iter().find(|(of, _)| *of == name).map(|(_, version)| *version);
    used.into_iter()
        .any(|(name, version)| current(name).is_some_and(|current| version < current))
}

/// Whether a newer program computed a run: by a version of an algorithm, or an algorithm, that this one does not have.
pub fn newer<'v>(used: impl IntoIterator<Item = (&'v str, i64)>) -> bool {
    let current = |name: &str| CURRENT.iter().find(|(of, _)| *of == name).map(|(_, version)| *version);
    used.into_iter()
        .any(|(name, version)| current(name).is_none_or(|current| version > current))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One of a newer version was not computed by old rules.
    #[test]
    fn a_run_is_outdated_when_an_algorithm_it_used_has_changed_since() {
        assert!(!outdated(CURRENT));
        for (name, version) in CURRENT {
            let with = |other: i64| CURRENT.map(|(of, version)| (of, if of == name { other } else { version }));
            assert!(outdated(with(version - 1)), "{name}");
            assert!(!outdated(with(version + 1)), "{name}");
        }
        assert!(!outdated([("another", 0)]));
    }
}
