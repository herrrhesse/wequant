//! The golden run: three stocks, 20 days and 19 orders under the packaged rules, every number computed by hand.

use wq_core::account::{Account, Execution, Market};
use wq_rules::limits::{Bar, price_limit};
use wq_rules::{Board, RuleBook};
use wq_store::date::parse_iso;

use crate::market::Grids;
use crate::{li, money, outcome, yuan};

const INF: f64 = f64::INFINITY;
const NAN: f64 = f64::NAN;
/// 600000.SH, 000001.SZ and 688001.SH (STAR).
const A: usize = 0;
const B: usize = 1;
const C: usize = 2;
const CODES: [&str; 3] = ["600000.SH", "000001.SZ", "688001.SH"];

const DAYS: [&str; 20] = [
    "2024-03-01",
    "2024-03-04",
    "2024-03-05",
    "2024-03-06",
    "2024-03-07",
    "2024-03-08",
    "2024-03-11",
    "2024-03-12",
    "2024-03-13",
    "2024-03-14",
    "2024-03-15",
    "2024-03-18",
    "2024-03-19",
    "2024-03-20",
    "2024-03-21",
    "2024-03-22",
    "2024-03-25",
    "2024-03-26",
    "2024-03-27",
    "2024-03-28",
];

/// A day without a bar.
const NONE: [f64; 3] = [NAN; 3];
/// Open, close and preclose of each stock on d1..d20.
const BARS: [[[f64; 3]; 3]; 20] = [
    [[10.0, 10.0, 10.0], [8.0, 8.0, 8.0], [50.0, 50.0, 50.0]],
    [[10.0, 10.1, 10.0], [8.0, 8.1, 8.0], [50.0, 50.5, 50.0]],
    [[10.2, 10.3, 10.1], [8.1, 8.1, 8.1], [50.6, 51.0, 50.5]],
    [[10.4, 10.5, 10.3], [8.1, 8.2, 8.1], NONE],
    [[11.55, 11.55, 10.5], [8.2, 8.2, 8.2], NONE],
    [[7.7, 7.8, 7.7], [8.2, 8.2, 8.2], NONE],
    [[7.8, 7.8, 7.8], [7.38, 7.38, 8.2], NONE],
    [[7.9, 8.58, 7.8], [7.0, 7.1, 7.38], [41.0, 41.5, 40.8]],
    [[8.6, 8.7, 8.58], [7.1, 7.1, 7.1], [41.6, 41.8, 41.5]],
    [[8.7, 8.8, 8.7], [7.1, 7.1, 7.1], [41.8, 42.0, 41.8]],
    [[8.8, 8.9, 8.8], [7.2, 7.2, 7.1], [42.0, 42.2, 42.0]],
    [[8.9, 9.0, 8.9], [7.3, 7.3, 7.2], [42.2, 42.4, 42.2]],
    [[9.0, 9.1, 9.0], [7.3, 7.3, 7.3], [42.4, 42.6, 42.4]],
    [[9.1, 9.2, 9.1], [7.3, 7.3, NAN], [42.6, 42.8, 42.6]],
    [[9.2, 9.3, 9.2], [7.3, 7.3, 7.3], [42.8, 43.0, 42.8]],
    [[9.3, 9.3, 9.3], [7.3, 7.3, 7.3], [43.0, 43.2, 43.0]],
    [[9.3, 9.3, 9.3], [7.3, 7.3, 7.3], [43.2, 42.5, 43.2]],
    [[9.3, 9.3, 9.3], [7.3, 7.3, 7.3], [40.0, 40.2, 40.0]],
    [[9.3, 9.3, 9.3], [7.3, 7.3, 7.3], [40.2, 40.4, 40.2]],
    [[9.3, 9.3, 9.3], [7.3, 7.3, 7.3], [40.4, 40.6, 40.4]],
];
/// Stock, and the day from which its factor is this one: an ex-date of A on day 6, of C on days 5 and 18.
const FACTORS: [(usize, usize, f64); 3] = [(A, 6, 1.5), (C, 5, 1.25), (C, 18, 1.328_125)];

