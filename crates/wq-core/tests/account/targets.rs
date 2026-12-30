//! The batch protocol (tests/account/test_batch.py): hand-computed days on small markets, and its ordering rules.

use wq_core::account::{Account, AccountError, Execution, Order, Target, trade_target};

use crate::li;
use crate::market::Grids;
use crate::orders::no_slippage;

const INF: f64 = f64::INFINITY;
const NAN: f64 = f64::NAN;
const DAYS: [&str; 4] = ["2024-01-02", "2024-01-03", "2024-01-04", "2024-01-05"];

fn target(weights: &[f64], priority: &[f64], backups: &[usize]) -> Target {
    Target {
        weights: weights.to_vec(),
        priority: priority.to_vec(),
        backups: backups.to_vec(),
        sells_only: false,
    }
}

/// An account on a market with a day open: day 1, or the last one after first was bought on day 1 and each day closed.
fn opened<'m>(market: &'m wq_core::account::Market<'m>, cash: f64, first: &[(usize, f64)]) -> Account<'m> {
    let mut account = Account::new(market, cash, 0, &no_slippage()).unwrap();
    account.begin(1).unwrap();
    if !first.is_empty() {
        account.trade(first).unwrap();
        for t in 2..market.dates.len() {
            account.end().unwrap();
            account.begin(t).unwrap();
        }
    }
    account
}

/// An order's column, signed size asked for, shares, price, value and commission, stamp tax and transfer fee in 厘, and
/// its status and reason.
type Told = (
    usize,
    f64,
    f64,
    Option<f64>,
    [i64; 4],
    &'static str,
    Option<&'static str>,
);

fn told(calls: &[Vec<Order>]) -> Vec<Vec<Told>> {
    let one = |order: &Order| {
        let asked = if order.side == "sell" {
            -order.requested
        } else {
            order.requested
        };
        let money = [order.value, order.commission, order.stamp_tax, order.transfer_fee].map(li);
        let (status, reason) = crate::outcome(order);
        (order.col, asked, order.shares, order.price, money, status, reason)
    };
    calls.iter().map(|call| call.iter().map(one).collect()).collect()
}

fn filled(col: usize, asked: f64, shares: f64, price: f64, money: [f64; 4]) -> Told {
    (col, asked, shares, Some(price), money.map(li), "filled", None)
}

fn refused(col: usize, asked: f64, price: Option<f64>, reason: &'static str) -> Told {
    (col, asked, 0.0, price, [0; 4], "rejected", Some(reason))
}

#[test]
fn buys_share_the_cash_and_a_stock_without_a_price_today_is_sized_at_yesterday_s_close() {
    let codes = ["600000.SH", "000001.SZ", "600004.SH"];
    let grids = Grids::new(&DAYS[..2], &codes, "main", &[[10.0, 20.0, 5.0], [10.0, 20.0, NAN]]);
    let market = grids.market();
    let mut account = opened(&market, 100_000.0, &[]);
    let got = trade_target(&mut account, &target(&[0.6, 0.6, 0.2], &[3.0, 2.0, 1.0], &[]), None).unwrap();
    let expected = [vec![
        filled(0, 4285.0, 4200.0, 10.0, [42_000.0, 12.60, 0.0, 0.42]),
        filled(1, 2142.0, 2100.0, 20.0, [42_000.0, 12.60, 0.0, 0.42]),
        refused(2, 2857.0, None, "no_bar"),
    ]];
    assert_eq!(told(&got), expected);
    assert_eq!(li(account.cash()), li(15_973.96));
}

