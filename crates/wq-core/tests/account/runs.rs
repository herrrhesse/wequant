//! What must hold of any account, on made-up markets with made-up orders and targets.

use std::collections::BTreeSet;

use crate::li;
use crate::market::Grids;
use wq_core::account::execution::{DELISTING, Execution};
use wq_core::account::{Account, AccountError, Ledger, Market, Order, Reason, Target, trade_target};
use wq_core::backtest::trades::trades;
use wq_store::date::iso;
use wq_store::delistings::KINDS;

const NAN: f64 = f64::NAN;
const INF: f64 = f64::INFINITY;
/// 2008-09-19: until then a buy paid stamp tax too.
const SELLS_ALONE_TAXED: i32 = 14_141;

// ------------------------------------------------------------ what is made up

/// The same numbers every time.
struct Random(u64);

impl Random {
    /// In [0, 1).
    fn draw(&mut self) -> f64 {
        self.0 = (self.0)
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn chance(&mut self, of: f64) -> bool {
        self.draw() < of
    }

    fn below(&mut self, n: usize) -> usize {
        (self.draw() * n as f64) as usize
    }

    fn between(&mut self, low: f64, high: f64) -> f64 {
        low + self.draw() * (high - low)
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }
}

/// Some days of a few stocks, or of many: spells without trading, limits at the price, beyond it, absent or unknown,
/// a factor that changes on any day, and stocks that leave after their last bar.
fn market(random: &mut Random) -> Grids {
    let stocks = if random.chance(0.05) { 150 } else { 1 + random.below(5) };
    // before and after a change of the stamp tax, and a year without one
    let first = random.pick(&["2008-09-16", "2023-08-24", "2024-05-06"]);
    let first = wq_store::date::parse_iso(first).unwrap();
    let dates: Vec<i32> = (first..)
        .filter(|day| (day + 3).rem_euclid(7) < 5)
        .take(5 + random.below(10))
        .collect();
    let days: Vec<String> = dates.iter().copied().map(iso).collect();
    let boards: &[_] = if first > 15_000 {
        &[("main", "600", "SH"), ("chinext", "300", "SZ"), ("star", "688", "SH")]
    } else {
        &[("main", "600", "SH"), ("main", "000", "SZ")]
    };
    let boards: Vec<_> = (0..stocks).map(|_| random.pick(boards)).collect();
    let codes: Vec<String> = (boards.iter().enumerate())
        .map(|(col, (_, start, exchange))| format!("{start}{col:03}.{exchange}"))
        .collect();
    let table = || vec![vec![NAN; stocks]; days.len()];
    let [mut open, mut close, mut up, mut down, mut factor] = std::array::from_fn(|_| table());
    let mut left = Vec::new();
    for col in 0..stocks {
        let (mut level, mut now, mut away) = (10f64.powf(random.between(-1.0, 2.3)), 1.0, 0);
        let leaves = random.chance(0.25).then(|| 2 + random.below(days.len() - 2));
        left.extend(leaves.map(|row| (col, row, random.pick(&KINDS))));
        let gone = leaves.map_or(days.len(), |row| (row - random.below(3)).max(2));
        for row in 0..days.len() {
            if row > 0 && random.chance(0.2) {
                now *= random.pick(&[2.0, 1.5, 1.1, 1.0123, 0.5]);
            }
            factor[row][col] = now;
            if random.chance(0.05) {
                away = 1 + random.below(5);
            }
            if away > 0 || row >= gone {
                away = away.max(1) - 1;
                continue;
            }
            level *= random.between(0.95, 1.05);
            let near = |random: &mut Random| ((level * random.between(0.97, 1.03) * 100.0).round() / 100.0).max(0.01);
            let (a, b) = (near(random), near(random));
            (open[row][col], close[row][col]) = (a, b);
            let mut limit = |outer: f64, side: f64| match random.below(20) {
                0 => NAN,
                1..=6 => side * INF,
                7 | 8 => a,
                9 | 10 => b,
                _ => outer + side * (1 + random.below(200)) as f64 / 100.0,
            };
            (up[row][col], down[row][col]) = (limit(a.max(b), 1.0), limit(a.min(b), -1.0));
            if up[row][col].is_nan() || down[row][col].is_nan() {
                (up[row][col], down[row][col]) = (NAN, NAN); // unknown together
            }
        }
    }
    let texts = |found: &[String]| -> Vec<&'static str> { found.iter().map(|text| &*text.clone().leak()).collect() };
    let mut grids = Grids::new(&texts(&days), &texts(&codes), "main", &open)
        .close(&close)
        .factor(&factor)
        .limits(&up, &down);
    for (col, (board, ..)) in boards.iter().enumerate() {
        grids = grids.board(col, board);
    }
    for (col, row, kind) in left {
        grids.left(col, &days[row], kind, random.chance(0.25));
    }
    grids
}

fn execution(random: &mut Random) -> Execution {
    let delisting = random.pick(DELISTING);
    let recovers = ["auto", "write_down"].contains(&delisting);
    Execution {
        price: random.pick(&["open", "open", "close"]),
        commission_rate: random.pick(&[0.0003, 0.0, 0.000_086, 0.012_345_678_9]),
        min_commission: random.pick(&[5.0, 0.0, 0.01, 12.34]),
        slippage_bps: random.pick(&[10.0, 0.0, 33.33]),
        delisting,
        failure_recovery: if recovers { random.pick(&[0.0, 0.333, 1.0]) } else { 0.0 },
    }
}

/// Some stocks and how many to buy or, below 0, to sell: any number, about as many as are held, all, or more than any
/// cash buys.
fn batch(random: &mut Random, account: &Account<'_>) -> Vec<(usize, f64)> {
    let shares = account.shares();
    let quantity = |random: &mut Random| match random.below(20) {
        0 => 1e12,
        1..=5 => -INF,
        6..=8 => -(shares[random.below(shares.len())] - random.below(3) as f64).max(1.0),
        size => (1 + random.below(3000)) as f64 * if size < 15 { 1.0 } else { -1.0 },
    };
    let count = 1 + random.below(4);
    (0..count)
        .map(|_| (random.below(shares.len()), quantity(random)))
        .collect()
}

/// Weights that leave a stock alone, sell it or aim at a share, of up to all there is.
fn target(random: &mut Random, stocks: usize) -> Target {
    let equal = random.chance(0.5);
    let wanted: Vec<f64> = (0..stocks)
        .map(|_| match random.below(8) {
            0..=2 => NAN,
            3 | 4 => 0.0,
            _ if equal => 1.0,
            _ => random.between(0.2, 1.0),
        })
        .collect();
    let total: f64 = wanted.iter().filter(|w| w.is_finite()).sum();
    let all = random.between(0.3, 1.0);
    Target {
        weights: wanted
            .iter()
            .map(|w| if *w > 0.0 { w / total * all } else { *w })
            .collect(),
        priority: (0..stocks).map(|_| random.pick(&[0.1, 0.5, 0.9, -1.0, NAN])).collect(),
        backups: (0..stocks).filter(|_| random.chance(0.3)).collect(),
        sells_only: false,
    }
}

// ------------------------------------------------------------ what must hold

/// Whether a and b differ by no more than rounding leaves in a step whose largest amount (or number of shares) is
/// largest: what is left of a big one may be small, its rounding is not.
fn close_to(a: f64, b: f64, largest: f64) -> bool {
    (a - b).abs() <= 1e-13 * largest
}

/// What the account held at the last close.
struct Opened {
    shares: Vec<f64>,
    cash: i64,
    equity: f64,
}

impl Opened {
    fn before(account: &Account<'_>) -> Opened {
        Opened {
            shares: account.shares(),
            cash: li(account.cash()),
            equity: account.equity(),
        }
    }