/// The stocks and quantities of one call.
type Call = &'static [(usize, f64)];
/// The calls of each day d1..d20.
const CALLS: &[(usize, &[Call])] = &[
    (2, &[&[(A, 10_000.0), (B, 300.0), (C, 150.0), (C, 250.0)]]),
    (5, &[&[(A, 1000.0)]]),
    (6, &[&[(C, -INF)]]),
    (7, &[&[(B, -INF)]]),
    (8, &[&[(B, -INF), (A, 100.0)]]),
    (9, &[&[(C, -100.0), (C, -INF)]]),
    (10, &[&[(A, -5050.0)]]),
    (11, &[&[(B, 1000.0)], &[(B, -INF)]]),
    (12, &[&[(B, -INF)]]),
    (13, &[&[(C, 30_000.0)]]),
    (14, &[&[(B, 100.0)]]),
    (15, &[&[(A, -INF)]]),
    (16, &[&[(A, -INF)]]),
];

/// Day, stock, side, requested, status, price, shares, [value, commission, stamp tax, transfer fee], reason.
type Expected = (
    usize,
    usize,
    &'static str,
    f64,
    &'static str,
    Option<f64>,
    f64,
    [f64; 4],
    Option<&'static str>,
);
const ORDERS: &[Expected] = &[
    (
        2,
        A,
        "buy",
        10_000.0,
        "filled",
        Some(10.0),
        10_000.0,
        [100_000.0, 30.0, 0.0, 1.0],
        None,
    ),
    (
        2,
        B,
        "buy",
        300.0,
        "filled",
        Some(8.0),
        300.0,
        [2400.0, 5.0, 0.0, 0.02],
        None,
    ),
    (
        2,
        C,
        "buy",
        150.0,
        "rejected",
        Some(50.0),
        0.0,
        [0.0, 0.0, 0.0, 0.0],
        Some("lot"),
    ),
    (
        2,
        C,
        "buy",
        250.0,
        "filled",
        Some(50.0),
        250.0,
        [12_500.0, 5.0, 0.0, 0.13],
        None,
    ),
    (
        5,
        A,
        "buy",
        1000.0,
        "rejected",
        Some(11.55),
        0.0,
        [0.0, 0.0, 0.0, 0.0],
        Some("limit_up"),
    ),
    (
        6,
        C,
        "sell",
        INF,
        "rejected",
        None,
        0.0,
        [0.0, 0.0, 0.0, 0.0],
        Some("no_bar"),
    ),
    (
        7,
        B,
        "sell",
        INF,
        "rejected",
        Some(7.38),
        0.0,
        [0.0, 0.0, 0.0, 0.0],
        Some("limit_down"),
    ),
    (
        8,
        B,
        "sell",
        INF,
        "filled",
        Some(7.0),
        300.0,
        [2100.0, 5.0, 1.05, 0.02],
        None,
    ),
    (
        8,
        A,
        "buy",
        100.0,
        "filled",
        Some(7.9),
        100.0,
        [790.0, 5.0, 0.0, 0.01],
        None,
    ),
    (
        9,
        C,
        "sell",
        100.0,
        "rejected",
        Some(41.6),
        0.0,
        [0.0, 0.0, 0.0, 0.0],
        Some("lot"),
    ),
    (
        9,
        C,
        "sell",
        INF,
        "filled",
        Some(41.6),
        312.5,
        [13_000.0, 5.0, 6.49, 0.13],
        None,
    ),
    (
        10,
        A,
        "sell",
        5050.0,
        "filled",
        Some(8.7),
        5000.0,
        [43_500.0, 13.05, 21.75, 0.44],
        None,
    ),
    (
        11,
        B,
        "buy",
        1000.0,
        "filled",
        Some(7.2),
        1000.0,
        [7200.0, 5.0, 0.0, 0.07],
        None,
    ),
    (
        11,
        B,
        "sell",
        INF,
        "rejected",
        Some(7.2),
        0.0,
        [0.0, 0.0, 0.0, 0.0],
        Some("t1"),
    ),
    (
        12,
        B,
        "sell",
        INF,
        "filled",
        Some(7.3),
        1000.0,
        [7300.0, 5.0, 3.65, 0.07],
        None,
    ),
    (
        13,
        C,
        "buy",
        30_000.0,
        "partial",
        Some(42.4),
        22_231.0,
        [942_594.4, 282.78, 0.0, 9.43],
        Some("cash"),
    ),
    (
        14,
        B,
        "buy",
        100.0,
        "rejected",
        Some(7.3),
        0.0,
        [0.0, 0.0, 0.0, 0.0],
        Some("limit_unknown"),
    ),
    (
        15,
        A,
        "sell",
        INF,
        "filled",
        Some(9.2),
        10_100.0,
        [92_920.0, 27.88, 46.46, 0.93],
        None,
    ),
    (
        16,
        A,
        "sell",
        INF,
        "rejected",
        Some(9.3),
        0.0,
        [0.0, 0.0, 0.0, 0.0],
        Some("no_position"),
    ),
];

