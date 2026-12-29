//! Accounts against Python's (tools/diff/account_fixtures.py): the same markets, orders and targets, and after every
//! open, call and close the same cash, shares, equity and values, then the same ledger, bit for bit. And on each of
//! those runs what must hold of any account.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::common::market::Grids;
use crate::common::{Scratch, report};
use crate::li;
use serde_json::{Value as Json, json};
use wq_core::account::execution::Execution;
use wq_core::account::{Account, AccountError, Cleared, Day, Holding, Ledger, Market, Order, Target, trade_target};
use wq_core::expr::Value;
use wq_core::panel::{Load, Panel};
use wq_store::Store;
use wq_store::date::parse_iso;

pub fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/account-fixtures")
}

pub fn read(name: &str) -> Json {
    let path = root().join(name);
    let text = fs::read(&path).unwrap_or_else(|error| {
        panic!(
            "cannot read {}: {error}\ngenerate it with `uv run python -m tools.fixtures account`",
            path.display()
        )
    });
    serde_json::from_slice(&text).unwrap()
}

// ------------------------------------------------------------ reading the fixture

pub fn float(bits: &Json) -> f64 {
    f64::from_bits(bits.as_u64().expect("a float's bits"))
}

pub fn floats(found: &Json) -> Vec<f64> {
    found.as_array().unwrap().iter().map(float).collect()
}

pub fn index(found: &Json) -> usize {
    usize::try_from(found.as_u64().unwrap()).unwrap()
}

fn indexes(found: &Json) -> Vec<usize> {
    found.as_array().unwrap().iter().map(index).collect()
}

fn execution(form: &Json) -> Execution {
    let fields = form.as_object().unwrap().iter().map(|(name, value)| {
        let value = value
            .as_str()
            .map_or_else(|| Value::Float(float(value)), |text| Value::Str(text.into()));
        (name.clone(), value)
    });
    Execution::from_form(&Value::Dict(fields.collect())).unwrap()
}

/// A call's orders: (column, quantity).
fn orders(call: &Json) -> Vec<(usize, f64)> {
    indexes(&call["cols"]).into_iter().zip(floats(&call["qty"])).collect()
}

// ------------------------------------------------------------ what Rust answers, as the fixture writes Python's

/// A float's bits, every NaN the same.
pub fn bits(x: f64) -> Json {
    json!(if x.is_nan() { f64::NAN.to_bits() } else { x.to_bits() })
}

fn bits_of(values: &[f64]) -> Json {
    values.iter().map(|&x| bits(x)).collect()
}

/// The fixture's NaNs written as bits writes them.
pub fn plain(found: &Json) -> Json {
    match found {
        Json::Array(items) => items.iter().map(plain).collect(),
        Json::Object(fields) => fields
            .iter()
            .map(|(name, value)| (name.clone(), plain(value)))
            .collect(),
        Json::Number(n) if n.as_u64().is_some_and(|n| f64::from_bits(n).is_nan()) => bits(f64::NAN),
        other => other.clone(),
    }
}

fn state(account: &Account<'_>) -> Json {
    json!({
        "cash": bits(account.cash()),
        "equity": bits(account.equity()),
        "shares": bits_of(&account.shares()),
        "sellable": bits_of(account.sellable()),
        "values": bits_of(&account.values()),
    })
}

