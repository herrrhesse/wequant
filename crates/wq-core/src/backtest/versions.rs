//! Which algorithms a run was computed with (wequant/backtest/result.py, versions). A number is Python's: it always
//! means the same algorithm, whichever program ran it.

use wq_store::issue_kinds::ANOMALY_VERSION;

use crate::account::execution::EXECUTION_VERSION;
use crate::analytics::METRICS_VERSION;
use crate::expr::vocab::EXPR_VERSION;
use crate::strategy::STRATEGY_VERSION;

/// The engine of a strategy without sell rules, and how it makes orders of decisions.
pub const REBALANCE: &str = "rebalance";
pub const REBALANCE_VERSION: i64 = 1;
/// The engine of a strategy with sell rules, and how these decide sales.
pub const HOLDING: &str = "holding";
pub const HOLDING_VERSION: i64 = 1;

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

/// Whether one of the algorithms a run used, by name and version, has changed since.
pub fn outdated<'v>(used: impl IntoIterator<Item = (&'v str, i64)>) -> bool {
    let current = |name: &str| CURRENT.iter().find(|(of, _)| *of == name).map(|(_, version)| *version);
    used.into_iter()
        .any(|(name, version)| current(name).is_some_and(|current| version < current))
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
