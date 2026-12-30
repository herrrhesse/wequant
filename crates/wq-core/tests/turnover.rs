//! The turnover rate as a strategy reads it: percent of the tradable shares, and never 0 where it is not known.

mod common;

use std::collections::HashMap;

use common::home::{Home, Stock, weekdays};
use common::{stored, value};
use serde_json::json;
use wq_core::backtest::Backtest;
use wq_core::backtest::play::Ready;
use wq_core::backtest::versions::used;
use wq_core::expr::{Value, evaluate};
use wq_core::formula::compile_formula;
use wq_core::panel::{Load, Panel};
use wq_core::strategy::{Strategy, Way};

const NONE: f64 = f64::NAN;

/// Two weeks and a day from Monday 5 January 2026. 乙 has no rate on the first Thursday, 丙 has none at all.
fn home() -> Home {
    let stock = |code, name, turn: [f64; 11]| Stock {
        turn: turn.to_vec(),
        ..Stock::new(code, name, &[10.0; 11])
    };
    let stocks = vec![
        stock(
            "000001.SZ",
            "甲",
            [1.0, 1.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 2.0, 2.5, 9.0],
        ),
        stock(
            "000002.SZ",
            "乙",
            [3.0, 3.0, 3.0, NONE, 3.0, 1.5, 0.0, 1.0, 1.0, 1.0, 1.0],
        ),
        stock("000003.SZ", "丙", [NONE; 11]),
    ];
    Home::new(weekdays("2026-01-05", 11), stocks)
}

/// A week's rate is its days' together, from the Friday on, and is not known where one of them is not.
#[test]
fn a_formula_reads_a_days_rate_and_a_weeks_in_percent() {
    let (_folder, store) = stored(&home(), "turnover-formula");
    let load = Load {
        start: None,
        end: None,
        codes: None,
        exclude: &[],
        after: None,
    };
    let panel = Panel::load(&store, load).unwrap();
    let of = |text: &str, row: usize| {
        let read = compile_formula(text, "day", None).unwrap();
        let found = evaluate(&read.expr, &panel, &HashMap::new()).unwrap();
        [0, 1, 2].map(|col| Some(found.view()[(row, col)]).filter(|value| !value.is_nan()))
    };
    assert_eq!(of("HSL", 1), [Some(1.0), Some(3.0), None]);
    assert_eq!(of("HSL", 3), [Some(1.0), None, None]);
    assert_eq!(of("WEEK(HSL)", 4), [Some(5.0), None, None]);
    assert_eq!(of("WEEK(HSL)", 9), [Some(10.5), Some(4.5), None]);
}

/// Of three stocks' bars on the ten decision days, 11 have no rate: they would pass as 0.
#[test]
fn a_stock_without_a_rate_meets_no_condition_on_it_and_the_run_says_so() {
    let (_folder, store) = stored(&home(), "turnover-run");
    let strategy = json!({"filters": [{"name": "quiet", "expr": ["LT", "turn", 2]}], "period": "day"});
    let backtest = Backtest::from_form(&value(&json!({"strategy": strategy, "cash": 100_000.0}))).unwrap();
    let way = Way {
        cache: None,
        go_on: &|_| true,
    };
    let whole = Ready::of(&backtest, &store, None, way)
        .unwrap()
        .whole(&mut |_| true)
        .unwrap();
    let picked = |row: usize| -> Vec<usize> {
        let of_day = whole.frames.picks.iter().filter(|pick| pick.row == row);
        of_day.map(|pick| pick.col).collect()
    };
    assert_eq!(
        (picked(3), picked(4), picked(5), picked(6)),
        (vec![0], vec![0], vec![1], vec![1])
    );
    let warning = whole
        .warnings
        .iter()
        .find(|warning| warning.code == "turnover_unknown")
        .unwrap();
    assert_eq!(warning.params, [("known_share".to_string(), Value::Float(19.0 / 30.0))]);
}

/// So a strategy without it keeps its number, and its runs theirs.
#[test]
fn only_a_strategy_that_reads_it_somewhere_has_a_higher_number() {
    let number = |form: serde_json::Value| {
        let strategy = Strategy::from_form(&value(&form)).unwrap();
        let of_run = used(&strategy)
            .into_iter()
            .find(|(name, _)| *name == "strategy")
            .unwrap()
            .1;
        assert_eq!(strategy.version(), of_run);
        of_run
    };
    let reads = json!({"name": "a", "expr": ["GT", ["MA", "turn", 5], 1]});
    assert_eq!(
        number(json!({"filters": [{"name": "a", "expr": ["GT", "volume", 1]}]})),
        2
    );
    for form in [
        json!({"filters": [{"name": "a", "expr": ["GT", "turn", 1], "enabled": false}]}),
        json!({"filters": [{"name": "g", "conditions": [reads]}]}),
        json!({"factors": [{"name": "a", "expr": "turn"}], "top_n": 1}),
        json!({"universe": ["GT", "turn", 1]}),
        json!({"sell": {"keep_when": reads}}),
    ] {
        assert_eq!(number(form.clone()), 3, "{form}");
    }
}
