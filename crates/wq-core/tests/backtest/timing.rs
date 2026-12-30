//! The market condition in a run: what is not bought and what is sold while it is not met, or has no value.

use wq_core::backtest::engine::Outcome;
use wq_core::strategy::{Int, NO_BUYS, SELL_ALL, Sell, Strategy, Unknown, Verdict};

use super::{NAN, fills, grids, market_condition, play_when, strategy};

use Verdict::{Met, NotMet};

const NO_BAR: Verdict = Verdict::Unknown(Unknown::NoBar);

fn timed(otherwise: &'static str, top_n: i64) -> Strategy {
    Strategy {
        market: market_condition(otherwise),
        ..strategy(Some(top_n))
    }
}

/// What came of it on each day.
fn actions(outcome: &Outcome) -> Vec<Option<&str>> {
    let days = outcome.market.as_ref().unwrap();
    days.iter().map(|day| day.action.as_deref()).collect()
}

/// The marks standing at each close: day, stock and rule.
fn marks(outcome: &Outcome) -> Vec<(usize, usize, &str)> {
    let exits = outcome.exits.as_ref().unwrap().iter();
    exits.map(|exit| (exit.row, exit.col, &*exit.rule)).collect()
}

/// The first is sold for the second on day 1 as always, but the second and its stand-in are bought only on the first
/// decision that finds the condition met. The last day decides nothing, so it is not looked at.
#[test]
fn while_it_is_not_met_a_decision_sells_and_buys_nothing() {
    let strategy = Strategy {
        backups: Int::from(1),
        ..timed(NO_BUYS, 1)
    };
    let second = [1.0, 3.0, 2.0];
    let rows = [(0, [3.0, 1.0, 2.0]), (1, second), (2, second), (3, second)];
    let says = [Met, NotMet, NO_BAR, Met, NotMet];
    let found = play_when(
        &grids(&[[10.0, 20.0, 5.0]; 5]),
        &strategy,
        1e5,
        &rows,
        [None; 2],
        Some(&says),
    )
    .unwrap();
    // 999.01 left of the first purchase and 99,000 less 0.99 and 49.50 are 99,948.52 yuan
    let expected = [
        (1, 0, "buy", 9900.0, Some(10.0)),
        (2, 0, "sell", 9900.0, Some(10.0)),
        (4, 1, "buy", 4900.0, Some(20.0)),
    ];
    assert_eq!(fills(&found), expected);
    assert_eq!(actions(&found), [None, Some(NO_BUYS), Some(NO_BUYS), None, None]);
    let looked: Vec<bool> = found.market.as_ref().unwrap().iter().map(|day| day.looked).collect();
    assert_eq!(looked, [true, true, true, true, false]);
    assert_eq!(found.exits, None);
}

/// Half in each: at 12 and 8 the first is worth 60,000 of 100,000 yuan and the second 40,000, both off by more than the
/// band. 833 shares of the first are sold as 800; the 9,595.10 yuan they bring would buy 1,100 of the second.
#[test]
fn while_it_is_not_met_a_band_sells_down_and_does_not_buy_up() {
    let strategy = Strategy {
        band: Some(0.1),
        ..timed(NO_BUYS, 2)
    };
    let grids = grids(&[[10.0, 10.0], [10.0, 10.0], [12.0, 8.0], [12.0, 8.0]]);
    let rows = [(0, [2.0, 1.0]), (2, [2.0, 1.0])];
    let (sold, bought) = ((3, 0, "sell", 800.0, Some(12.0)), (3, 1, "buy", 1100.0, Some(8.0)));
    for (verdict, expected) in [(Met, vec![sold, bought]), (NotMet, vec![sold])] {
        let says = [Met, Met, verdict, Met];
        let found = play_when(&grids, &strategy, 100_001.0, &rows, [None; 2], Some(&says)).unwrap();
        assert_eq!(fills(&found)[2..], expected, "{verdict:?}");
    }
}

