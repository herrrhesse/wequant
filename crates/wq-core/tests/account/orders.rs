//! Orders on hand-written markets (tests/account/test_account.py): the day protocol, ex-dates, T+1, lots, fees, limits,
//! price models and refusals. Every amount is computed by hand.

use wq_core::account::{Account, AccountError, Execution, Order};
use wq_store::Matrix;

use crate::common::market::Grids;
use crate::{li, money, outcome, yuan};

const INF: f64 = f64::INFINITY;
const NAN: f64 = f64::NAN;
const SH: &str = "600000.SH";
const SZ: &str = "000001.SZ";
const STAR: &str = "688001.SH";
const BJ: &str = "830001.BJ";
const JAN: [&str; 3] = ["2024-01-02", "2024-01-03", "2024-01-04"];

/// The costs below leave slippage out.
pub fn no_slippage() -> Execution {
    Execution {
        slippage_bps: 0.0,
        ..Execution::default()
    }
}

/// One stock of the main board with these prices.
fn one(dates: &[&str], prices: &[f64]) -> Grids {
    let rows: Vec<[f64; 1]> = prices.iter().map(|&price| [price]).collect();
    Grids::new(dates, &[SH], "main", &rows)
}

fn column<const N: usize>(values: [f64; N]) -> [[f64; 1]; N] {
    values.map(|value| [value])
}

/// An account with day 1 open; the market must outlive it.
macro_rules! open {
    ($account:ident, $grids:expr, $cash:expr) => {
        open!($account, $grids, $cash, no_slippage());
    };
    ($account:ident, $grids:expr, $cash:expr, $execution:expr) => {
        let grids = $grids;
        let market = grids.market();
        let mut $account = Account::new(&market, $cash, 0, &$execution).unwrap();
        $account.begin(1).unwrap();
    };
}

/// The next day, after closing this one; what closing said the equity is.
fn next(account: &mut Account<'_>) -> f64 {
    let equity = account.end().unwrap();
    account.begin(account.row() + 1).unwrap();
    equity
}

fn trade(account: &mut Account<'_>, batch: &[(usize, f64)]) -> Vec<Order> {
    account.trade(batch).unwrap().to_vec()
}

#[test]
fn an_ex_date_scales_the_shares_and_leaves_the_equity() {
    let grids = || {
        let dates = ["2023-12-28", "2023-12-29", "2024-01-02"];
        one(&dates, &[20.0, 20.0, 10.0]).factor(&column([1.0, 1.0, 2.0]))
    };
    open!(account, grids(), 30_000.0);
    let got = trade(&mut account, &[(0, 1000.0)]);
    assert_eq!(money(&got[0]), yuan([20_000.0, 6.0, 0.0, 0.20, 0.0]));
    assert_eq!(li(account.cash()), li(9_993.80));
    assert_eq!(li(next(&mut account)), li(29_993.80));
    assert_eq!((account.shares()[0], account.sellable()[0]), (2000.0, 2000.0));
    assert_eq!((li(account.equity()), account.values()[0]), (li(29_993.80), 20_000.0));
    let got = trade(&mut account, &[(0, 500.0), (0, -300.0)]);
    assert_eq!(money(&got[1]), yuan([3_000.0, 5.0, 1.50, 0.03, 0.0]));
    assert_eq!(money(&got[0]), yuan([5_000.0, 5.0, 0.0, 0.05, 0.0]));
    assert_eq!((account.shares()[0], account.sellable()[0]), (2200.0, 1700.0));
    assert_eq!(li(account.cash()), li(7_982.22));
    assert_eq!((li(account.equity()), account.values()[0]), (li(29_993.80), 22_000.0)); // a trade leaves the equity
    assert_eq!(li(account.end().unwrap()), li(29_982.22));

    open!(swapped, grids(), 30_000.0); // the order of a batch does not matter: sells go first
    trade(&mut swapped, &[(0, 1000.0)]);
    next(&mut swapped);
    trade(&mut swapped, &[(0, -300.0), (0, 500.0)]);
    assert_eq!((swapped.shares()[0], swapped.sellable()[0]), (2200.0, 1700.0));
    assert_eq!(li(swapped.cash()), li(7_982.22));
}

