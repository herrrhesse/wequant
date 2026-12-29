//! What a run says of what it relied on.

use wq_core::account::{Ledger, Market};
use wq_core::backtest::warnings::account_warnings;
use wq_core::expr::Value;
use wq_core::warning::Warning;
use wq_store::Matrix;

use super::{INF, NAN, grids, play, strategy};
use crate::common::market::{Grids, grid};

fn warnings(market: &Market<'_>, ledger: &Ledger, st_known: bool, preclose: f64) -> Vec<Warning> {
    let (rows, cols) = (market.traded.rows(), market.traded.cols());
    let known = Matrix::filled(rows, cols, st_known);
    account_warnings(market, &known, &(&Matrix::filled(rows, cols, preclose)).into(), ledger)
}

/// The first stock bought on day 1 of the grids and held.
fn held(grids: &Grids) -> Ledger {
    play(grids, &strategy(Some(1)), 1e5, &[(0, [1.0])], [None; 2])
        .unwrap()
        .ledger
}

fn param(warning: &Warning, name: &str) -> Value {
    warning.params.iter().find(|(of, _)| of == name).unwrap().1.clone()
}

/// No bar after day 1: day 22 is the 21st without one, and the next the last.
#[test]
fn a_holding_is_stale_after_twenty_days_without_a_bar() {
    for (days, stale) in [(22, false), (24, true)] {
        let prices: Vec<[f64; 1]> = (0..days).map(|row| [if row < 2 { 10.0 } else { NAN }]).collect();
        let grids = grids(&prices);
        let found = warnings(&grids.market(), &held(&grids), true, 10.0);
        assert_eq!(
            found.iter().map(|w| w.code).collect::<Vec<_>>(),
            if stale { vec!["stale_holdings"] } else { vec![] }
        );
        if stale {
            assert_eq!(param(&found[0], "codes"), Value::Int(1));
            assert_eq!(param(&found[0], "worst_day"), Value::Str("2024-01-24".into()));
            assert_eq!(param(&found[0], "day"), Value::Str("2024-01-25".into()));
        }
    }
}

/// 9,900 shares at 10 written down on a day guessed from its last date.
#[test]
fn a_cleared_holding_is_told_with_what_it_was_worth() {
    let mut grids = grids(&[[10.0], [10.0], [NAN]]);
    grids.left(0, "2024-01-04", "unknown", true);
    let found = warnings(&grids.market(), &held(&grids), true, 10.0);
    let codes: Vec<&str> = found.iter().map(|w| w.code).collect();
    assert_eq!(codes, ["delisted_holdings", "delisting_approximate"]);
    assert_eq!(param(&found[0], "amount"), Value::Float(99_000.0));
    assert!(found[0].text.contains("worth 99,000.00 yuan"), "{}", found[0].text);
    assert!(found[0].text.contains("the largest 99.0% of"), "{}", found[0].text);
    assert_eq!(param(&found[1], "maybe_suspended"), Value::Int(1));
}

/// Bought at 10.5, 5% above the day before: the limit of an ST stock, had it been one.
#[test]
fn a_fill_at_the_limit_of_a_stock_that_may_be_st_is_told() {
    let grids = grids(&[[10.0], [10.5]]).limits(&[[11.0]; 2], &[[9.0]; 2]);
    let ledger = held(&grids);
    let found = warnings(&grids.market(), &ledger, false, 10.0);
    assert_eq!(
        (found[0].code, param(&found[0], "buys")),
        ("st_band_fills", Value::Int(1))
    );
    assert!(
        warnings(&grids.market(), &ledger, true, 10.0).is_empty(),
        "known not to be"
    );
    assert!(
        warnings(&grids.market(), &ledger, false, 10.1).is_empty(),
        "another price"
    );
    let free = Grids {
        limit_up: grid(&[[INF]; 2]),
        ..grids
    };
    assert!(
        warnings(&free.market(), &ledger, false, 10.0).is_empty(),
        "no limit that day"
    );
}