    /// The open scales each holding by its factor, or clears it; it makes no cash but a delisting's; all of a holding
    /// may be sold.
    #[allow(clippy::float_cmp)]
    fn check_the_open(&self, market: &Market<'_>, account: &Account<'_>) {
        let (t, now) = (account.row(), account.shares());
        assert_eq!(now, account.sellable());
        for (col, (&held, &now)) in self.shares.iter().zip(&now).enumerate() {
            let scaled = held * (market.factor.get(t, col) / market.factor.get(t - 1, col));
            let due = market
                .delistings
                .iter()
                .any(|left| left.col == col && left.day == Some(market.dates[t]));
            assert!(
                now == scaled || (due && now == 0.0),
                "row {t}, column {col}: {held} became {now}"
            );
        }
        assert!(li(account.cash()) >= self.cash);
        let values: f64 = account.values().iter().sum();
        let largest = self.equity.max(account.equity());
        assert!(close_to(account.cash() + values, account.equity(), largest), "row {t}");
    }
}

/// The account before a call, moved order by order as its fills say.
struct Mirror {
    cash: i64,
    sellable: Vec<f64>,
    shares: Vec<f64>,
}

impl Mirror {
    fn of(account: &Account<'_>) -> Mirror {
        Mirror {
            cash: li(account.cash()),
            sellable: account.sellable().to_vec(),
            shares: account.shares(),
        }
    }

