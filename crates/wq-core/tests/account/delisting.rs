//! An account at the open of a delisting day (tests/account/test_delisting.py), and the treatment each kind gets.

use wq_core::account::{Account, Execution, Market, Treatment, treatment};
use wq_core::panel::Delisted;

use crate::common::market::Grids;
use crate::li;
use crate::orders::no_slippage;

const DAYS: [&str; 5] = ["2024-01-02", "2024-01-03", "2024-01-04", "2024-01-05", "2024-01-08"];
const NAN: f64 = f64::NAN;

/// A trades on the first three days (closes 10, 10.5, 10.5), B every day at 20; A leaves on the last day.
fn grids(kind: &str) -> Grids {
    let open = [[10.0, 20.0], [10.0, 20.0], [10.5, 20.0], [NAN, 20.0], [NAN, 20.0]];
    let close = [[10.0, 20.0], [10.5, 20.0], [10.5, 20.0], [NAN, 20.0], [NAN, 20.0]];
    let mut grids = Grids::new(&DAYS, &["600000.SH", "000001.SZ"], "main", &open).close(&close);
    grids.left(0, DAYS[4], kind, false);
    grids
}

/// The account with the last day open, shares of A bought on day 1; and its cash and equity the evening before, when it
/// still held them.
fn at_the_day<'m>(market: &'m Market<'m>, execution: &Execution, shares: f64) -> (Account<'m>, (f64, f64)) {
    let mut account = Account::new(market, 100_000.0, 0, execution).unwrap();
    for t in 1..4 {
        account.begin(t).unwrap();
        if t == 1 {
            account.trade(&[(0, shares)]).unwrap();
        }
        assert!(account.shares()[0] > 0.0); // day 3 has no bar either, but the day is not yet
        account.end().unwrap();
    }
    let before = (account.cash(), account.equity());
    account.begin(4).unwrap();
    (account, before)
}

/// The shares go, the cash stays, the value leaves the day's equity, and the ledger has one sale without costs at 0
/// (no price is something else) and one delisted row.
#[test]
fn a_write_down_clears_the_holding_and_what_it_was_worth() {
    let grids = grids("forced");
    let market = grids.market();
    let (mut account, before) = at_the_day(&market, &no_slippage(), 1000.0);
    assert_eq!((account.shares(), account.cash()), (vec![0.0, 0.0], before.0));
    assert_eq!(li(account.equity()), li(before.1 - 10_500.0)); // 1,000 shares at the last close, 10.50
    account.end().unwrap();
    let ledger = account.ledger().unwrap();
    let [bought, cleared] = ledger.orders.as_slice() else {
        panic!("{:?}", ledger.orders);
    };
    assert_eq!((bought.forced(), cleared.forced()), (false, true));
    assert_eq!(
        (cleared.row, cleared.col, cleared.side, cleared.day_amount),
        (4, 0, "sell", None)
    );
    assert_eq!(
        (cleared.requested, cleared.shares, cleared.price),
        (1000.0, 1000.0, Some(0.0))
    );
    assert_eq!(
        (crate::money(cleared), crate::outcome(cleared)),
        ([0; 5], ("filled", Some("delist_write_down")))
    );
    let [row] = ledger.delisted.as_slice() else {
        panic!("{:?}", ledger.delisted);
    };
    assert_eq!((row.row, row.col, row.treatment), (4, 0, Treatment::WriteDown));
    assert_eq!((row.shares, row.value, row.cash), (1000.0, 10_500.0, 0.0));
}

#[test]
fn a_merger_is_cashed_at_the_last_close_without_costs_and_counts_as_sold() {
    let grids = grids("merger");
    let market = grids.market();
    let (mut account, before) = at_the_day(&market, &no_slippage(), 1000.0);
    assert_eq!(li(account.cash()), li(before.0 + 10_500.0));
    assert_eq!(li(account.equity()), li(before.1));
    account.end().unwrap();
    assert_eq!(account.ledger().unwrap().daily.last().unwrap().sold, 10_500.0);
}

#[test]
fn a_long_suspension_is_held() {
    let grids = grids("suspension");
    let market = grids.market();
    let (mut account, before) = at_the_day(&market, &no_slippage(), 1000.0);
    account.end().unwrap();
    assert_eq!((account.shares(), account.cash()), (vec![1000.0, 0.0], before.0));
    assert!(account.ledger().unwrap().delisted.is_empty());
}