/// A record as (column, value) in the order of its fields, which Python's frame has.
type Row = Vec<(&'static str, Json)>;

fn day_row(day: &Day) -> Row {
    let Day {
        row,
        equity,
        cash,
        bought,
        sold,
    } = *day;
    vec![
        ("date", json!(row)),
        ("equity", bits(equity)),
        ("cash", bits(cash)),
        ("bought", bits(bought)),
        ("sold", bits(sold)),
    ]
}

fn holding_row(held: &Holding) -> Row {
    let Holding {
        row,
        col,
        shares,
        value,
    } = *held;
    vec![
        ("date", json!(row)),
        ("code", json!(col)),
        ("shares", bits(shares)),
        ("value", bits(value)),
    ]
}

fn order_row(order: &Order) -> Row {
    let Order {
        row,
        col,
        status,
        side,
        requested,
        shares,
        price,
        value,
        day_amount,
        commission,
        stamp_tax,
        transfer_fee,
        slippage,
        reason,
    } = *order;
    vec![
        ("date", json!(row)),
        ("code", json!(col)),
        ("status", json!(status.name())),
        ("side", json!(side)),
        ("requested", bits(requested)),
        ("shares", bits(shares)),
        ("price", price.map_or(Json::Null, bits)),
        ("value", bits(value)),
        ("day_amount", day_amount.map_or(Json::Null, bits)),
        ("commission", bits(commission)),
        ("stamp_tax", bits(stamp_tax)),
        ("transfer_fee", bits(transfer_fee)),
        ("slippage", bits(slippage)),
        ("reason", reason.map_or(Json::Null, |reason| json!(reason.name()))),
    ]
}

fn cleared_row(cleared: &Cleared) -> Row {
    let Cleared {
        row,
        col,
        treatment,
        shares,
        value,
        cash,
    } = *cleared;
    vec![
        ("date", json!(row)),
        ("code", json!(col)),
        ("treatment", json!(treatment.name())),
        ("shares", bits(shares)),
        ("value", bits(value)),
        ("cash", bits(cash)),
    ]
}

fn ledger_rows(ledger: &Ledger) -> BTreeMap<&'static str, Vec<Row>> {
    BTreeMap::from([
        ("daily", ledger.daily.iter().map(day_row).collect()),
        ("positions", ledger.positions.iter().map(holding_row).collect()),
        ("orders", ledger.orders.iter().map(order_row).collect()),
        ("delisted", ledger.delisted.iter().map(cleared_row).collect()),
    ])
}

// ------------------------------------------------------------ one run

/// The first place where the run of case on market is not Python's, if any. Checks the invariants on the way.
fn difference(market: &Market<'_>, case: &Json) -> Option<String> {
    let execution = execution(&case["execution"]);
    let mut account = Account::new(market, float(&case["cash"]), index(&case["start"]), &execution).unwrap();
    for sent in case["days"].as_array().unwrap() {
        let t = account.row() + 1;
        let at = |what: &str, rust: &Json, python: &Json| {
            (*rust != plain(python)).then(|| format!("row {t}, {what}\n  python: {}\n  rust:   {rust}", plain(python)))
        };
        let before = Opened::before(&account);
        account.begin(t).unwrap();
        before.check_the_open(market, &account);
        if let Some(found) = at("opened", &state(&account), &sent["opened"]) {
            return Some(found);
        }
        for call in sent["calls"].as_array().into_iter().flatten() {
            let mirror = Mirror::of(&account);
            let batch = orders(call);
            let got = account.trade(&batch).unwrap().to_vec();
            mirror.check(&batch, &got, &account);
            if let Some(found) = at("after a call", &state(&account), &call["after"]) {
                return Some(found);
            }
        }
        if let Some(target) = sent.get("target") {
            if !target["band"].is_null() {
                return None; // Python sizes a resized holding's order otherwise: compared up to here
            }
            let target = Target {
                weights: floats(&target["weights"]),
                priority: floats(&target["priority"]),
                backups: indexes(&target["backups"]),
            };
            let calls = match trade_target(&mut account, &target, None) {
                Ok(calls) => calls,
                Err(AccountError::NoPrice) if case["error"] == "no_price" => return None,
                Err(error) => return Some(format!("row {t}: {error}")),
            };
            let calls: Json = calls.iter().map(|call| batch_json(call)).collect();
            let found =
                at("batches", &calls, &sent["batches"]).or_else(|| at("traded", &state(&account), &sent["traded"]));
            if found.is_some() {
                return found;
            }
        }
        account.end().unwrap();
        if let Some(found) = at("closed", &state(&account), &sent["closed"]) {
            return Some(found);
        }
    }
    if let Some(error) = case.get("error") {
        return Some(format!("Python: {error}; no error here"));
    }
    ledger_difference(account.ledger().unwrap(), &case["ledger"])
}

fn batch_json(call: &[Order]) -> Json {
    let cols: Vec<usize> = call.iter().map(|order| order.col).collect();
    let qty = call.iter().map(|order| {
        if order.side == "sell" {
            -order.requested
        } else {
            order.requested
        }
    });
    json!({"cols": cols, "qty": bits_of(&qty.collect::<Vec<f64>>())})
}

fn ledger_difference(ledger: &Ledger, python: &Json) -> Option<String> {
    check_ledger(ledger);
    ledger_rows(ledger).into_iter().find_map(|(name, rows)| {
        let rows: Json = rows
            .into_iter()
            .map(|row| row.into_iter().map(|(_, value)| value).collect::<Json>())
            .collect();
        let python = plain(&python[name]);
        (rows != python).then(|| format!("{name}\n  python: {python}\n  rust:   {rows}"))
    })
}