/// |value - goal| > band × goal at the last close, 10: 0 trades both holdings, 0.13 only the one 14% off, no band none.
/// The goal of 49,984.655 yuan is 4,760.4 shares at today's 10.5 and 5,261.5 at 9.5.
#[test]
fn a_band_trades_the_holdings_outside_it() {
    let grids = Grids::new(
        &DAYS[..3],
        &["600000.SH", "000001.SZ"],
        "main",
        &[[10.0, 10.0], [10.0, 10.0], [10.5, 9.5]],
    );
    let market = grids.market();
    let half = target(&[0.5, 0.5], &[2.0, 1.0], &[]);
    let run = |band: Option<f64>| {
        let mut account = opened(&market, 100_000.0, &[(0, 5600.0), (1, 4300.0)]);
        assert_eq!((li(account.cash()), li(account.equity())), (li(969.31), li(99_969.31)));
        let got = trade_target(&mut account, &half, band).unwrap();
        (told(&got), li(account.cash()))
    };
    let both = vec![
        vec![filled(0, -839.0, 800.0, 10.5, [8_400.0, 5.0, 4.2, 0.08])],
        vec![filled(1, 961.0, 900.0, 9.5, [8_550.0, 5.0, 0.0, 0.09])],
    ];
    assert_eq!(run(Some(0.0)), (both, li(804.94)));
    let one = vec![vec![filled(1, 102.0, 100.0, 9.5, [950.0, 5.0, 0.0, 0.01])]];
    assert_eq!(run(Some(0.13)), (one, li(14.30)));
    assert_eq!(run(None), (vec![], li(969.31)));
}

#[test]
fn a_day_of_an_exit_a_top_up_and_a_stand_in_for_a_buy_at_its_limit() {
    let codes = ["600001.SH", "600002.SH", "600003.SH", "600004.SH", "600005.SH"];
    let days = ["2024-03-01", "2024-03-04", "2024-03-05"];
    let opens = [
        [10.0, 20.0, 5.0, 8.0, 4.0],
        [10.0, 20.0, 5.0, 8.0, 4.0],
        [10.2, 21.8, 5.1, 8.8, 4.0],
    ];
    let closes = [
        [10.0, 20.0, 5.0, 8.0, 4.0],
        [10.0, 22.0, 5.0, 8.0, 4.0],
        [10.3, 22.0, 5.2, 8.8, 4.1],
    ];
    let up = [[INF; 5], [INF; 5], [11.22, 24.2, 5.5, 8.8, 4.4]];
    let down = [[-INF; 5], [-INF; 5], [9.18, 19.8, 4.5, 7.2, 3.6]];
    let grids = Grids::new(&days, &codes, "main", &opens)
        .close(&closes)
        .limits(&up, &down);
    let market = grids.market();
    let mut account = opened(&market, 100_000.0, &[(0, 1000.0), (1, 1000.0)]);
    assert_eq!(li(account.equity()), li(101_988.70));
    let wanted = target(&[0.0, 0.25, 0.25, 0.25, NAN], &[0.0, 0.8, 0.9, 0.7, 0.0], &[4]);
    let got = trade_target(&mut account, &wanted, Some(0.1)).unwrap();
    let expected = [
        vec![filled(0, -INF, 1000.0, 10.2, [10_200.0, 5.0, 5.10, 0.10])],
        vec![
            filled(2, 4999.0, 4900.0, 5.1, [24_990.0, 7.50, 0.0, 0.25]),
            filled(1, 169.0, 100.0, 21.8, [2_180.0, 5.0, 0.0, 0.02]),
            refused(3, 2897.0, Some(8.8), "limit_up"),
        ],
        vec![filled(4, 6374.0, 6300.0, 4.0, [25_200.0, 7.56, 0.0, 0.25])],
    ];
    assert_eq!(told(&got), expected);
    assert_eq!(li(account.cash()), li(27_787.92));
    assert_eq!(li(account.end().unwrap()), li(103_297.92));
}

#[test]
fn a_backup_sold_at_the_open_may_stand_in_the_same_day() {
    let grids = Grids::new(
        &DAYS[..3],
        &["000001.SZ", "600000.SH"],
        "main",
        &[[20.0, 10.0], [21.0, 11.0], [21.5, 12.1]],
    )
    .close(&[[20.0, 10.0], [21.5, 11.0], [21.6, 12.1]])
    .limits(
        &[[INF, INF], [22.0, 11.0], [23.65, 12.1]],
        &[[-INF, -INF], [18.0, 9.0], [19.35, 9.9]],
    );
    let market = grids.market();
    let mut account = opened(&market, 100_000.0, &[(0, 4700.0)]);
    assert_eq!(li(account.equity()), li(102_319.40));
    let got = trade_target(&mut account, &target(&[0.0, 1.0], &[0.5, 1.0], &[0]), None).unwrap();
    let expected = [
        vec![filled(0, -INF, 4700.0, 21.5, [101_050.0, 30.32, 50.53, 1.01])],
        vec![refused(1, 8449.0, Some(12.1), "limit_up")],
        vec![filled(0, 4755.0, 4700.0, 21.5, [101_050.0, 30.32, 0.0, 1.01])],
    ];
    assert_eq!(told(&got), expected);
    assert_eq!(
        (li(account.cash()), li(account.end().unwrap())),
        (li(1_156.21), li(102_676.21))
    );
}