#[test]
fn shares_bought_today_cannot_be_sold_today() {
    let flat = || one(&JAN, &[10.0; 3]);
    open!(account, flat(), 100_000.0);
    trade(&mut account, &[(0, 1000.0)]);
    assert_eq!(li(account.cash()), li(89_994.90));
    next(&mut account);
    trade(&mut account, &[(0, 500.0)]);
    assert_eq!((li(account.cash()), account.sellable()[0]), (li(84_989.85), 1000.0));
    let got = trade(&mut account, &[(0, -INF)]);
    assert_eq!((outcome(&got[0]), got[0].shares), (("partial", Some("t1")), 1000.0));
    assert_eq!(
        (li(account.cash()), account.shares()[0], account.sellable()[0]),
        (li(94_979.75), 500.0, 0.0)
    );
    let got = trade(&mut account, &[(0, -100.0)]);
    assert_eq!(outcome(&got[0]), ("rejected", Some("t1"))); // only today's shares are left
    assert_eq!(li(account.end().unwrap()), li(99_979.75));

    open!(batch, flat(), 100_000.0); // within a batch the sell comes first, so all of the old shares go
    trade(&mut batch, &[(0, 1000.0)]);
    next(&mut batch);
    let got = trade(&mut batch, &[(0, 500.0), (0, -INF)]);
    assert_eq!(
        (outcome(&got[0]), outcome(&got[1])),
        (("filled", None), ("filled", None))
    );
    assert_eq!((li(batch.cash()), batch.shares()[0]), (li(94_979.75), 500.0));

    open!(exact, flat(), 100_000.0); // asking for no more than the old shares is no T+1 matter
    trade(&mut exact, &[(0, 1000.0)]);
    next(&mut exact);
    trade(&mut exact, &[(0, 500.0)]);
    let got = trade(&mut exact, &[(0, -1000.0)]);
    assert_eq!((outcome(&got[0]), got[0].shares), (("filled", None), 1000.0));
}

#[test]
fn a_stock_without_a_bar_is_held_at_its_last_close_through_an_ex_date() {
    let dates = [
        "2024-01-02",
        "2024-01-03",
        "2024-01-04",
        "2024-01-05",
        "2024-01-08",
        "2024-01-09",
    ];
    let grids = one(&dates, &[5.0, 5.0, NAN, NAN, NAN, 3.0])
        .close(&column([5.0, 5.0, NAN, NAN, NAN, 2.6]))
        .factor(&column([1.0, 1.0, 1.0, 2.0, 2.0, 2.0]));
    open!(account, grids, 1_000.0);
    let got = trade(&mut account, &[(0, 100.0)]);
    assert_eq!(money(&got[0]), yuan([500.0, 5.0, 0.0, 0.01, 0.0]));
    for shares in [100.0, 200.0, 200.0] {
        assert_eq!(li(next(&mut account)), li(994.99));
        assert_eq!((account.shares()[0], account.values()[0]), (shares, 500.0));
    }
    assert_eq!(li(next(&mut account)), li(994.99));
    assert_eq!(li(account.end().unwrap()), li(1_014.99));
    let held = &account.ledger().unwrap().positions;
    let held: Vec<(f64, f64)> = held.iter().map(|held| (held.shares, held.value)).collect();
    assert_eq!(
        held,
        [
            (100.0, 500.0),
            (100.0, 500.0),
            (200.0, 500.0),
            (200.0, 500.0),
            (200.0, 520.0)
        ]
    );
}

/// Whole lots and the odd remainder sell as whole shares; only a sale of everything takes the fraction, its value half
/// up to the fen, and shares an inexact factor leaves are not snapped to a whole number.
#[test]
fn a_fraction_is_sold_only_with_the_whole_position() {
    let bonus = || one(&JAN, &[10.0, 10.0, 10.01]).factor(&column([1.0, 1.0, 1.0625]));
    open!(account, bonus(), 20_000.0);
    trade(&mut account, &[(0, 1000.0)]);
    next(&mut account);
    assert_eq!(account.shares()[0], 1062.5);
    let got = trade(&mut account, &[(0, -1000.0), (0, -62.0), (0, -INF)]);
    assert_eq!(money(&got[0]), yuan([10_010.0, 5.0, 5.01, 0.10, 0.0]));
    assert_eq!(money(&got[1]), yuan([620.62, 5.0, 0.31, 0.01, 0.0]));
    assert_eq!((money(&got[2]), got[2].shares), (yuan([5.01, 0.0, 0.0, 0.0, 0.0]), 0.5)); // no fee without a share
    assert!(got.iter().all(|order| outcome(order) == ("filled", None)));
    assert_eq!((li(account.cash()), account.shares()[0]), (li(20_615.10), 0.0));

    open!(alone, bonus(), 20_000.0);
    trade(&mut alone, &[(0, 1000.0)]);
    next(&mut alone);
    let got = trade(&mut alone, &[(0, -1062.0)]);
    assert_eq!(
        (money(&got[0]), got[0].shares),
        (yuan([10_630.62, 5.0, 5.32, 0.11, 0.0]), 1062.0)
    );
    assert_eq!((li(alone.cash()), alone.shares()[0]), (li(20_615.09), 0.5));

    open!(
        inexact,
        one(&JAN, &[10.0; 3]).factor(&column([1.1, 1.1, 1.21])),
        20_000.0
    );
    trade(&mut inexact, &[(0, 1000.0)]);
    next(&mut inexact);
    let held = inexact.shares()[0];
    assert!(held == 1000.0 * (1.21 / 1.1) && held != 1100.0);
    let got = trade(&mut inexact, &[(0, -1100.0)]); // covers the position: all of it goes
    assert_eq!((got[0].shares, inexact.shares()[0]), (held, 0.0));
    assert_eq!(money(&got[0]), yuan([11_000.0, 5.0, 5.50, 0.11, 0.0]));
}