// ------------------------------------------------------------ what must hold of any run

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
                assert!(price < up && order.stamp_tax == 0.0);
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

// ------------------------------------------------------------ the tests

#[test]
fn every_random_run_is_python_s_bit_for_bit() {
    let fixture = read("runs.json");
    let runs = fixture["runs"].as_array().unwrap();
    let mut differences = Vec::new();
    for (k, case) in runs.iter().enumerate() {
        let grids = Grids::read(&case["market"]);
        if let Some(found) = difference(&grids.market(), case) {
            differences.push(format!("run {k}: {found}"));
        }
    }
    report("runs", runs.len(), &differences);
}

#[test]
fn the_ledger_s_columns_are_python_s_in_their_order() {
    let mut grids = Grids::new(
        &["2024-01-02", "2024-01-03", "2024-01-04"],
        &["600000.SH"],
        "main",
        &[&[10.0]; 3],
    );
    grids.left(0, "2024-01-04", "forced", false);
    let market = grids.market();
    let mut account = Account::new(&market, 10_000.0, 0, &Execution::default()).unwrap();
    account.begin(1).unwrap();
    account.trade(&[(0, 100.0)]).unwrap();
    account.end().unwrap();
    account.begin(2).unwrap();
    account.end().unwrap();
    for (name, rows) in ledger_rows(account.ledger().unwrap()) {
        let columns: Vec<&str> = rows[0].iter().map(|(column, _)| *column).collect();
        assert_eq!(json!(columns), read("runs.json")["columns"][name], "{name}");
    }
}

#[test]
fn every_delisted_stock_has_python_s_day_and_kind_and_runs_over_them_are_python_s() {
    let copy = Scratch::of(&root().join("delistings"), "delistings");
    let store = Store::open(&copy.0).unwrap();
    for case in read("delistings.json")["panels"].as_array().unwrap() {
        let load = &case["load"];
        let day = |name: &str| load[name].as_str().map(|text| parse_iso(text).unwrap());
        let texts = |found: &Json| -> Vec<String> {
            let items = found.as_array().unwrap().iter();
            items.map(|code| code.as_str().unwrap().to_string()).collect()
        };
        let codes = load.get("codes").map(texts);
        let panel = Panel::load(
            &store,
            Load {
                start: day("start"),
                end: day("end"),
                codes: codes.as_deref(),
                exclude: &[],
                after: None,
            },
        )
        .unwrap();
        assert_eq!(panel.codes(), texts(&case["codes"]));
        let left = panel.delistings().unwrap();
        let left = left
            .iter()
            .map(|left| json!([left.col, left.day, left.approximate, left.kind]));
        assert_eq!(left.collect::<Json>(), case["delistings"], "{load}");
        let market = Market::of(&panel).unwrap();
        for run in case["runs"].as_array().unwrap() {
            assert_eq!(difference(&market, run), None, "{load} {}", run["execution"]);
        }
    }
}

#[test]
fn the_runs_hold_every_status_reason_and_treatment_and_what_python_fails_on() {
    let fixture = read("runs.json");
    let runs = fixture["runs"].as_array().unwrap();
    let column = |table: &str, name: &str| -> BTreeSet<String> {
        let columns = fixture["columns"][table].as_array().unwrap();
        let at = columns.iter().position(|column| column == name).unwrap();
        let rows = runs.iter().filter_map(|run| run["ledger"][table].as_array()).flatten();
        rows.filter_map(|row| row[at].as_str().map(str::to_string)).collect()
    };
    let named = |names: &[&str]| names.iter().map(ToString::to_string).collect::<BTreeSet<String>>();
    assert_eq!(column("orders", "status"), named(&["filled", "partial", "rejected"]));
    let limits = ["limit_unknown", "limit_up", "limit_down"];
    let others = [
        "no_position",
        "no_bar",
        "t1",
        "lot",
        "cash",
        "delist_write_down",
        "delist_exit",
    ];
    assert_eq!(column("orders", "reason"), named(&[&limits[..], &others[..]].concat()));
    assert_eq!(column("delisted", "treatment"), named(&["write_down", "exit"]));
    let days = runs.iter().flat_map(|run| run["days"].as_array().unwrap());
    assert!(days.filter(|day| day["python_fails"] == true).count() > 50);
    assert!(runs.iter().filter(|run| run["error"] == "no_price").count() > 10);
}