/// Of three refused buys the backups fill two slots, the best backup the best slot; a backup that is refused passes its
/// slot on, and one that is held or wanted stands in for nobody.
#[test]
fn a_refused_stand_in_passes_its_slot_to_the_next_backup() {
    let codes = [
        "600001.SH",
        "600002.SH",
        "600003.SH",
        "600004.SH",
        "600005.SH",
        "600006.SH",
    ];
    let price = [10.0; 6];
    let up = [INF, 10.0, 10.0, 10.0, INF, INF]; // the second to fourth stand at their limit on the last day
    let grids = Grids::new(&DAYS[..3], &codes, "main", &[price; 3]).limits(&[[INF; 6], [INF; 6], up], &[[-INF; 6]; 3]);
    let market = grids.market();
    let mut account = opened(&market, 100_000.0, &[(0, 1000.0)]);
    let equity = account.equity();
    let wanted = target(
        &[NAN, 0.2, 0.3, NAN, NAN, NAN],
        &[0.0, 1.0, 2.0, 0.0, 0.0, 0.0],
        &[0, 1, 3, 4, 5],
    );
    let got = trade_target(&mut account, &wanted, None).unwrap();
    let asked = |weight: f64| (weight * equity / 10.0).floor();
    let cols: Vec<Vec<(usize, f64)>> = got
        .iter()
        .map(|call| call.iter().map(|order| (order.col, order.requested)).collect())
        .collect();
    let expected = [
        vec![(2, asked(0.3)), (1, asked(0.2))], // refused, the 0.3 first
        vec![(3, asked(0.3)), (4, asked(0.2))], // the fourth stock is refused too
        vec![(5, asked(0.3))],
    ];
    assert_eq!(cols, expected);
    let shares = [
        1000.0,
        0.0,
        0.0,
        0.0,
        asked(0.2) - asked(0.2) % 100.0,
        asked(0.3) - asked(0.3) % 100.0,
    ];
    assert_eq!(account.shares(), shares);
}

/// 8,000 yuan held of a goal of 10,000 are off by exactly a band of 0.2: left alone.
#[test]
fn a_band_s_edge_is_inside_it() {
    let grids = Grids::new(&DAYS, &["600000.SH"], "main", &[[10.0]; 4]);
    let market = grids.market();
    for (band, orders) in [(0.2, 0), (0.199, 1)] {
        let mut account = opened(&market, 100_005.08, &[(0, 800.0)]); // 5 commission, 0.08 transfer fee
        assert_eq!((account.equity(), account.values()[0]), (100_000.0, 8000.0));
        let got = trade_target(&mut account, &target(&[0.1], &[1.0], &[]), Some(band)).unwrap();
        assert_eq!(got.iter().flatten().count(), orders, "{band}");
    }
}

/// A price of 0 is no price: the buy is sized at yesterday's close, 1,000 shares, and refused.
#[test]
fn a_zero_price_is_sized_at_yesterday_s_close() {
    let grids = Grids::new(&DAYS[..2], &["600000.SH"], "main", &[[10.0], [0.0]]);
    let market = grids.market();
    let mut account = opened(&market, 100_000.0, &[]);
    let got = trade_target(&mut account, &target(&[0.1], &[1.0], &[]), None).unwrap();
    assert_eq!(told(&got), [vec![refused(0, 1000.0, None, "no_bar")]]);
}

/// Python refuses a price that is not above 0, yesterday's close too.
#[test]
fn a_buy_whose_last_close_is_0_has_no_price() {
    let grids = Grids::new(&DAYS[..2], &["600000.SH"], "main", &[[0.0], [NAN]]);
    let market = grids.market();
    let mut account = opened(&market, 100_000.0, &[]);
    let got = trade_target(&mut account, &target(&[0.1], &[1.0], &[]), None);
    assert_eq!(got, Err(AccountError::NoPrice));
}