#[test]
fn a_sale_that_cannot_pay_its_costs_is_rejected() {
    open!(account, one(&JAN, &[0.05, 0.05, 0.04]), 10.0);
    trade(&mut account, &[(0, 1000.0)]);
    assert_eq!(account.cash(), 0.0);
    next(&mut account);
    let got = trade(&mut account, &[(0, -INF)]);
    assert_eq!(
        (outcome(&got[0]), got[0].price),
        (("rejected", Some("cash")), Some(0.04))
    );
    assert_eq!(
        (account.cash(), account.shares()[0], account.sellable()[0]),
        (0.0, 100.0, 100.0)
    );
}

/// 100 shares at 0.05 are 5 yuan: a buy without costs may take the last fen, and a sale whose commission is all it
/// brings goes through.
#[test]
fn cash_may_come_to_exactly_nothing() {
    let free = Execution {
        commission_rate: 0.0,
        min_commission: 0.0,
        ..no_slippage()
    };
    open!(all_in, one(&JAN, &[0.05; 3]), 5.0, free);
    let got = trade(&mut all_in, &[(0, 100.0)]);
    assert_eq!((outcome(&got[0]), all_in.cash()), (("filled", None), 0.0));

    open!(sold, one(&JAN, &[0.05; 3]), 10.0); // 5 yuan and the least commission, 5
    trade(&mut sold, &[(0, 100.0)]);
    assert_eq!(sold.cash(), 0.0);
    next(&mut sold);
    let got = trade(&mut sold, &[(0, -INF)]);
    assert_eq!((outcome(&got[0]), got[0].value), (("filled", None), 5.0));
    assert_eq!((sold.cash(), sold.shares()[0]), (0.0, 0.0));
}

/// Nothing fills on a row where nothing traded, though it has prices, nor at a price of 0.
#[test]
fn a_day_without_trades_or_without_an_open_has_no_bar() {
    let mut grids = one(&JAN, &[10.0; 3]);
    grids.traded = Matrix::new(3, 1, vec![true, false, true]);
    open!(idle, grids, 100_000.0);
    open!(zero, one(&JAN, &[10.0, 0.0, 10.0]), 100_000.0);
    for account in [&mut idle, &mut zero] {
        let got = trade(account, &[(0, 100.0)]);
        assert_eq!((outcome(&got[0]), got[0].price), (("rejected", Some("no_bar")), None));
    }
}

/// 0.1% the last day before the cut of 2023-08-28, 0.05% from then on.
#[test]
fn the_stamp_tax_is_the_one_in_force_on_the_day_of_the_sale() {
    for (dates, stamp_tax) in [
        (["2023-08-23", "2023-08-24", "2023-08-25"], 10.0),
        (["2023-08-24", "2023-08-25", "2023-08-28"], 5.0),
    ] {
        open!(account, one(&dates, &[10.0; 3]), 20_000.0);
        trade(&mut account, &[(0, 1000.0)]);
        next(&mut account);
        let got = trade(&mut account, &[(0, -INF)]);
        assert_eq!(money(&got[0]), yuan([10_000.0, 5.0, stamp_tax, 0.10, 0.0]));
        assert_eq!(li(account.cash()), li(9_994.90 + 10_000.0 - 5.10 - stamp_tax));
    }
}