/// Equity, cash, bought and sold of d1..d20.
const DAILY: [[f64; 4]; 20] = [
    [1_000_000.0, 1_000_000.0, 0.0, 0.0],
    [1_001_113.85, 885_058.85, 114_900.0, 0.0],
    [1_003_238.85, 885_058.85, 0.0, 0.0],
    [1_005_268.85, 885_058.85, 0.0, 0.0],
    [1_015_768.85, 885_058.85, 0.0, 0.0],
    [1_017_268.85, 885_058.85, 0.0, 0.0],
    [1_017_022.85, 885_058.85, 0.0, 0.0],
    [1_028_884.52, 886_357.77, 790.0, 2100.0],
    [1_030_716.15, 899_346.15, 0.0, 13_000.0],
    [1_031_690.91, 942_810.91, 0.0, 43_500.0],
    [1_032_695.84, 935_605.84, 7200.0, 0.0],
    [1_033_797.12, 942_897.12, 0.0, 7300.0],
    [1_038_961.11, 10.51, 942_594.4, 0.0],
    [1_044_417.31, 10.51, 0.0, 0.0],
    [1_048_788.24, 92_855.24, 0.0, 92_920.0],
    [1_053_234.44, 92_855.24, 0.0, 0.0],
    [1_037_672.74, 92_855.24, 0.0, 0.0],
    [1_042_396.827_5, 92_855.24, 0.0, 0.0],
    [1_047_120.915, 92_855.24, 0.0, 0.0],
    [1_051_845.002_5, 92_855.24, 0.0, 0.0],
];

/// Stock, shares and value.
type Held = (usize, f64, f64);
/// The holdings at the close of each day.
const POSITIONS: &[(usize, &[Held])] = &[
    (2, &[(A, 10_000.0, 101_000.0), (B, 300.0, 2430.0), (C, 250.0, 12_625.0)]),
    (3, &[(A, 10_000.0, 103_000.0), (B, 300.0, 2430.0), (C, 250.0, 12_750.0)]),
    (4, &[(A, 10_000.0, 105_000.0), (B, 300.0, 2460.0), (C, 250.0, 12_750.0)]),
    (5, &[(A, 10_000.0, 115_500.0), (B, 300.0, 2460.0), (C, 312.5, 12_750.0)]),
    (6, &[(A, 15_000.0, 117_000.0), (B, 300.0, 2460.0), (C, 312.5, 12_750.0)]),
    (7, &[(A, 15_000.0, 117_000.0), (B, 300.0, 2214.0), (C, 312.5, 12_750.0)]),
    (8, &[(A, 15_100.0, 129_558.0), (C, 312.5, 12_968.75)]),
    (9, &[(A, 15_100.0, 131_370.0)]),
    (10, &[(A, 10_100.0, 88_880.0)]),
    (11, &[(A, 10_100.0, 89_890.0), (B, 1000.0, 7200.0)]),
    (12, &[(A, 10_100.0, 90_900.0)]),
    (13, &[(A, 10_100.0, 91_910.0), (C, 22_231.0, 947_040.6)]),
    (14, &[(A, 10_100.0, 92_920.0), (C, 22_231.0, 951_486.8)]),
    (15, &[(C, 22_231.0, 955_933.0)]),
    (16, &[(C, 22_231.0, 960_379.2)]),
    (17, &[(C, 22_231.0, 944_817.5)]),
    (18, &[(C, 23_620.437_5, 949_541.587_5)]),
    (19, &[(C, 23_620.437_5, 954_265.675)]),
    (20, &[(C, 23_620.437_5, 958_989.762_5)]),
];

fn at(expected: f64, found: f64) {
    assert!(
        (expected - found).abs() <= 1e-12 * expected.abs(),
        "{found}, not {expected}"
    );
}