/// All of 5 yuan was in a stock that is written down to nothing: a share of nothing asks for no price and no order.
#[test]
fn an_account_that_lost_everything_goes_on_without_orders() {
    let free = Execution {
        commission_rate: 0.0,
        min_commission: 0.0,
        ..no_slippage()
    };
    let prices = [[0.05, NAN], [0.05, NAN], [NAN, NAN]];
    let mut grids = Grids::new(&DAYS[..3], &["600000.SH", "600004.SH"], "main", &prices);
    grids.left(0, DAYS[2], "forced", false);
    let market = grids.market();
    let mut account = Account::new(&market, 5.0, 0, &free).unwrap();
    account.begin(1).unwrap();
    account.trade(&[(0, 100.0)]).unwrap();
    account.end().unwrap();
    account.begin(2).unwrap();
    assert_eq!((account.cash(), account.equity()), (0.0, 0.0));
    let got = trade_target(&mut account, &target(&[0.0, 0.5], &[0.0, 1.0], &[]), None);
    assert_eq!(got, Ok(vec![]));
}

/// A stock the strategy's sell rules keep (rules, min_hold_days and keep_when each do) and that has had no price since
/// yesterday cannot be resized; the holding stays as it is, and what its weight held is given to nobody.
#[test]
fn a_kept_holding_without_a_price_today_or_yesterday_keeps_its_shares_and_its_slot() {
    let prices = [[10.0, 10.0], [10.0, 10.0], [NAN, 10.0], [NAN, 10.0]];
    let grids = Grids::new(&DAYS, &["600000.SH", "600004.SH"], "main", &prices);
    let market = grids.market();
    let wanted = target(&[0.3, 0.5], &[1.0, 0.5], &[]);
    let bought = vec![vec![filled(1, 4999.0, 4900.0, 10.0, [49_000.0, 14.70, 0.0, 0.49])]];
    for band in [None, Some(0.0), Some(0.5)] {
        let mut account = opened(&market, 100_000.0, &[(0, 1000.0)]);
        assert_eq!(
            told(&trade_target(&mut account, &wanted, band).unwrap()),
            bought,
            "{band:?}"
        );
        assert_eq!(
            (account.shares(), li(account.cash())),
            (vec![1000.0, 4900.0], li(40_979.71))
        );
    }
}

/// Half a share, what a sale of whole shares leaves after an ex-date, is a holding: no band leaves it alone, and its slot
/// is not bought again.
#[test]
fn half_a_share_is_held() {
    let factor = [[1.0], [1.0], [1.0625], [1.0625]];
    let grids = Grids::new(&DAYS, &["600000.SH"], "main", &[[10.0]; 4]).factor(&factor);
    let market = grids.market();
    let mut account = Account::new(&market, 100_000.0, 0, &no_slippage()).unwrap();
    for (t, order) in [(1, 1000.0), (2, -1062.0)] {
        account.begin(t).unwrap();
        account.trade(&[(0, order)]).unwrap();
        account.end().unwrap();
    }
    account.begin(3).unwrap();
    assert_eq!(account.shares(), [0.5]);
    let got = trade_target(&mut account, &target(&[0.5], &[1.0], &[]), None).unwrap();
    assert_eq!((got.len(), account.shares()), (0, vec![0.5]));
}

/// Selling all of it is no resize: the order is sent and refused, as in Python.
#[test]
fn a_holding_without_a_price_is_still_asked_to_be_sold() {
    let grids = Grids::new(&DAYS, &["600000.SH"], "main", &[[10.0], [10.0], [NAN], [NAN]]);
    let market = grids.market();
    let mut account = opened(&market, 100_000.0, &[(0, 1000.0)]);
    let got = trade_target(&mut account, &target(&[0.0], &[0.0], &[]), Some(0.0)).unwrap();
    assert_eq!(told(&got), [vec![refused(0, -INF, None, "no_bar")]]);
}

