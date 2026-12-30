//! The trades of a run (wq_core::backtest::trades), worked out by hand.

use wq_core::account::{Account, Execution, Order};
use wq_core::backtest::trades::{Tally, Trade, trades};

use crate::market::Grids;

const ALL: f64 = f64::NEG_INFINITY;
const DAYS: [&str; 8] = [
    "2024-03-01",
    "2024-03-04",
    "2024-03-05",
    "2024-03-06",
    "2024-03-07",
    "2024-03-08",
    "2024-03-11",
    "2024-03-12",
];

/// Commission and slippage are 0.1% each of what is traded; the transfer fee is 0.001%, and a sale's stamp tax 0.05%.
fn tenths() -> Execution {
    Execution {
        commission_rate: 0.001,
        min_commission: 0.0,
        slippage_bps: 10.0,
        ..Execution::default()
    }
}

/// Equal but for the last digits of a sum.
fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// 甲: 1,000 bought at 10 for 10,020.10; 200 sold for 1,994.98 and bought again for 2,004.02, so that 10,029.14 of
/// one's own is in it at the most; all sold at 11 for 10,972.39. The same day 1,000 at 11 for 11,022.11, a trade of its
/// own, sold at 10 for 9,974.90.
///
/// 乙: 500 at 20 for 10,020.10. They double, then a dividend of 2 yuan a share makes 1,250 of the 1,000 that would be
/// worth 10 each; sold at 8.80 for 10,972.39.
///
/// 丙: 1,000 at 5 for 5,010.05; 400 sold at 6 for 2,393.98, and 600 held that are worth 6.50 each at the end.
#[test]
fn each_trade_says_what_was_in_it_and_what_came_of_it() {
    let prices = [
        [10.0, 20.0, 5.0],
        [10.0, 20.0, 5.0],
        [10.0, 20.0, 5.0],
        [10.0, 10.0, 5.0],
        [11.0, 10.0, 5.0],
        [11.0, 8.0, 6.0],
        [10.0, 8.0, 6.0],
        [10.0, 8.8, 6.5],
    ];
    let factor = [1.0, 1.0, 1.0, 2.0, 2.0, 2.5, 2.5, 2.5].map(|of| [1.0, of, 1.0]);
    let grids = Grids::new(&DAYS, &["600000.SH", "000001.SZ", "000002.SZ"], "main", &prices).factor(&factor);
    let market = grids.market();
    let mut account = Account::new(&market, 100_000.0, 0, &tenths()).unwrap();
    let batches: [&[(usize, f64)]; 7] = [
        &[(0, 1000.0), (1, 500.0)],
        &[(0, -200.0), (2, 1000.0)],
        &[(0, 200.0)],
        &[(0, ALL), (0, 1000.0)],
        &[(2, -400.0)],
        &[(0, ALL)],
        &[(1, ALL)],
    ];
    for (day, batch) in batches.iter().enumerate() {
        account.begin(day + 1).unwrap();
        let filled = |order: &Order| order.reason.is_none();
        assert!(account.trade(batch).unwrap().iter().all(filled), "day {day}");
        account.end().unwrap();
    }
    let ledger = account.into_ledger().unwrap();
    let found = trades(&ledger).unwrap();

    let expected = [
        // stock, bought, days, invested, returned, value, profit
        (0, 1, 3, 10_029.14, 12_967.37, None, 943.25),
        (0, 4, 2, 11_022.11, 9_974.90, None, -1_047.21),
        (1, 1, 6, 10_020.10, 10_972.39, None, 952.29),
        (2, 2, 6, 5_010.05, 2_393.98, Some(3_900.0), 1_283.93),
    ];
    assert_eq!(found.len(), expected.len());
    for (trade, (col, bought, days, invested, returned, value, profit)) in found.iter().zip(expected) {
        assert_eq!((trade.col, trade.bought, trade.days), (col, bought, days));
        assert_eq!(
            (trade.invested, trade.returned, trade.value),
            (invested, returned, value)
        );
        assert!(near(trade.profit, profit), "{trade:?}");
    }
    let sold: Vec<Option<usize>> = found
        .iter()
        .map(|trade| trade.sale.map(|sale| ledger.orders[sale].row))
        .collect();
    assert_eq!(sold, [Some(4), Some(6), Some(7), None]);
    let end = ledger.daily.last().unwrap().equity;
    assert!(near(end, 100_000.0 + 943.25 - 1_047.21 + 952.29 + 1_283.93), "{end}");

    let ended: Vec<&Trade> = found.iter().filter(|trade| trade.sale.is_some()).collect();
    let tally = Tally::of(&ended);
    assert_eq!((tally.trades, tally.wins, tally.losses), (3, 2, 1));
    assert_eq!((tally.win_rate, tally.mean_days), (Some(2.0 / 3.0), Some(11.0 / 3.0)));
    let gain_rate = (943.25 / 10_029.14 + 952.29 / 10_020.10) / 2.0;
    for (mean, expected) in [
        (Some(tally.profit), 848.33),
        (tally.mean_gain, 947.77),
        (tally.mean_gain_rate, gain_rate),
        (tally.mean_loss, -1_047.21),
        (tally.mean_loss_rate, -1_047.21 / 11_022.11),
    ] {
        assert!(near(mean.unwrap(), expected), "{mean:?} for {expected}");
    }
}

#[test]
fn no_trade_has_no_mean() {
    assert_eq!(Tally::of(&[]), Tally::default());
}
