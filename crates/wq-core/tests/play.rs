//! A whole backtest on a small data root (wq_core::backtest::play): what decides its results, and what it says it
//! relied on.

mod common;

use common::home::{Home, Stock, weekdays};
use common::{Scratch, value};
use serde_json::{Value as Json, json};
use wq_core::backtest::Backtest;
use wq_core::backtest::play::{NotPlayed, Ready, Whole};
use wq_core::expr::Value;
use wq_core::strategy::Way;
use wq_store::Store;

const WAY: Way = Way {
    cache: None,
    go_on: &|_| true,
};

/// Two weeks and a day from Monday 5 January 2026.
fn home() -> Home {
    let first: Vec<f64> = (0..11).map(|day| 10.0 + f64::from(day) * 0.1).collect();
    let stocks = vec![
        Stock::new("000001.SZ", "甲", &first),
        Stock::new("000002.SZ", "乙", &[10.0; 11]),
    ];
    Home::new(weekdays("2026-01-05", 11), stocks)
}

fn backtest(strategy: Json) -> Backtest {
    let mut whole = json!({
        "factors": [{"name": "gain", "expr": ["DIV", "close", ["REF", "close", 1]]}],
        "top_n": 1,
        "period": "day",
    });
    whole
        .as_object_mut()
        .unwrap()
        .extend(strategy.as_object().unwrap().clone());
    Backtest::from_form(&value(&json!({"strategy": whole, "cash": 100_000.0}))).unwrap()
}

fn key(inputs: &Value, name: &str) -> Option<Value> {
    inputs.get(name).cloned()
}

/// A week that the data end in is over or not by the next trading day, which only a formula of the last close reads:
/// a decision there has no day left to be filled on.
#[test]
fn the_next_trading_day_decides_a_run_only_where_a_weekly_sell_formula_reads_its_last_close() {
    let scratch = Scratch::empty("play-next");
    home().write(&scratch.0);
    let store = Store::open(&scratch.0).unwrap();
    let last = *store.calendar().last().unwrap();
    let rose = |period: &str| json!({"name": "rose", "expr": {"text": "C>REF(C,1);", "period": period}});
    let (weekly, daily) = (rose("week"), rose("day"));
    let ends = |strategy: &Json, end: Option<i32>, next: i32| {
        let mut asked = backtest(strategy.clone());
        asked.end = end.map(wq_core::strategy::Date);
        let ready = Ready::of(&asked, &store, Some(next), WAY).unwrap();
        ready.decided_by("data")
    };
    for (strategy, end, read) in [
        (json!({"sell": {"sell_when": weekly}}), None, true),
        (json!({"sell": {"sell_when": weekly}}), Some(last - 3), false),
        (json!({"sell": {"sell_when": daily}}), None, false),
        (json!({"filters": [weekly]}), None, false),
    ] {
        let (one, other) = (ends(&strategy, end, last + 1), ends(&strategy, end, last + 7));
        assert_eq!(key(&one, "next_open").is_some(), read, "{strategy}");
        assert_eq!(one != other, read, "{strategy}");
    }
}

/// Bought on Wednesday 7 January, which the data have a note on, and held to the end: chosen by it, filled on it, and
/// valued on it.
#[test]
fn a_run_says_which_doubtful_data_it_traded_on() {
    let scratch = Scratch::empty("play-anomalies");
    let home = home();
    let day = home.days[2];
    home.noted("000001.SZ", day, "price_noted").write(&scratch.0);
    let store = Store::open(&scratch.0).unwrap();
    let asked = backtest(json!({}));
    let ready = Ready::of(&asked, &store, None, WAY).unwrap();
    let Whole { frames, warnings, .. } = ready.whole(&mut |_| true).unwrap();
    let on_it = frames.anomalies.iter().filter(|used| used.anomaly_date == day);
    let channels: Vec<&str> = on_it
        .filter(|used| frames.dates[used.row] == day)
        .map(|used| &*used.channel)
        .collect();
    for channel in ["signal", "fill", "valuation"] {
        assert!(channels.contains(&channel), "{channel}: {channels:?}");
    }
    assert_eq!(warnings.last().unwrap().code, "data_anomaly");
}

#[test]
fn a_run_stops_when_it_is_told_to() {
    let scratch = Scratch::empty("play-stopped");
    home().write(&scratch.0);
    let store = Store::open(&scratch.0).unwrap();
    let asked = backtest(json!({}));
    let ready = Ready::of(&asked, &store, None, WAY).unwrap();
    let mut asked = 0;
    let stopped = ready.whole(&mut |_| {
        asked += 1;
        false
    });
    assert!(matches!(stopped, Err(NotPlayed::Cancelled)));
    assert_eq!(asked, 1, "it went on");
}