#[test]
fn slippage_is_a_cost_and_leaves_the_price_and_the_limits() {
    let tight = || one(&JAN, &[41.15, 41.15, 41.11]).limits(&column([41.16; 3]), &column([41.10; 3]));
    open!(account, tight(), 20_000.0, Execution::default()); // fills a tick inside each limit
    let got = trade(&mut account, &[(0, 300.0)]);
    assert_eq!(money(&got[0]), yuan([12_345.0, 5.0, 0.0, 0.12, 12.35])); // 12.345 yuan, half up
    assert_eq!((got[0].price, li(account.cash())), (Some(41.15), li(7_637.53)));
    next(&mut account);
    let got = trade(&mut account, &[(0, -INF)]);
    assert_eq!(money(&got[0]), yuan([12_333.0, 5.0, 6.17, 0.12, 12.33])); // 12.333 yuan
    assert_eq!((got[0].price, li(account.cash())), (Some(41.11), li(19_946.91)));
    let more = Execution {
        slippage_bps: 25.0,
        ..Execution::default()
    };
    open!(configured, tight(), 20_000.0, more);
    let got = trade(&mut configured, &[(0, 300.0)]);
    assert_eq!(money(&got[0]), yuan([12_345.0, 5.0, 0.0, 0.12, 30.86])); // 30.8625 yuan
}

#[test]
fn cash_cuts_a_buy_to_the_largest_lot_it_pays_for() {
    open!(exact, one(&JAN, &[10.0; 3]), 10_005.10);
    let got = trade(&mut exact, &[(0, 1000.0)]);
    assert_eq!((outcome(&got[0]), exact.cash()), (("filled", None), 0.0));
    open!(short, one(&JAN, &[10.0; 3]), 10_005.09);
    let got = trade(&mut short, &[(0, 1000.0)]);
    assert_eq!((outcome(&got[0]), got[0].shares), (("partial", Some("cash")), 900.0));
    assert_eq!(money(&got[0]), yuan([9_000.0, 5.0, 0.0, 0.09, 0.0]));
    assert_eq!(li(short.cash()), li(1_000.0));
    open!(poor, one(&JAN, &[10.0; 3]), 1_005.0); // a fen short of one lot and its costs
    let got = trade(&mut poor, &[(0, 100.0)]);
    assert_eq!(
        (outcome(&got[0]), li(poor.cash())),
        (("rejected", Some("cash")), li(1_005.0))
    );
}

/// STAR lots step by one share above 200: cash cuts a buy to 249, not to a hundred.
#[test]
fn a_star_buy_steps_by_one_share() {
    let star = || Grids::new(&JAN, &[STAR], "star", &[[50.0]; 3]);
    open!(exact, star(), 12_505.13);
    let got = trade(&mut exact, &[(0, 250.0)]);
    assert_eq!((outcome(&got[0]), exact.cash()), (("filled", None), 0.0));
    open!(short, star(), 12_505.12);
    let got = trade(&mut short, &[(0, 250.0)]);
    assert_eq!((outcome(&got[0]), got[0].shares), (("partial", Some("cash")), 249.0));
    assert_eq!(money(&got[0]), yuan([12_450.0, 5.0, 0.0, 0.12, 0.0]));
    assert_eq!(li(short.cash()), li(50.0));
}

#[test]
fn a_sale_pays_for_a_buy_of_the_same_batch() {
    open!(
        account,
        Grids::new(&JAN, &[SH, SZ], "main", &[[10.0, 10.0]; 3]),
        10_100.0
    );
    trade(&mut account, &[(0, 1000.0)]);
    assert_eq!(li(account.cash()), li(94.90));
    next(&mut account);
    let got = trade(&mut account, &[(1, 500.0), (0, -INF)]);
    assert_eq!(money(&got[1]), yuan([10_000.0, 5.0, 5.0, 0.10, 0.0]));
    assert_eq!(
        (money(&got[0]), got[0].shares),
        (yuan([5_000.0, 5.0, 0.0, 0.05, 0.0]), 500.0)
    );
    assert_eq!(li(account.cash()), li(5_079.75));
}

