//! The sell rules day by day: what each marks, when it is sold, and what may be bought again.

use wq_core::backtest::engine::Outcome;
use wq_core::record::Exit;
use wq_core::strategy::{Int, Sell, Strategy};

use super::{INF, NAN, condition, day, fills, grids, near, play, strategy, those};

/// Buys the first stock on day 1 and never decides again.
const ONCE: [(usize, [f64; 1]); 1] = [(0, [1.0])];

fn with(sell: Sell) -> Strategy {
    Strategy {
        sell,
        ..strategy(Some(1))
    }
}

/// Day, rule and the day first marked.
fn marks(outcome: &Outcome) -> Vec<(usize, String, usize)> {
    let since = |exit: &Exit| (exit.first - day(0)) as usize;
    let exits = outcome.exits.as_ref().unwrap().iter();
    exits
        .map(|exit| (exit.row, exit.rule.to_string(), since(exit)))
        .collect()
}

fn mark(row: usize, rule: &str, first: usize) -> (usize, String, usize) {
    (row, rule.into(), first)
}

/// The days of the sales, and the shares each got.
fn sales(outcome: &Outcome) -> Vec<(usize, f64)> {
    let fills = fills(outcome).into_iter();
    fills
        .filter(|fill| fill.2 == "sell")
        .map(|fill| (fill.0, fill.3))
        .collect()
}

/// Bought at 10: 9 is a loss of exactly 10%, sold at the next open whatever that is.
#[test]
fn a_stop_loss_is_set_off_at_its_level_and_sold_the_next_day() {
    let rule = with(Sell {
        stop_loss: Some(0.1),
        ..Sell::default()
    });
    let opens = [[10.0], [10.0], [9.5], [8.8], [8.8]];
    let closes = [[10.0], [9.6], [9.0], [8.9], [8.8]];
    let found = play(&grids(&opens).close(&closes), &rule, 1e5, &ONCE, [None; 2]).unwrap();
    assert_eq!(
        (marks(&found), sales(&found)),
        (vec![mark(2, "stop_loss", 2)], vec![(3, 9900.0)])
    );
    let exit = &found.exits.as_ref().unwrap()[0];
    near(exit.value.unwrap(), 0.1);
    assert_eq!(
        (exit.cost, exit.close, exit.peak, exit.days),
        (10.0, Some(9.0), 9.6, None)
    );
    assert!(found.holdings().is_empty());
}

/// A 1-for-1 bonus on day 2 halves the price: 5.5 is a gain of 10% on a cost of 5, and the shares are twice as many.
#[test]
fn a_cost_follows_the_adjustment() {
    let rule = with(Sell {
        take_profit: Some(0.1),
        ..Sell::default()
    });
    let grids = grids(&[[10.0], [10.0], [5.0], [5.5], [5.4]]).factor(&[[1.0], [1.0], [2.0], [2.0], [2.0]]);
    let found = play(&grids, &rule, 1e5, &ONCE, [None; 2]).unwrap();
    assert_eq!(
        (marks(&found), sales(&found)),
        (vec![mark(3, "take_profit", 3)], vec![(4, 19_800.0)])
    );
    assert_eq!(found.exits.unwrap()[0].cost, 5.0);
}

/// The highest close is 12, so 10.8 is 10% below it, still above the cost.
#[test]
fn a_trailing_stop_falls_from_the_highest_close() {
    let rule = with(Sell {
        trailing_stop: Some(0.1),
        ..Sell::default()
    });
    let found = play(
        &grids(&[[10.0], [10.0], [12.0], [10.9], [10.8], [11.0]]),
        &rule,
        1e5,
        &ONCE,
        [None; 2],
    )
    .unwrap();
    assert_eq!(
        (marks(&found), sales(&found)),
        (vec![mark(4, "trailing_stop", 4)], vec![(5, 9900.0)])
    );
}