/// It fails on day 2 alone. The stock has no bar on day 3 and is sold on day 4 all the same, though its keep formula
/// holds and it is young; and bought again after the next decision, on day 5. On day 6 there is nothing to sell yet.
#[test]
fn one_that_sells_all_is_looked_at_every_day_and_its_sale_is_not_taken_back() {
    let strategy = Strategy {
        sell: Sell {
            keep_when: super::condition("留"),
            keep_over_stops: true,
            min_hold_days: Some(Int::from(10)),
            ..Sell::default()
        },
        ..timed(SELL_ALL, 1)
    };
    let mut opens = [[10.0]; 7];
    opens[3] = [NAN];
    let says = [NotMet, Met, NotMet, Met, Met, Met, Met];
    let bought_late = play_when(
        &grids(&opens),
        &strategy,
        1e5,
        &[(0, [1.0])],
        [None, Some(&[[1]; 7])],
        Some(&says),
    );
    assert_eq!(fills(&bought_late.unwrap()), [], "not met on the only decision day");

    let says = [Met, Met, NotMet, Met, Met, NotMet, Met];
    let rows = [(0, [1.0]), (4, [1.0])];
    let found = play_when(
        &grids(&opens),
        &strategy,
        1e5,
        &rows,
        [None, Some(&[[1]; 7])],
        Some(&says),
    )
    .unwrap();
    let days: Vec<(usize, &str)> = (fills(&found).iter().filter(|fill| fill.3 > 0.0))
        .map(|fill| (fill.0, fill.2))
        .collect();
    assert_eq!(days, [(1, "buy"), (4, "sell"), (5, "buy"), (6, "sell")]);
    assert_eq!(marks(&found), [(2, 0, "market"), (3, 0, "market"), (5, 0, "market")]);
    let all = Some(SELL_ALL);
    assert_eq!(actions(&found), [None, None, all, None, None, all, None]);
    assert!(found.market.unwrap().iter().all(|day| day.looked));
}

/// On day 2 the ranking sells the first for the second as on any decision day, and the second is not bought. The first
/// decision's purchase is not sold on day 1, no decision day, for a condition without a value.
#[test]
fn one_without_a_value_lets_nothing_be_bought_and_sells_nothing() {
    let rows = [(0, [2.0, 1.0]), (2, [1.0, 2.0])];
    let says = [Met, NO_BAR, NO_BAR, Met];
    let found = play_when(
        &grids(&[[10.0, 20.0]; 4]),
        &timed(SELL_ALL, 1),
        1e5,
        &rows,
        [None; 2],
        Some(&says),
    )
    .unwrap();
    let days: Vec<(usize, usize, &str)> = fills(&found).iter().map(|fill| (fill.0, fill.1, fill.2)).collect();
    assert_eq!(days, [(1, 0, "buy"), (3, 0, "sell")]);
    assert_eq!(marks(&found), []);
    assert_eq!(actions(&found), [None, None, Some(NO_BUYS), None]);
    let days = found.market.unwrap();
    let told: Vec<_> = days.iter().map(|day| (day.holds, day.reason.as_deref())).collect();
    let none = (None, Some("no_bar"));
    assert_eq!(told, [(Some(true), None), none, none, (Some(true), None)]);
}

/// The first has lost a tenth: its own rule says more than that everything is sold.
#[test]
fn a_stock_s_own_rule_is_named_before_the_market() {
    let strategy = Strategy {
        sell: Sell {
            stop_loss: Some(0.1),
            ..Sell::default()
        },
        ..timed(SELL_ALL, 2)
    };
    let grids = grids(&[[10.0, 10.0], [10.0, 10.0], [9.0, 10.0]]);
    let says = [Met, Met, NotMet];
    let found = play_when(&grids, &strategy, 1e5, &[(0, [2.0, 1.0])], [None; 2], Some(&says)).unwrap();
    assert_eq!(marks(&found), [(2, 0, "stop_loss"), (2, 1, "market")]);
}