/// No buy at the up limit, no sell at the down limit; one tick inside both fill, and the other side always trades.
#[test]
fn a_limit_stops_its_own_side_only() {
    for (sell_at, buy_at, reasons) in [
        (9.0, 11.0, [Some("limit_down"), Some("limit_up"), None, None]),
        (9.01, 10.99, [None; 4]),
    ] {
        let grids = Grids::new(
            &JAN,
            &[SH, SZ],
            "main",
            &[[10.0, 10.0], [10.0, 10.0], [sell_at, buy_at]],
        )
        .limits(&[[11.0, 11.0]; 3], &[[9.0, 9.0]; 3]);
        open!(account, grids, 100_000.0);
        trade(&mut account, &[(0, 1000.0), (1, 1000.0)]);
        next(&mut account);
        let got = trade(&mut account, &[(0, -INF), (1, 100.0), (0, 100.0), (1, -INF)]);
        assert_eq!(got.iter().map(|order| outcome(order).1).collect::<Vec<_>>(), reasons);
        let prices: Vec<Option<f64>> = got.iter().map(|order| order.price).collect();
        assert_eq!(prices, [Some(sell_at), Some(buy_at), Some(sell_at), Some(buy_at)]);
        assert_eq!(
            account.shares(),
            if reasons[0].is_some() {
                [1100.0, 0.0]
            } else {
                [100.0, 100.0]
            }
        );
    }
}

#[test]
fn the_close_model_fills_at_the_close() {
    let grids = || {
        one(&JAN[..2], &[10.0, 11.0])
            .close(&column([10.0, 10.5]))
            .limits(&column([11.0; 2]), &column([9.0; 2]))
    };
    let close = Execution {
        price: "close",
        ..no_slippage()
    };
    open!(account, grids(), 20_000.0, close);
    let got = trade(&mut account, &[(0, 1000.0)]);
    assert_eq!(
        (money(&got[0]), got[0].price),
        (yuan([10_500.0, 5.0, 0.0, 0.11, 0.0]), Some(10.5))
    );
    assert_eq!(li(account.end().unwrap()), li(19_994.89));
    open!(at_open, grids(), 20_000.0);
    let got = trade(&mut at_open, &[(0, 1000.0)]);
    assert_eq!(
        (outcome(&got[0]), got[0].price),
        (("rejected", Some("limit_up")), Some(11.0))
    );
    assert_eq!(at_open.cash(), 20_000.0);
}

/// The STAR board has no lot rule before 2019-07-22, the Beijing exchange none at all; a stock without a bar needs none.
#[test]
fn a_rule_not_in_force_yet_stops_the_batch_before_anything_fills() {
    let dates = ["2019-07-18", "2019-07-19"];
    let early = |prices: [f64; 2]| Grids::new(&dates, &[SH, STAR], "main", &[[10.0, 30.0], prices]).board(1, "star");
    open!(account, early([10.0, 30.0]), 100_000.0);
    let refused = account.trade(&[(0, 100.0), (1, 200.0)]).unwrap_err();
    assert_eq!(
        refused,
        AccountError::NoRule("no lot rule for star on 2019-07-19".into())
    );
    assert_eq!((account.cash(), account.shares()), (100_000.0, vec![0.0, 0.0]));
    account.end().unwrap();
    assert!(account.ledger().unwrap().orders.is_empty());

    open!(suspended, early([10.0, NAN]), 100_000.0);
    let got = trade(&mut suspended, &[(0, 100.0), (1, 200.0)]);
    assert_eq!(
        (outcome(&got[0]), outcome(&got[1])),
        (("filled", None), ("rejected", Some("no_bar")))
    );
    assert_eq!(got[1].price, None);

    open!(
        beijing,
        Grids::new(&JAN, &[SH, BJ], "main", &[[10.0; 2]; 3]).board(1, "bse"),
        100_000.0
    );
    assert!(matches!(
        beijing.trade(&[(0, 100.0), (1, 100.0)]),
        Err(AccountError::NoRule(_))
    ));
    assert_eq!((beijing.cash(), beijing.shares()), (100_000.0, vec![0.0, 0.0]));
}

#[test]
fn the_first_check_an_order_fails_names_the_reason() {
    open!(blank, one(&JAN[..2], &[10.0, NAN]), 100_000.0);
    let got = trade(&mut blank, &[(0, -100.0), (0, 100.0)]);
    assert_eq!(
        (outcome(&got[0]), got[0].price),
        (("rejected", Some("no_position")), None)
    );
    assert_eq!(outcome(&got[1]), ("rejected", Some("no_bar")));
    let capped = one(&JAN[..2], &[10.0, 11.0]).limits(&column([11.0; 2]), &column([9.0; 2]));
    open!(capped, capped, 100.0); // the cash would not do either
    assert_eq!(
        outcome(&trade(&mut capped, &[(0, 1000.0)])[0]),
        ("rejected", Some("limit_up"))
    );
    let unknown = one(&JAN[..2], &[10.0; 2]).limits(&column([NAN; 2]), &column([NAN; 2]));
    open!(unknown, unknown, 100_000.0);
    assert_eq!(
        outcome(&trade(&mut unknown, &[(0, 100.0)])[0]),
        ("rejected", Some("limit_unknown"))
    );
    open!(odd, one(&JAN[..2], &[10.0; 2]), 1.0);
    let got = trade(&mut odd, &[(0, 99.0), (0, 0.5)]);
    assert_eq!(got.len(), 2);
    assert!(
        got.iter()
            .all(|order| order.side == "buy" && outcome(order) == ("rejected", Some("lot")))
    );
}