/// The first fill's day is day 1 of the holding. At its down limit the sale is refused and tried again: the mark stays
/// the first one.
#[test]
fn a_holding_of_the_most_days_is_sold_as_soon_as_it_can_be() {
    let rule = with(Sell {
        max_hold_days: Some(Int::from(2)),
        ..Sell::default()
    });
    let down = [[-INF], [-INF], [-INF], [10.0], [9.0], [-INF]];
    let grids = grids(&[[10.0], [10.0], [10.0], [10.0], [NAN], [10.0]]).limits(&[[INF]; 6], &down);
    let found = play(&grids, &rule, 1e5, &ONCE, [None; 2]).unwrap();
    let expected = [2, 3, 4].map(|row| mark(row, "max_hold", 2));
    assert_eq!(marks(&found), expected);
    assert_eq!(sales(&found), [(3, 0.0), (4, 0.0), (5, 9900.0)]);
    let exit = &found.exits.as_ref().unwrap()[2];
    assert_eq!((exit.days, exit.limit, exit.value), (Some(2), Some(2), None));
}

/// The keep formula holds the sell formula back whenever it is true, and a stop only when it is to.
#[test]
fn the_keep_formula_holds_sales_back() {
    let sell_on: &[[i8; 1]] = &[[0], [0], [1], [1], [-1], [0]];
    let keep_on: &[[i8; 1]] = &[[0], [0], [1], [0], [0], [0]];
    let flat = [[10.0]; 6];
    let rule = with(Sell {
        sell_when: condition("卖"),
        keep_when: condition("留"),
        ..Sell::default()
    });
    let found = play(&grids(&flat), &rule, 1e5, &ONCE, [Some(sell_on), Some(keep_on)]).unwrap();
    assert_eq!(
        (marks(&found), sales(&found)),
        (vec![mark(3, "sell_formula", 3)], vec![(4, 9900.0)])
    );
    let exit = &found.exits.as_ref().unwrap()[0];
    assert_eq!(
        (exit.name.as_deref(), exit.period.as_deref(), exit.value),
        (Some("卖"), Some("day"), None)
    );

    for (keep_over_stops, sold) in [(false, 3), (true, 4)] {
        let rule = with(Sell {
            stop_loss: Some(0.05),
            keep_when: condition("留"),
            keep_over_stops,
            ..Sell::default()
        });
        let falls = [[10.0], [10.0], [9.0], [9.0], [9.0], [9.0]];
        let found = play(&grids(&falls), &rule, 1e5, &ONCE, [None, Some(keep_on)]).unwrap();
        assert_eq!(sales(&found), [(sold, 9900.0)], "{keep_over_stops}");
    }
}

/// Ranked second from day 2 on. Its fourth day held is day 4, so the decision at that close is the first to sell it; by
/// the rules alone none does.
#[test]
fn a_rebalance_leaves_a_young_holding_and_the_rules_mode_every_one() {
    let rows = [
        (0, [2.0, 1.0]),
        (1, [1.0, 2.0]),
        (2, [1.0, 2.0]),
        (3, [1.0, 2.0]),
        (4, [1.0, 2.0]),
    ];
    let young = with(Sell {
        min_hold_days: Some(Int::from(4)),
        ..Sell::default()
    });
    let by_rules = with(Sell {
        mode: "rules",
        max_hold_days: Some(Int::from(100)),
        ..Sell::default()
    });
    let flat = grids(&[[10.0, 10.0]; 7]);
    let sold = |rule: &Strategy| {
        let found = play(&flat, rule, 1e5, &rows, [None; 2]).unwrap();
        (
            sales(&found),
            found.holdings().iter().map(|held| held.col).collect::<Vec<_>>(),
        )
    };
    assert_eq!(sold(&young), (vec![(5, 9900.0)], vec![1]));
    assert_eq!(sold(&by_rules), (vec![], vec![0]));
}

/// Sold on day 3, with two days to cool down it may be bought from day 6 on; with none, from the day after.
#[test]
fn a_stock_sold_waits_its_cooldown() {
    let every_day: Vec<(usize, [f64; 1])> = (0..8).map(|row| (row, [1.0])).collect();
    for (cooldown_days, again) in [(0, 4), (2, 6)] {
        let rule = with(Sell {
            max_hold_days: Some(Int::from(2)),
            cooldown_days: Int::from(cooldown_days),
            ..Sell::default()
        });
        let found = play(&grids(&[[10.0]; 9]), &rule, 1e5, &every_day, [None; 2]).unwrap();
        let days: Vec<(usize, &str)> = fills(&found).iter().map(|fill| (fill.0, fill.2)).collect();
        assert_eq!(days[..3], [(1, "buy"), (3, "sell"), (again, "buy")], "{cooldown_days}");
    }
}