/// The market of BARS and FACTORS, its limits by the rules; every bar trades 1e7 yuan.
fn on_the_market(run: impl FnOnce(&Market<'_>)) {
    let of = |part: usize| BARS.map(|day| day.map(|bar| bar[part]));
    let limits = |side: fn(&wq_rules::limits::Limit<'_>) -> Option<i64>| {
        std::array::from_fn::<_, 20, _>(|row| {
            std::array::from_fn::<_, 3, _>(|col| {
                let preclose = BARS[row][col][2];
                let bar = Bar {
                    board: Some(if col == C { Board::Star } else { Board::Main }),
                    date: parse_iso(DAYS[row]).unwrap(),
                    preclose: preclose.is_finite().then(|| li(preclose) as i32),
                    is_st: Some(false),
                    list_date: None,
                    listing_day: None,
                };
                side(&price_limit(RuleBook::packaged(), &bar)).map_or(NAN, |li| li as f64 / 1000.0)
            })
        })
    };
    let mut factor = [[1.0; 3]; 20];
    for (col, day, value) in FACTORS {
        factor[day - 1..].iter_mut().for_each(|row| row[col] = value);
    }
    let mut grids = Grids::new(&DAYS, &CODES, "main", &of(0))
        .close(&of(1))
        .factor(&factor)
        .limits(&limits(|limit| limit.up), &limits(|limit| limit.down))
        .board(C, "star");
    grids.amount = grids.open.map(|open| if open.is_nan() { NAN } else { 1e7 });
    run(&grids.market());
}

/// What the scenario stands on: A opens day 5 at its up limit, B day 7 at its down limit, B's limits of day 14 are
/// unknown, C has no bar on days 4 to 7 and an ex-date on day 5.
fn check_the_market(market: &Market<'_>) {
    assert_eq!((market.limit_up.get(4, A), market.limit_down.get(6, B)), (11.55, 7.38));
    assert!(market.limit_up.get(13, B).is_nan() && market.traded.get(13, B));
    assert!((3..7).all(|row| !market.traded.get(row, C)));
    assert_eq!((market.factor.get(3, C), market.factor.get(4, C)), (1.0, 1.25));
}

#[test]
fn the_golden_run_is_the_one_computed_by_hand() {
    on_the_market(|market| {
        check_the_market(market);
        let execution = Execution {
            slippage_bps: 0.0,
            ..Execution::default()
        };
        let mut account = Account::new(market, 1_000_000.0, 0, &execution).unwrap();
        for t in 1..20 {
            account.begin(t).unwrap();
            for call in CALLS
                .iter()
                .filter(|(day, _)| *day == t + 1)
                .flat_map(|(_, calls)| *calls)
            {
                account.trade(call).unwrap();
            }
            account.end().unwrap();
        }
        let ledger = account.ledger().unwrap();
        assert_eq!(ledger.orders.len(), ORDERS.len());
        for (order, expected) in ledger.orders.iter().zip(ORDERS) {
            let &(day, col, side, requested, status, price, shares, amounts, reason) = expected;
            assert_eq!(
                (order.row + 1, order.col, order.side, order.requested),
                (day, col, side, requested)
            );
            assert_eq!(
                (outcome(order), order.price, order.shares),
                ((status, reason), price, shares),
                "{expected:?}"
            );
            let [value, commission, stamp_tax, transfer_fee] = amounts;
            assert_eq!(
                money(order),
                yuan([value, commission, stamp_tax, transfer_fee, 0.0]),
                "{expected:?}"
            );
            assert_eq!(order.day_amount, price.map(|_| 1e7)); // every bar trades 1e7 yuan
        }
        assert_eq!(ledger.daily.len(), DAILY.len());
        for (day, [equity, cash, bought, sold]) in ledger.daily.iter().zip(DAILY) {
            at(equity, day.equity);
            assert_eq!(
                [day.cash, day.bought, day.sold].map(li),
                [cash, bought, sold].map(li),
                "row {}",
                day.row
            );
        }
        let expected = POSITIONS
            .iter()
            .flat_map(|(day, held)| held.iter().map(move |held| (*day, *held)));
        let expected: Vec<(usize, (usize, f64, f64))> = expected.collect();
        assert_eq!(ledger.positions.len(), expected.len());
        for (held, (day, (col, shares, value))) in ledger.positions.iter().zip(expected) {
            assert_eq!((held.row + 1, held.col, held.shares), (day, col, shares));
            at(value, held.value);
        }
    });
}

#[test]
fn a_buy_at_a_close_at_the_up_limit_is_refused() {
    on_the_market(|market| {
        let execution = Execution {
            price: "close",
            ..Execution::default()
        };
        let mut account = Account::new(market, 1_000_000.0, 0, &execution).unwrap();
        for t in 1..8 {
            account.begin(t).unwrap();
            if t == 7 {
                let got = account.trade(&[(A, 100.0)]).unwrap();
                assert_eq!(
                    (outcome(&got[0]), got[0].price),
                    (("rejected", Some("limit_up")), Some(8.58))
                );
            }
            account.end().unwrap();
        }
        assert_eq!(account.cash(), 1_000_000.0);
    });
}