#[test]
fn an_order_carries_the_stock_s_traded_amount_of_the_day() {
    let mut grids = Grids::new(&JAN[..2], &[SH, SZ], "main", &[[10.0; 2]; 2]);
    grids.amount.set(1, 0, 123_456.78);
    open!(account, grids, 100_000.0);
    let got = trade(&mut account, &[(0, 100.0), (1, 100.0)]);
    assert_eq!((got[0].day_amount, got[1].day_amount), (Some(123_456.78), None));
}

#[test]
fn a_call_out_of_turn_is_an_error() {
    let grids = one(&JAN, &[10.0; 3]);
    let market = grids.market();
    let mut account = Account::new(&market, 100_000.0, 0, &no_slippage()).unwrap();
    let turn = |refused: Option<AccountError>| assert!(matches!(refused, Some(AccountError::Turn(_))), "{refused:?}");
    turn(account.trade(&[(0, 100.0)]).err());
    turn(account.end().err());
    turn(account.begin(2).err());
    account.begin(1).unwrap();
    turn(account.begin(1).err());
    turn(account.begin(2).err());
    turn(account.ledger().err());
    account.end().unwrap();
    account.begin(2).unwrap();
    account.end().unwrap();
    turn(account.begin(3).err()); // the market has no such day
}

#[test]
fn an_order_no_engine_may_send_is_an_error() {
    open!(account, one(&JAN, &[10.0; 3]), 100_000.0);
    for order in [(1, 100.0), (0, NAN), (0, 0.0), (0, INF)] {
        assert!(
            matches!(account.trade(&[order]), Err(AccountError::Order(_))),
            "{order:?}"
        );
    }
    assert_eq!(account.cash(), 100_000.0);
}

#[test]
fn cash_is_a_positive_whole_number_of_fen_of_at_most_1e12_yuan() {
    let grids = one(&JAN, &[10.0; 3]);
    let market = grids.market();
    let open = |cash: f64| Account::new(&market, cash, 0, &no_slippage()).map(|account| account.cash());
    assert_eq!((open(0.01), open(1e12)), (Ok(0.01), Ok(1e12)));
    for cash in [1000.001, 0.0, -1.0, NAN, INF, 1e12 + 0.01] {
        assert!(matches!(open(cash), Err(AccountError::Cash(_))), "{cash}");
    }
}

/// 1e13 shares bought for a fen each: sold at 100 yuan they are 9e14 yuan, which i64 厘 still hold (up to 9.2e15), and
/// at 100,000 yuan 1e18, which they do not.
#[test]
fn money_beyond_what_i64_holds_is_an_error_not_a_wrong_number() {
    open!(account, one(&JAN, &[0.01, 0.01, 100.0]), 1e12);
    trade(&mut account, &[(0, 1e13)]);
    next(&mut account);
    let got = trade(&mut account, &[(0, -9e12)]);
    assert_eq!(
        (outcome(&got[0]), li(got[0].value)),
        (("filled", None), 900_000_000_000_000_000)
    );
    open!(beyond, one(&JAN, &[0.01, 0.01, 100_000.0]), 1e12);
    trade(&mut beyond, &[(0, 1e13)]);
    next(&mut beyond);
    assert_eq!(beyond.trade(&[(0, -INF)]).err(), Some(AccountError::Overflow));
}

#[test]
fn a_delisting_beyond_what_i64_holds_is_an_error_too() {
    let dates = ["2024-01-02", "2024-01-03", "2024-01-04", "2024-01-05"];
    let mut grids = one(&dates, &[0.01, 0.01, 100_000.0, NAN]);
    grids.left(0, "2024-01-05", "merger", false);
    open!(account, grids, 1e12);
    trade(&mut account, &[(0, 1e13)]);
    next(&mut account);
    account.end().unwrap();
    assert_eq!(account.begin(3), Err(AccountError::Overflow));
}
