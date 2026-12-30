//! Whole backtests on a made-up market of a year: what must hold of any run, and the record it leaves.

use std::collections::HashMap;
use std::fmt::Debug;
use std::fs;

use wq_core::account::{Market, Order};
use wq_core::analytics::Amount;
use wq_core::backtest::causes::{Cause, Causes};
use wq_core::backtest::engine::{Inputs, run};
use wq_core::backtest::result::{Finished, finish};
use wq_core::backtest::{Backtest, versions};
use wq_core::record::{Frames, Tables, parts};
use wq_core::strategy::{Evaluated, Int, SELL_ALL, Section, Sell, Strategy, Unknown, Verdict, cross_section};
use wq_kernels::ndarray::Array2;
use wq_store::date::iso;
use wq_store::{RecordFile, record_bytes};

use super::{NAN, backtest, condition, day, market_condition, strategy};
use crate::common::Scratch;
use crate::common::market::Grids;

const DAYS: usize = 250;
const STOCKS: usize = 40;

/// Numbers in [0, 1), the same for the same seed.
pub fn draws(seed: u64) -> impl FnMut() -> f64 {
    let mut state = seed;
    move || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Forty stocks that move by up to 10% a day to their limits, stop trading for weeks, pay bonus shares and, two of
/// them, leave the market.
fn year() -> (Grids, Vec<String>) {
    let mut draw = draws(20_261_229);
    let fen = |yuan: f64| (yuan * 100.0).round() / 100.0;
    let codes: Vec<String> = (0..STOCKS).map(|col| format!("6{col:05}.SH")).collect();
    let table = || vec![[NAN; STOCKS]; DAYS];
    let [mut open, mut close, mut up, mut down, mut factor] = std::array::from_fn(|_| table());
    for col in 0..STOCKS {
        let (mut last, mut now, mut away) = (5.0 + draw() * 40.0, 1.0, 0);
        let drift = (draw() - 0.5) * 0.004;
        for row in 0..DAYS {
            if draw() < 0.004 && last > 4.0 {
                (last, now) = (fen(last / 2.0), now * 2.0);
            }
            if draw() < 0.004 {
                away = (draw() * 40.0) as usize;
            }
            factor[row][col] = now;
            if away > 0 || (col < 2 && row >= 200) {
                away = away.saturating_sub(1);
                continue;
            }
            (up[row][col], down[row][col]) = (fen(last * 1.1), fen(last * 0.9));
            let within = |price: f64| fen(price).clamp(fen(last * 0.9), fen(last * 1.1));
            open[row][col] = within(last * (1.0 + (draw() - 0.5) * 0.08));
            close[row][col] = within(open[row][col] * (1.0 + drift + (draw() - 0.5) * 0.16));
            last = close[row][col];
        }
    }
    let days: Vec<String> = (0..DAYS).map(|row| iso(day(row))).collect();
    let days: Vec<&str> = days.iter().map(String::as_str).collect();
    let names: Vec<&str> = codes.iter().map(String::as_str).collect();
    let mut grids = Grids::new(&days, &names, "main", &open)
        .close(&close)
        .factor(&factor)
        .limits(&up, &down);
    grids.left(0, days[205], "forced", false);
    grids.left(1, days[210], "merger", false);
    (grids, codes)
}

fn adjusted(market: &Market<'_>, row: usize, col: usize) -> f64 {
    market.close.get(row, col) * market.factor.get(row, col)
}

/// Ranked by the gain of the last ten days, decided every fifth.
fn gains(strategy: &Strategy, market: &Market<'_>) -> Section {
    let rows: Vec<usize> = (10..DAYS - 1).step_by(5).collect();
    let rows: Vec<usize> = [0].into_iter().chain(rows).collect();
    let shape = (rows.len(), STOCKS);
    let gain = |(i, col): (usize, usize)| match rows[i].checked_sub(10) {
        Some(before) => adjusted(market, rows[i], col) / adjusted(market, before, col) - 1.0,
        None => col as f64,
    };
    let traded = Array2::from_shape_fn(shape, |(i, col)| market.traded.get(rows[i], col));
    let evaluated = Evaluated {
        verdicts: vec![("universe".into(), Array2::from_elem(shape, 1))],
        factors: vec![("f".into(), Array2::from_shape_fn(shape, gain))],
        formula: None,
        values: Vec::new(),
        listed: Array2::from_elem(shape, true),
        traded,
        rows,
    };
    cross_section(strategy, evaluated)
}

fn strategies() -> Vec<(&'static str, Strategy)> {
    let of = |top_n| Strategy {
        backups: Int::from(3),
        ..strategy(top_n)
    };
    let rules = Sell {
        stop_loss: Some(0.1),
        take_profit: Some(0.3),
        trailing_stop: Some(0.12),
        max_hold_days: Some(Int::from(30)),
        sell_when: condition("卖"),
        keep_when: condition("留"),
        cooldown_days: Int::from(3),
        ..Sell::default()
    };
    vec![
        ("plain", of(Some(8))),
        (
            "with the market",
            Strategy {
                band: Some(0.1),
                market: market_condition(SELL_ALL),
                ..of(Some(8))
            },
        ),
        ("everyone", of(None)),
        (
            "banded",
            Strategy {
                band: Some(0.1),
                weighting: "score",
                max_weight: Some(0.15),
                hold_rank: Some(Int::from(15)),
                ..of(Some(8))
            },
        ),
        (
            "every rule",
            Strategy {
                sell: rules.clone(),
                ..of(Some(8))
            },
        ),
        (
            "young and banded",
            Strategy {
                band: Some(0.05),
                weighting: "score",
                sell: Sell {
                    min_hold_days: Some(Int::from(12)),
                    cooldown_days: Int::from(0),
                    ..rules.clone()
                },
                ..of(Some(8))
            },
        ),
        (
            "by the rules alone",
            Strategy {
                band: Some(0.2),
                sell: Sell {
                    mode: "rules",
                    keep_over_stops: true,
                    ..rules
                },
                ..of(Some(8))
            },
        ),
    ]
}

fn finished(backtest: &Backtest, market: &Market<'_>, codes: &[String]) -> (Finished, Section) {
    let section = gains(&backtest.strategy, market);
    let mut draw = draws(3);
    let mut formula = |of: f64| Array2::from_shape_simple_fn((DAYS, STOCKS), || i8::from(draw() < of));
    let (sell, keep) = (formula(0.02), formula(0.1));
    let verdict = |row: usize| match row % 40 {
        0..20 => Verdict::Met,
        20..38 => Verdict::NotMet,
        _ => Verdict::Unknown(Unknown::NoBar),
    };
    let verdicts: Vec<Verdict> = (0..DAYS).map(verdict).collect();
    let inputs = Inputs {
        backtest,
        market,
        section: &section,
        sell: backtest.strategy.sell.sell_when.as_ref().map(|_| &sell),
        keep: backtest.strategy.sell.keep_when.as_ref().map(|_| &keep),
        verdicts: backtest.strategy.market().map(|_| &*verdicts),
    };
    let mut outcome = run(&inputs, &mut |_| true).unwrap();
    let last: Vec<usize> = outcome.holdings().iter().map(|held| held.col).collect();
    let benchmark = (0..DAYS).map(|row| 3000.0 + row as f64).collect();
    let choices = std::mem::take(&mut outcome.choices);
    let finished = finish(&inputs, codes, &choices, outcome, Some(benchmark)).unwrap();
    let positions = finished
        .frames
        .ledger
        .positions
        .iter()
        .filter(|held| held.row == DAYS - 1);
    assert_eq!(last, positions.map(|held| held.col).collect::<Vec<_>>());
    (finished, section)
}

fn check(name: &str, strategy: &Strategy, frames: &Frames, section: &Section) {
    let ledger = &frames.ledger;
    let worth = |row| {
        ledger
            .positions
            .iter()
            .filter(|held| held.row == row)
            .map(|held| held.value)
            .sum::<f64>()
    };
    for days in ledger.daily.windows(2) {
        let [before, now] = days else { unreachable!() };
        let orders = ledger.orders.iter().filter(|order| order.row == now.row);
        let costs: f64 = orders
            .map(|o| o.commission + o.stamp_tax + o.transfer_fee + o.slippage)
            .sum();
        assert!(now.cash >= 0.0, "{name}, day {}: {} in cash", now.row, now.cash);
        assert!(
            (now.cash - (before.cash + now.sold - now.bought - costs)).abs() < 1e-6,
            "{name}, day {}",
            now.row
        );
        assert!(
            (now.equity - now.cash - worth(now.row)).abs() < 1e-6,
            "{name}, day {}",
            now.row
        );
    }
    let exits = frames.exits.as_deref().unwrap_or_default();
    let orders: Vec<&Order> = ledger.orders.iter().collect();
    let causes = Causes::of(ledger, (&frames.decisions, &frames.picks, exits), &orders);
    for order in &ledger.orders {
        assert_ne!(causes.why(order), Cause::Unrecorded, "{name}: {order:?}");
    }
    let held = |row, col| ledger.positions.iter().any(|held| (held.row, held.col) == (row, col));
    for (i, &row) in section.rows.iter().enumerate() {
        let of_day = || {
            frames
                .picks
                .iter()
                .filter(move |pick| pick.row == row && pick.role == "target")
        };
        let total: f64 = of_day().filter_map(|pick| pick.weight).sum();
        assert!(total <= 1.0 + 1e-9, "{name}, decision {i}: {total}");
        if let Some(cap) = strategy.max_weight {
            assert!(
                of_day().all(|pick| pick.weight.is_none_or(|weight| weight <= cap)),
                "{name}, decision {i}"
            );
        }
        if let Some(top_n) = &strategy.top_n {
            let kept = of_day().filter(|pick| held(row, pick.col)).count();
            assert!(of_day().count() <= top_n.count().max(kept), "{name}, decision {i}");
        }
    }
    let mut sold: HashMap<usize, usize> = HashMap::new();
    let wait = strategy.sell.cooldown_days.count();
    for order in ledger.orders.iter().filter(|order| order.shares > 0.0) {
        if order.side == "buy" {
            let cooled = sold
                .get(&order.col)
                .is_none_or(|row| wait == 0 || order.row > row + wait);
            assert!(cooled, "{name}: {order:?}");
        } else if !held(order.row, order.col) {
            sold.insert(order.col, order.row);
        }
    }
}

/// The frames a record gives back are the ones it was made of.
fn check_the_record(name: &str, frames: &Frames) {
    let dir = Scratch(std::env::temp_dir().join(format!("wq-core-backtest-{}", std::process::id())));
    fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("a.wqrun");
    let made = parts(frames).unwrap();
    fs::write(&path, record_bytes(&made).unwrap()).unwrap();
    let file = RecordFile::open(&path).unwrap();
    let tables = Tables::of(&file).unwrap();
    let back = Frames {
        dates: tables.dates.to_vec(),
        codes: tables.codes.clone(),
        ledger: tables.ledger().unwrap(),
        benchmark: tables.benchmark().unwrap(),
        picks: tables.picks(|_, _| true).unwrap(),
        funnel: tables.funnel().unwrap(),
        verdicts: tables.verdicts().unwrap(),
        decisions: tables.decisions(|_, _| true).unwrap(),
        anomalies: tables.anomalies().unwrap(),
        exits: tables.exits(|_, _| true).unwrap(),
        market: tables.market().unwrap(),
    };
    assert!(parts(&back).unwrap() == made, "{name}");
    check_a_part_of(name, &tables, &back);
}

/// What a run decided about some stocks on some days is what all of it says of them.
fn check_a_part_of(name: &str, tables: &Tables<'_>, all: &Frames) {
    let is_asked = |row: usize, col: usize| row.is_multiple_of(3) && col.is_multiple_of(2);
    let same = |found: &dyn Debug, all: &dyn Debug| {
        assert_eq!(format!("{found:?}"), format!("{all:?}"), "{name}"); // a NaN too
    };
    let mut decisions = all.decisions.clone();
    decisions.retain(|made| is_asked(made.row, made.col));
    same(&tables.decisions(is_asked).unwrap(), &decisions);
    let mut picks = all.picks.clone();
    picks.retain(|pick| is_asked(pick.row, pick.col));
    same(&tables.picks(is_asked).unwrap(), &picks);
    let mut exits = all.exits.clone();
    exits
        .iter_mut()
        .for_each(|exits| exits.retain(|exit| is_asked(exit.row, exit.col)));
    same(&tables.exits(is_asked).unwrap(), &exits);
}

#[test]
fn every_kind_of_strategy_runs_a_year_and_leaves_its_record() {
    let (grids, codes) = year();
    let market = grids.market();
    let mut rules_seen: Vec<String> = Vec::new();
    for (name, strategy) in strategies() {
        let backtest = Backtest {
            execution: Default::default(),
            ..backtest(strategy.clone(), 1e6)
        };
        let (found, section) = finished(&backtest, &market, &codes);
        let frames = &found.frames;
        assert!(
            frames.ledger.orders.len() > 100,
            "{name}: {} orders",
            frames.ledger.orders.len()
        );
        check(name, &strategy, frames, &section);
        check_the_record(name, frames);
        let total = found.metrics.iter().find(|(of, _)| *of == "total_return").unwrap().1;
        let growth = frames.ledger.daily[DAYS - 1].equity / 1e6 - 1.0;
        assert!(
            matches!(total.value, Ok(Amount::Float(found)) if (found - growth).abs() < 1e-12),
            "{name}"
        );
        let again = finished(&backtest, &market, &codes).0.frames;
        assert!(
            parts(&again).unwrap() == parts(frames).unwrap(),
            "{name}: not the same again"
        );
        rules_seen.extend(frames.exits.iter().flatten().map(|exit| exit.rule.to_string()));
    }
    for rule in [
        "stop_loss",
        "take_profit",
        "trailing_stop",
        "max_hold",
        "sell_formula",
        "market",
    ] {
        assert!(rules_seen.iter().any(|seen| seen == rule), "no {rule} in any run");
    }
}

#[test]
fn a_run_names_the_engine_it_used() {
    let of = |name: &str| strategies().into_iter().find(|(of, _)| *of == name).unwrap().1;
    assert_eq!(versions::engine(&of("plain")).0, "rebalance");
    assert_eq!(versions::engine(&of("every rule")).0, "holding");
    let used = versions::used(&of("banded"));
    let names: Vec<&str> = used.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        names,
        ["rebalance", "strategy", "expr", "execution", "metrics", "anomaly"]
    );
}

/// Else it could not be run again by the program that ran it.
#[test]
fn a_run_of_any_strategy_is_by_the_rules_of_today() {
    for (name, strategy) in strategies() {
        let used = || versions::used(&strategy);
        assert!(!versions::outdated(used()) && !versions::newer(used()), "{name}");
    }
}