#[test]
fn a_target_no_engine_may_send_is_an_error() {
    let grids = Grids::new(&DAYS[..2], &["600000.SH", "600004.SH"], "main", &[[10.0, NAN]; 2]);
    let market = grids.market();
    let mut account = Account::new(&market, 100_000.0, 0, &no_slippage()).unwrap();
    let refused = |account: &mut Account<'_>, weights: &[f64], priority: &[f64], backups: &[usize]| {
        trade_target(account, &target(weights, priority, backups), None).unwrap_err()
    };
    let one = [0.5, NAN];
    assert!(matches!(
        refused(&mut account, &one, &[0.0; 2], &[]),
        AccountError::Turn(_)
    ));
    account.begin(1).unwrap();
    assert_eq!(
        refused(&mut account, &[0.5, 0.5], &[1.0; 2], &[]),
        AccountError::NoPrice
    ); // to buy
    assert_eq!(refused(&mut account, &one, &[1.0; 2], &[1]), AccountError::NoPrice); // to stand in
    let orders: [(&[f64], &[f64], &[usize]); 5] = [
        (&[-0.1, NAN], &[0.0; 2], &[]),
        (&[INF, NAN], &[0.0; 2], &[]),
        (&[NAN, NAN], &[0.0; 2], &[2]),
        (&[NAN], &[0.0; 2], &[]),
        (&one, &[0.0; 3], &[]),
    ];
    for (weights, priority, backups) in orders {
        let found = refused(&mut account, weights, priority, backups);
        assert!(
            matches!(found, AccountError::Order(_)),
            "{weights:?} {priority:?} {backups:?}: {found:?}"
        );
    }
    account.trade(&[(0, 100.0)]).unwrap();
    assert!(matches!(
        refused(&mut account, &one, &[0.0; 2], &[]),
        AccountError::Turn(_)
    ));
}

/// On every mix of holdings, weights and priorities drawn here: one call of sells by column, then buys by priority, ties
/// by column and no priority last, and nothing for a stock whose weight is NaN.
#[test]
fn sells_come_first_by_column_then_buys_by_priority() {
    let codes = ["600001.SH", "600002.SH", "600003.SH", "600004.SH"];
    let mut state = 20_261_222_u64;
    let mut draw = |n: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from((state >> 33) % n as u64).unwrap()
    };
    let (mut sold, mut bought) = (0, 0);
    for _ in 0..400 {
        let opens: [f64; 4] = std::array::from_fn(|_| [5.0, 9.5, 10.0, 21.0][draw(4)]);
        let grids = Grids::new(&DAYS[..3], &codes, "main", &[[10.0; 4], [10.0; 4], opens]);
        let held: Vec<(usize, f64)> = (0..4).map(|col| (col, [0.0, 100.0, 200.0, 300.0][draw(4)])).collect();
        let held: Vec<(usize, f64)> = held.into_iter().filter(|&(_, shares)| shares > 0.0).collect();
        let weights: [f64; 4] = std::array::from_fn(|_| [NAN, 0.0, 0.01, 0.2, 0.6][draw(5)]);
        let priority: [f64; 4] = std::array::from_fn(|_| [0.1, 0.5, 0.9, NAN][draw(4)]);
        let market = grids.market();
        let mut account = if held.is_empty() {
            opened(&market, 1e6, &[])
        } else {
            opened(&market, 1e6, &held)
        };
        let calls = trade_target(&mut account, &target(&weights, &priority, &[]), Some(0.0)).unwrap();
        let orders: Vec<&Order> = calls.iter().flatten().collect();
        let rank = |order: &&Order| {
            let priority = if order.side == "sell" { 0.0 } else { priority[order.col] };
            (
                order.side != "sell",
                priority.is_nan(),
                if priority.is_nan() { 0.0 } else { -priority },
                order.col,
            )
        };
        assert!(
            orders.is_sorted_by(|a, b| rank(a) < rank(b)),
            "{weights:?} {priority:?}"
        );
        assert!(orders.iter().all(|order| !weights[order.col].is_nan()));
        assert!(calls.len() <= 2);
        sold += orders.iter().filter(|order| order.side == "sell").count();
        bought += orders.iter().filter(|order| order.side == "buy").count();
    }
    assert!(sold > 100 && bought > 100, "{sold} {bought}");
}
