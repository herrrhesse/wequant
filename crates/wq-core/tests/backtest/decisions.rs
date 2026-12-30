//! Decisions made orders of: bought the day after, held between, resized by a band, and stopped when asked.

use wq_core::account::{Account, Target, trade_target};
use wq_core::backtest::engine::{Inputs, Progress, RunError, run};
use wq_core::strategy::{Int, Strategy};

use super::{NAN, backtest, fills, free, grids, near, play, section, strategy, traded};

/// 100,000 yuan: 10,000 shares at 10 leave no cash for the fee of 1, so 9,900 are bought. At the close of the second
/// decision all is worth 104,949 yuan, 5,247 shares at 20: 5,200 are bought. Money left over stays in cash.
#[test]
fn a_decision_is_traded_at_the_next_open() {
    let opens = [[10.0, 20.0], [10.0, 20.0], [10.5, 20.0], [11.0, 20.0], [11.0, 21.0]];
    let found = play(
        &grids(&opens),
        &strategy(Some(1)),
        1e5,
        &[(0, [2.0, 1.0]), (2, [1.0, 2.0])],
        [None; 2],
    )
    .unwrap();
    let expected = [
        (1, 0, "buy", 9900.0, Some(10.0)),
        (3, 0, "sell", 9900.0, Some(11.0)),
        (3, 1, "buy", 5200.0, Some(20.0)),
    ];
    assert_eq!(fills(&found), expected);
    // transfer fees 0.99, 1.09 and 1.04, stamp tax 54.45
    let cash = 1e5 - 99_000.0 - 0.99;
    let after = cash + 108_900.0 - 1.09 - 54.45 - 104_000.0 - 1.04;
    let days: Vec<(f64, f64)> = found.ledger.daily.iter().map(|day| (day.cash, day.equity)).collect();
    for (day, (cash, held)) in days.iter().zip([
        (1e5, 0.0),
        (cash, 99_000.0),
        (cash, 103_950.0),
        (after, 104_000.0),
        (after, 109_200.0),
    ]) {
        near(day.0, cash);
        near(day.1, cash + held);
    }
    assert_eq!((found.choices.len(), found.exits), (2, None));
}

/// 5,000 shares at 10 are half of 100,000 yuan, over a goal of 30% by more than the band. At today's 12 the goal is 2,500
/// shares, so 2,500 are sold.
#[test]
fn a_band_sells_down_to_the_goal_at_today_s_price() {
    let grids = grids(&[[10.0], [10.0], [12.0]]);
    let market = grids.market();
    for (weight, band, sold) in [(0.3, 0.1, 2500.0), (0.45, 0.2, 0.0)] {
        let mut account = Account::new(&market, 100_000.5, 0, &free()).unwrap(); // 0.5 is the transfer fee
        account.begin(1).unwrap();
        account.trade(&[(0, 5000.0)]).unwrap();
        account.end().unwrap();
        account.begin(2).unwrap();
        assert_eq!(account.equity(), 100_000.0);
        let target = Target {
            weights: vec![weight],
            priority: vec![1.0],
            backups: vec![],
            sells_only: false,
        };
        let calls = trade_target(&mut account, &target, Some(band)).unwrap();
        assert_eq!(
            calls.iter().flatten().map(|order| order.shares).sum::<f64>(),
            sold,
            "{weight}"
        );
    }
}

#[test]
fn a_run_tells_how_far_it_is_and_stops_when_told_to() {
    let grids = grids(&[[10.0]; 46]);
    let market = grids.market();
    let rows = [(0, [1.0])];
    let strategy = Strategy {
        every: Int::from(100),
        ..strategy(Some(1))
    };
    let section = section(&strategy, traded(&market, &rows), &rows);
    let backtest = backtest(strategy, 1e5);
    let inputs = Inputs {
        backtest: &backtest,
        market: &market,
        section: &section,
        sell: None,
        keep: None,
        verdicts: None,
    };
    let mut told: Vec<Progress> = Vec::new();
    let mut until = |days: usize| {
        told.clear();
        let outcome = run(&inputs, &mut |progress| {
            told.push(progress);
            progress.done < days
        });
        (
            outcome.map(|_| ()),
            told.iter().map(|progress| progress.done).collect::<Vec<_>>(),
        )
    };
    assert_eq!(until(100), (Ok(()), vec![0, 20, 40, 45]));
    assert_eq!(until(20), (Err(RunError::Cancelled), vec![0, 20]));
    assert_eq!((told[1].total, told[1].day), (45, super::day(20)));
}

/// Nothing to buy on the last decision's day: the held stock without a bar waits, as it cannot be sold.
#[test]
fn a_stock_that_does_not_trade_waits_for_the_next_decision() {
    let opens = [[10.0], [10.0], [NAN], [10.0], [10.0]];
    let rows = [(0, [1.0]), (2, [NAN]), (3, [NAN])];
    let found = play(&grids(&opens), &strategy(Some(1)), 1e5, &rows, [None; 2]).unwrap();
    let days: Vec<(usize, &str)> = fills(&found).iter().map(|fill| (fill.0, fill.2)).collect();
    assert_eq!(days, [(1, "buy"), (4, "sell")]);
}
