//! Which algorithms a run was computed with. A number always means the same algorithm, whichever program ran it.

use wq_store::issue_kinds::ANOMALY_VERSION;

use crate::account::execution::EXECUTION_VERSION;
use crate::analytics::METRICS_VERSION;
use crate::expr::vocab::EXPR_VERSION;
use crate::strategy::{STRATEGY_MEANING, STRATEGY_VERSION, Sell, Strategy};

/// The engine of a strategy without sell rules, and how it scores stocks and makes orders of decisions. 1 and 2, the
/// latter for a band, could rank stocks of the same score against their order, and decided as if what the next open
/// clears were gone already.
pub const REBALANCE: &str = "rebalance";
pub const REBALANCE_VERSION: i64 = 3;
/// The engine of a strategy with sell rules, and how these decide sales. 2 did as the other's 1. 1 is Python's: it held
/// more than top_n, gave the slot of a holding without a score away, and could buy back what a rule was to keep out.
pub const HOLDING: &str = "holding";
pub const HOLDING_VERSION: i64 = 3;

/// What a market condition does to a run, which only a strategy with one uses.
const MARKET: &str = "market";
const MARKET_VERSION: i64 = 1;

/// A strategy as an algorithm: what its fields mean. A run has its strategy's own number.
const STRATEGY: &str = "strategy";

/// Each algorithm by its name in a run's inputs, with the oldest version that computes what the App does and the newest
/// it has. A run names those it used, so of the engines only its own.
const CURRENT: [(&str, i64, i64); 8] = [
    (REBALANCE, REBALANCE_VERSION, REBALANCE_VERSION),
    (HOLDING, HOLDING_VERSION, HOLDING_VERSION),
    (STRATEGY, STRATEGY_MEANING, STRATEGY_VERSION),
    ("expr", EXPR_VERSION as i64, EXPR_VERSION as i64),
    ("execution", EXECUTION_VERSION, EXECUTION_VERSION),
    ("metrics", METRICS_VERSION as i64, METRICS_VERSION as i64),
    ("anomaly", ANOMALY_VERSION, ANOMALY_VERSION),
    (MARKET, MARKET_VERSION, MARKET_VERSION),
];

/// The engine a strategy runs on, and its version.
pub fn engine(strategy: &Strategy) -> (&'static str, i64) {
    match strategy.sell == Sell::default() {
        true => (REBALANCE, REBALANCE_VERSION),
        false => (HOLDING, HOLDING_VERSION),
    }
}

/// The algorithms a run of the strategy uses, by name and version: its engine first.
pub fn used(strategy: &Strategy) -> Vec<(&'static str, i64)> {
    let engines = [REBALANCE, HOLDING];
    let has = |name: &str| !engines.contains(&name) && (name != MARKET || strategy.market().is_some());
    let others = CURRENT.into_iter().filter(|(name, ..)| has(name));
    let others = others.map(|(name, _, newest)| match name {
        STRATEGY => (name, strategy.version()),
        _ => (name, newest),
    });
    [engine(strategy)].into_iter().chain(others).collect()
}

/// Whether one of the algorithms a run used, by name and version, has changed since.
pub fn outdated<'v>(used: impl IntoIterator<Item = (&'v str, i64)>) -> bool {
    let oldest = |name: &str| {
        CURRENT
            .iter()
            .find(|(of, ..)| *of == name)
            .map(|(_, oldest, _)| *oldest)
    };
    used.into_iter()
        .any(|(name, version)| oldest(name).is_some_and(|oldest| version < oldest))
}

/// Whether a newer program computed a run: by a version of an algorithm, or an algorithm, that this one does not have.
pub fn newer<'v>(used: impl IntoIterator<Item = (&'v str, i64)>) -> bool {
    let newest = |name: &str| CURRENT.iter().find(|(of, ..)| *of == name).map(|(.., newest)| *newest);
    used.into_iter()
        .any(|(name, version)| newest(name).is_none_or(|newest| version > newest))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One of a newer version was not computed by old rules.
    #[test]
    fn a_run_is_outdated_when_an_algorithm_it_used_has_changed_since() {
        for (name, oldest, newest) in CURRENT {
            let of = |version: i64| [(name, version)];
            assert!(outdated(of(oldest - 1)), "{name}");
            for version in [oldest, newest] {
                assert!(!outdated(of(version)) && !newer(of(version)), "{name}");
            }
            assert!(newer(of(newest + 1)) && !outdated(of(newest + 1)), "{name}");
        }
        assert!(!outdated([("another", 0)]));
    }
}