/// 100.35 shares at 10.50 / 1.0035 = 10.463: 100 × 10.463 + 0.35 × 10.463 = 3.66205, 3.66 yuan to the fen.
#[test]
fn a_fraction_left_by_a_factor_change_after_the_last_bar_is_cashed_to_the_fen() {
    let late = [[1.0, 1.0], [1.0, 1.0], [1.0, 1.0], [1.0035, 1.0], [1.0035, 1.0]];
    let grids = grids("merger").factor(&late);
    let market = grids.market();
    let (mut account, _before) = at_the_day(&market, &no_slippage(), 100.0);
    account.end().unwrap();
    let ledger = account.ledger().unwrap();
    assert_eq!(li(ledger.orders[1].value), li(1_049.96));
    assert!((ledger.delisted[0].value - 1_050.0).abs() < 1e-9); // 100 shares at 10.50
}

#[test]
fn half_a_share_left_is_cleared_too() {
    let bonus = [[1.0, 1.0], [1.0, 1.0], [1.0625, 1.0], [1.0625, 1.0], [1.0625, 1.0]];
    let grids = grids("merger").factor(&bonus);
    let market = grids.market();
    let mut account = Account::new(&market, 100_000.0, 0, &no_slippage()).unwrap();
    for t in 1..4 {
        account.begin(t).unwrap();
        match t {
            1 => assert_eq!(account.trade(&[(0, 1000.0)]).unwrap()[0].shares, 1000.0),
            2 => assert_eq!(account.trade(&[(0, -1062.0)]).unwrap()[0].shares, 1062.0),
            _ => assert_eq!(account.shares()[0], 0.5),
        }
        account.end().unwrap();
    }
    account.begin(4).unwrap();
    assert_eq!(account.shares(), [0.0, 0.0]);
    account.end().unwrap();
    let cleared = account.ledger().unwrap().delisted[0];
    assert_eq!((cleared.shares, cleared.value, li(cleared.cash)), (0.5, 5.25, li(5.25))); // at 10.50
}

#[test]
fn a_write_down_returns_its_recovery() {
    let quarter = Execution {
        failure_recovery: 0.25,
        ..no_slippage()
    };
    let grids = grids("forced");
    let market = grids.market();
    let (account, before) = at_the_day(&market, &quarter, 1000.0);
    assert_eq!(li(account.cash()), li(before.0 + 2_625.0)); // a quarter of 1,000 × 10.50
}

#[test]
fn a_day_the_market_does_not_have_clears_nothing() {
    let mut never = grids("forced");
    never.delistings[0].day = None;
    let mut later = grids("forced");
    later.delistings[0].day = Some(never.dates[4] + 1);
    for grids in [never, later] {
        let market = grids.market();
        let (account, _before) = at_the_day(&market, &no_slippage(), 1000.0);
        assert_eq!(account.shares()[0], 1000.0);
    }
}

/// auto writes down forced and unknown delistings, cashes mergers and holds suspensions; write_down and
/// sell_at_last_close treat every delisting alike, hold holds all; an approximate day always writes down to zero.
#[test]
fn each_kind_gets_its_treatment_under_each_rule() {
    let kinds = [
        ("forced", false),
        ("merger", false),
        ("suspension", false),
        ("unknown", false),
        ("merger", true),
    ];
    let plan = |delisting: &'static str, failure_recovery: f64| {
        let execution = Execution {
            delisting,
            failure_recovery,
            ..Execution::default()
        };
        kinds.map(|(kind, approximate)| {
            let delisted = Delisted {
                col: 0,
                day: Some(0),
                approximate,
                last_bar: None,
                kind: kind.into(),
            };
            treatment(&delisted, &execution)
        })
    };
    let (down, half) = ((Treatment::WriteDown, Some(0.0)), (Treatment::WriteDown, Some(0.5)));
    let (cash, hold) = ((Treatment::Exit, Some(1.0)), (Treatment::Hold, None));
    assert_eq!(plan("auto", 0.0), [down, cash, hold, down, down]);
    assert_eq!(plan("write_down", 0.5), [half, half, hold, half, down]);
    assert_eq!(plan("sell_at_last_close", 0.0), [cash, cash, hold, cash, down]);
    assert_eq!(plan("hold", 0.0), [hold; 5]);
}