/// The better stock stands at its limit on day 3, so the one sold that morning stands in for it. That is a new holding: its
/// days, cost and peak begin again. With a day to cool down the third stock stands in.
#[test]
fn a_stock_bought_back_the_day_it_was_sold_is_a_new_holding() {
    let opens = [
        [10.0, 10.0, 10.0],
        [10.0, 10.0, 10.0],
        [12.0, 10.0, 10.0],
        [11.0, 11.0, 10.0],
        [11.0, 11.0, 10.0],
    ];
    let up = [[INF; 3], [INF; 3], [INF; 3], [INF, 11.0, INF], [INF; 3]];
    let rows = [(0, [3.0, 2.0, 1.0]), (2, [2.0, 3.0, 1.0])];
    for (cooldown_days, stands_in, cost) in [(0, 0, 11.0), (1, 2, 10.0)] {
        let rule = Strategy {
            backups: Int::from(1),
            ..with(Sell {
                trailing_stop: Some(0.5),
                cooldown_days: Int::from(cooldown_days),
                ..Sell::default()
            })
        };
        let grids = grids(&opens).limits(&up, &[[-INF; 3]; 5]);
        let found = play(&grids, &rule, 1e5, &rows, [None; 2]).unwrap();
        let day_3: Vec<(usize, &str)> = fills(&found).iter().filter(|f| f.0 == 3).map(|f| (f.1, f.2)).collect();
        assert_eq!(day_3, [(0, "sell"), (1, "buy"), (stands_in, "buy")]);
        let held = &found.holdings()[0];
        assert_eq!(
            (held.col, held.days, held.cost, held.peak),
            (stands_in, 2, cost, Some(cost))
        );
    }
}

/// 1,000 shares at 10 and 1,000 more at 13 cost 11.5 on average; the first fill's day counts.
#[test]
fn buying_more_averages_the_cost() {
    let rule = Strategy {
        band: Some(0.01),
        ..with(Sell {
            max_hold_days: Some(Int::from(9)),
            ..Sell::default()
        })
    };
    // two stocks are half each; the second falls by half, so the first is short of its half
    let opens = [[10.0, 10.0], [10.0, 10.0], [10.0, 40.0], [13.0, 40.0]];
    let rule = Strategy {
        top_n: Some(Int::from(2)),
        ..rule
    };
    let found = play(
        &grids(&opens),
        &rule,
        20_000.0,
        &[(0, [2.0, 1.0]), (2, [2.0, 1.0])],
        [None; 2],
    )
    .unwrap();
    let bought: Vec<(usize, f64, f64)> = found
        .ledger
        .orders
        .iter()
        .filter(|order| order.col == 0 && order.shares > 0.0)
        .map(|order| (order.row, order.shares, order.price.unwrap()))
        .collect();
    let [(1, first, 10.0), (3, more, 13.0)] = bought[..] else {
        panic!("{bought:?}")
    };
    let held = &found.holdings()[0];
    near(held.cost, (first * 10.0 + more * 13.0) / (first + more));
    assert_eq!((held.shares, held.days), (first + more, 3));
}

/// Kept by the rules mode, resized by a band, and without a bar for longer than a day: the run goes on and leaves it.
#[test]
fn a_kept_stock_that_is_long_suspended_is_left_alone() {
    let opens = [
        [10.0, 10.0],
        [10.0, 10.0],
        [NAN, 14.0],
        [NAN, 15.0],
        [NAN, 16.0],
        [10.0, 16.0],
    ];
    let rule = Strategy {
        top_n: Some(Int::from(2)),
        band: Some(0.01),
        ..with(Sell {
            mode: "rules",
            stop_loss: Some(0.5),
            ..Sell::default()
        })
    };
    let rows = [(0, [2.0, 1.0]), (3, [NAN, 1.0])];
    let found = play(&grids(&opens), &rule, 1e5, &rows, [None; 2]).unwrap();
    let of_first: Vec<usize> = fills(&found)
        .iter()
        .filter(|fill| fill.1 == 0)
        .map(|fill| fill.0)
        .collect();
    assert_eq!(of_first, [1]);
    assert_eq!(found.holdings().len(), 2);
}