    /// Every fill has a price inside its limits and at most what was asked and may be sold; the cash and the shares
    /// move by the fills and their costs, and the cash is never below 0, and a whole number of fen when prices are.
    fn check(mut self, batch: &[(usize, f64)], got: &[Order], account: &Account<'_>) {
        assert_eq!(batch.len(), got.len());
        let (market, t) = (account.market(), account.row());
        let before = self.shares.clone();
        let whole = |li: i64| li % 10 == 0;
        let fen = whole(self.cash) && got.iter().filter_map(|order| order.price).all(|price| whole(li(price)));
        for (&(col, qty), order) in batch.iter().zip(got) {
            assert_eq!((order.col, order.side == "sell"), (col, qty < 0.0));
            assert!(order.shares <= qty.abs());
            if order.shares == 0.0 {
                assert_eq!(order.status.name(), "rejected");
                assert_eq!((li(order.value), order.reason.is_some()), (0, true));
                continue;
            }
            let price = order.price.expect("a fill has a price");
            let (up, down) = (market.limit_up.get(t, col), market.limit_down.get(t, col));
            assert!(market.traded.get(t, col) && !up.is_nan());
            let costs = li(order.commission) + li(order.stamp_tax) + li(order.transfer_fee) + li(order.slippage);
            if qty < 0.0 {
                assert!(price > down);
                self.cash += li(order.value) - costs;
                self.sellable[col] -= order.shares;
                self.shares[col] -= order.shares;
            } else {
                let taxed = market.dates[t] < SELLS_ALONE_TAXED;
                assert!(price < up && (taxed || order.stamp_tax == 0.0));
                self.cash -= li(order.value) + costs;
                self.shares[col] += order.shares;
            }
        }
        assert_eq!(self.cash, li(account.cash()));
        assert!(self.cash >= 0 && (whole(self.cash) || !fen));
        let after = account.shares();
        for (col, (&held, &now)) in before.iter().zip(&after).enumerate() {
            let largest = held.max(now);
            let sellable = account.sellable()[col];
            assert!(close_to(self.shares[col], now, largest), "row {t}, column {col}");
            assert!(close_to(self.sellable[col], sellable, largest), "row {t}, column {col}");
            assert!(now >= 0.0 && sellable >= 0.0, "row {t}, column {col}");
        }
    }
}

/// Each day's equity is its cash and holdings, and the cash moves only by the day's orders.
fn check_ledger(ledger: &Ledger) {
    for (before, day) in ledger.daily.iter().zip(&ledger.daily[1..]) {
        let held = ledger.positions.iter().filter(|held| held.row == day.row);
        assert!(
            close_to(
                day.cash + held.map(|held| held.value).sum::<f64>(),
                day.equity,
                day.equity
            ),
            "row {}",
            day.row
        );
        let (mut cash, mut bought, mut sold) = (li(before.cash), 0, 0);
        for order in ledger.orders.iter().filter(|order| order.row == day.row) {
            let value = li(order.value);
            let costs = li(order.commission) + li(order.stamp_tax) + li(order.transfer_fee) + li(order.slippage);
            let (buy, sell) = if order.side == "buy" { (value, 0) } else { (0, value) };
            cash += sell - buy - costs;
            (bought, sold) = (bought + buy, sold + sell);
        }
        assert_eq!(
            (cash, bought, sold),
            (li(day.cash), li(day.bought), li(day.sold)),
            "row {}",
            day.row
        );
    }
    assert!(ledger.positions.iter().all(|held| held.shares > 0.0));
    let forced = ledger.orders.iter().filter(|order| order.forced());
    assert_eq!(forced.count(), ledger.delisted.len());
}

/// What the trades made is what the account did, and those not ended are of what it holds.
fn check_trades(ledger: &Ledger) {
    let found = trades(ledger).unwrap();
    let (first, last) = (&ledger.daily[0], ledger.daily.last().unwrap());
    let made: f64 = found.iter().map(|trade| trade.profit).sum();
    let gained = last.equity - first.cash;
    assert!(
        (made - gained).abs() < 1e-9 * first.cash.max(last.equity),
        "{made} of {gained}"
    );
    let held = ledger.positions.iter().filter(|held| held.row == last.row);
    let open = found.iter().filter(|trade| trade.sale.is_none());
    assert_eq!(
        open.map(|trade| trade.col).collect::<BTreeSet<_>>(),
        held.map(|held| held.col).collect::<BTreeSet<_>>()
    );
    assert!(found.iter().all(|trade| trade.invested > 0.0));
}

/// 600 runs: each open, call and close is checked, then the ledger; between them they meet every reason an order may
/// have.
#[test]
fn what_must_hold_of_any_account_holds() {
    let mut random = Random(20_261_229);
    let mut reasons = BTreeSet::new();
    let (mut targets, mut statuses) = (0, BTreeSet::new());
    for _ in 0..600 {
        let grids = market(&mut random);
        let market = grids.market();
        let cash = (10f64.powf(random.between(2.0, 7.0)) * 100.0).round() / 100.0;
        let mut account = Account::new(&market, cash, 0, &execution(&mut random)).unwrap();
        for t in 1..market.dates.len() {
            let before = Opened::before(&account);
            account.begin(t).unwrap();
            before.check_the_open(&market, &account);
            match random.below(5) {
                0 => {}
                1 | 2 => {
                    let (target, band) = (
                        target(&mut random, market.boards.len()),
                        random.pick(&[None, Some(0.0), Some(0.1)]),
                    );
                    match trade_target(&mut account, &target, band) {
                        Ok(calls) => targets += usize::from(!calls.is_empty()),
                        Err(AccountError::NoPrice) => {} // to buy one that does not trade: nothing is sent
                        Err(error) => panic!("{error}"),
                    }
                    assert!(li(account.cash()) >= 0);
                }
                calls => {
                    for _ in 2..calls {
                        let mirror = Mirror::of(&account);
                        let batch = batch(&mut random, &account);
                        let got = account.trade(&batch).unwrap().to_vec();
                        mirror.check(&batch, &got, &account);
                    }
                }
            }
            account.end().unwrap();
        }
        let ledger = account.ledger().unwrap();
        check_ledger(ledger);
        check_trades(ledger);
        reasons.extend(ledger.orders.iter().filter_map(|order| order.reason).map(Reason::name));
        statuses.extend(ledger.orders.iter().map(|order| order.status.name()));
    }
    assert_eq!(reasons, Reason::ALL.map(Reason::name).into());
    assert_eq!(statuses, ["filled", "partial", "rejected"].into());
    assert!(targets > 500, "{targets} targets were traded");
}