/// Cleared at the open of the day it leaves the market, it is not bought again though the rules mode would keep it.
#[test]
fn a_kept_stock_that_leaves_the_market_is_gone() {
    let rule = with(Sell {
        mode: "rules",
        stop_loss: Some(0.5),
        ..Sell::default()
    });
    let mut grids = grids(&[[10.0], [10.0], [NAN], [NAN], [NAN]]);
    grids.left(0, "2024-01-05", "forced", false);
    let found = play(&grids, &rule, 1e5, &[(0, [1.0]), (2, [NAN]), (3, [NAN])], [None; 2]).unwrap();
    assert_eq!(fills(&found).len(), 2, "bought, then cleared");
    assert_eq!((found.ledger.delisted.len(), found.holdings().len()), (1, 0));
}

/// The first is cashed at the open of day 3, its last close being the day before. That close keeps it in the only slot:
/// the second gets it when the next close decides.
#[test]
fn a_decision_does_not_know_what_the_next_open_clears() {
    let rule = with(Sell {
        mode: "rules",
        stop_loss: Some(0.5),
        ..Sell::default()
    });
    let mut grids = grids(&[[10.0, 10.0], [10.0, 10.0], [10.0, 10.0], [NAN, 10.0], [NAN, 10.0]]);
    grids.left(0, "2024-01-05", "merger", false);
    let rows = [(0, [2.0, 1.0]), (2, [2.0, 1.0]), (3, [NAN, 1.0])];
    let found = play(&grids, &rule, 1e5, &rows, [None; 2]).unwrap();
    let chosen: Vec<Vec<usize>> = found.choices.iter().map(|choice| those(&choice.target)).collect();
    assert_eq!(chosen, [[0], [0], [1]]);
    let orders: Vec<_> = fills(&found).iter().map(|fill| (fill.0, fill.1, fill.2)).collect();
    assert_eq!(orders, [(1, 0, "buy"), (3, 0, "sell"), (4, 1, "buy")]);
}

/// What a page shows of a holding: each set rule in the order they are looked at.
#[test]
fn each_set_rule_says_how_a_holding_stands() {
    let rule = with(Sell {
        stop_loss: Some(0.1),
        take_profit: Some(0.5),
        trailing_stop: Some(0.2),
        max_hold_days: Some(Int::from(20)),
        sell_when: condition("卖"),
        keep_when: condition("留"),
        keep_over_stops: true,
        min_hold_days: Some(Int::from(3)),
        ..Sell::default()
    });
    let (sell, keep): ([[i8; 1]; 4], [[i8; 1]; 4]) = ([[-1]; 4], [[1]; 4]);
    let prices = grids(&[[10.0], [10.0], [11.0], [8.8]]);
    let found = play(&prices, &rule, 1e5, &ONCE, [Some(&sell), Some(&keep)]).unwrap();
    let told: Vec<_> = found
        .checks(&rule, 0)
        .into_iter()
        .map(|check| {
            (
                check.rule,
                check.triggered,
                check.value.map(|v| (v * 1e6).round() / 1e6),
                check.kept,
            )
        })
        .collect();
    let expected = [
        ("stop_loss", Some(true), Some(0.12), true),
        ("take_profit", Some(false), Some(-0.12), true),
        ("trailing_stop", Some(true), Some(0.2), true),
        ("max_hold", Some(false), Some(3.0), true),
        ("sell_formula", None, None, true),
        ("keep_formula", Some(true), Some(1.0), false),
        ("min_hold", Some(false), Some(3.0), false),
    ];
    assert_eq!(told, expected);
    let held = &found.holdings()[0];
    assert_eq!(
        (held.rule.as_deref(), held.peak, held.close),
        (None, Some(11.0), Some(8.8))
    );
    near(held.change.unwrap(), -0.12);
}
