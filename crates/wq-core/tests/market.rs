//! Expressions over a whole market, worked through a few stocks at a time, and what a strategy makes of them: small
//! markets worked out by hand, and a made-up one where every way must give the same.

mod common;

use std::collections::HashMap;
use std::sync::Mutex;

use common::home::{Home, Stock, market, weekdays};
use common::stored;
use wq_core::backtest::anomalies::{Decided, signal_uses};
use wq_core::expr::{Ask, Cache, Cells, EvalError, Expr, evaluate, evaluate_market};
use wq_core::formula::compile_formula;
use wq_core::panel::{Load, Panel};
use wq_core::strategy::{Strategy, Way, choose, select};
use wq_store::Store;

fn tree(formula: &str) -> Expr {
    compile_formula(formula, "day", None).unwrap().expr
}

/// The formula's value for every stock on some rows, one list a row.
fn values(formula: &str, panel: &Panel, rows: &[usize]) -> Vec<Vec<f64>> {
    let expr = tree(formula);
    let ask = Ask {
        expr: &expr,
        rows,
        verdicts: false,
    };
    let found = evaluate_market(&[ask], panel, None, &|_| true).unwrap();
    let cells = Cells::clone(&found[0]).numbers();
    cells.rows().into_iter().map(|row| row.to_vec()).collect()
}

const GAP: f64 = f64::NAN;

/// Three stocks over four days, B without a bar on the third.
fn three() -> Home {
    let stocks = vec![
        Stock::new("000001.SZ", "甲", &[1.0, 2.0, 3.0, 4.0]),
        Stock::new("000002.SZ", "乙", &[4.0, 1.0, GAP, 6.0]),
        Stock::new("000003.SZ", "丙", &[2.0, 3.0, 5.0, 5.0]),
    ];
    Home::new(weekdays("2026-01-05", 4), stocks)
}

/// The ranks of the closes by day are 1 3 2, 2 1 3, 1 - 2 and 1 3 2; a stock's average is over its own bars.
#[test]
fn a_window_over_a_ranking_averages_the_ranks_of_each_day() {
    let (_folder, store) = stored(&three(), "ranks");
    let panel = Panel::load(&store, Load::default()).unwrap();
    assert_eq!(
        values("CS_RANK(C)", &panel, &[0, 3]),
        [[1.0, 3.0, 2.0], [1.0, 3.0, 2.0]]
    );
    assert_eq!(
        values("MA(CS_RANK(C),2)", &panel, &[1, 3]),
        [[1.5, 2.0, 2.5], [1.0, 2.0, 2.0]]
    );
}

/// More stocks than one part of the work holds, some listed late and some days without a bar.
#[test]
fn a_market_in_parts_gives_what_the_whole_gives() {
    let (_folder, store) = stored(&market("2024-01-02", 260, 45, 7), "parts");
    let panel = Panel::load(&store, Load::default()).unwrap();
    let rows = [0, 30, 130, 259];
    for formula in [
        "MA(C,20)",
        "SMA(C,9,1)-REF(C,3)",
        "CS_PCT(MA(C,5))",
        "MA(CS_RANK(V),3)>CS_RANK(C)",
        "CS_ZSCORE(EMA(CS_DEMEAN(C),5))*CS_RANK(V)",
        "IF(CS_RANK(C)>20,CS_RANK(CS_RANK(V)+C),0)",
    ] {
        let expr = tree(formula);
        let whole = evaluate(&expr, &panel, &HashMap::new()).unwrap();
        for (found, row) in values(formula, &panel, &rows).iter().zip(rows) {
            let expected = whole.view().row(row).to_vec();
            let same = |(a, b): (&f64, &f64)| a == b || (a.is_nan() && b.is_nan());
            assert!(
                found.iter().zip(&expected).all(same),
                "{formula} on day {row}: {found:?} {expected:?}"
            );
        }
    }
}

/// 45 stocks are six parts of the work, gone through three times: for each of two rankings, one inside the other, and
/// for what reads them.
#[test]
fn an_evaluation_says_how_much_of_it_is_done() {
    let (_folder, store) = stored(&market("2024-01-02", 5, 45, 7), "done");
    let panel = Panel::load(&store, Load::default()).unwrap();
    let expr = tree("CS_RANK(CS_RANK(V)+C)*2");
    let ask = Ask {
        expr: &expr,
        rows: &[4],
        verdicts: false,
    };
    let heard = Mutex::new(Vec::new());
    let go_on = |done: f64| {
        heard.lock().unwrap().push((done * 18.0).round() as usize);
        true
    };
    evaluate_market(&[ask], &panel, None, &go_on).unwrap();
    let mut heard = heard.into_inner().unwrap();
    heard.sort_unstable();
    assert_eq!(heard, (0..18).collect::<Vec<_>>());
}

#[test]
fn an_evaluation_told_to_stop_gives_no_values() {
    let (_folder, store) = stored(&three(), "stopped");
    let panel = Panel::load(&store, Load::default()).unwrap();
    let expr = tree("C");
    let ask = Ask {
        expr: &expr,
        rows: &[0],
        verdicts: false,
    };
    let found = evaluate_market(&[ask], &panel, None, &|_| false);
    assert!(matches!(found, Err(EvalError::Stopped)));
}

/// Values kept of one version of the data are not another's, though both are version 1 of the same days and stocks.
#[test]
fn kept_values_are_of_the_data_they_were_computed_from() {
    let (_first, before) = stored(&three(), "kept-1");
    let mut other = three();
    other.stocks[0].close[3] = 40.0;
    let (_second, after) = stored(&other, "kept-2");
    let (cache, expr) = (Cache::new(1 << 20), tree("C"));
    let ask = Ask {
        expr: &expr,
        rows: &[3],
        verdicts: false,
    };
    let close = |store: &Store| {
        let panel = Panel::load(store, Load::default()).unwrap();
        let found = evaluate_market(&[ask], &panel, Some(&cache), &|_| true).unwrap();
        Cells::clone(&found[0]).numbers()[(0, 0)]
    };
    assert_eq!([close(&before), close(&after), close(&before)], [4.0, 40.0, 4.0]);
}

fn strategy(form: serde_json::Value) -> Strategy {
    Strategy::from_form(&common::value(&form)).unwrap()
}

/// Whatever is picked, no weight is negative and they come to all of the money with what stays in cash.
#[test]
fn weights_and_cash_come_to_the_whole() {
    let (_folder, store) = stored(&market("2024-01-02", 120, 40, 11), "weights");
    let panel = Panel::load(&store, Load::default()).unwrap();
    let momentum = serde_json::json!([{"name": "x", "expr": ["DIV", "adj_close", ["REF", "adj_close", 20]]}]);
    let rows: Vec<usize> = (0..120).step_by(7).collect();
    for form in [
        serde_json::json!({"factors": momentum, "top_n": 5, "backups": 2}),
        serde_json::json!({"factors": momentum, "top_n": 5, "weighting": "score", "max_weight": 0.15}),
        serde_json::json!({"factors": momentum, "top_n": 3, "weighting": "formula", "formula": "adj_close"}),
        serde_json::json!({"filters": [{"name": "up", "expr": ["GT", "close", "preclose"]}]}),
    ] {
        let strategy = strategy(form);
        let way = Way {
            cache: None,
            go_on: &|_| true,
        };
        let (section, _) = select(&strategy, &panel, &rows, false, &[], way).unwrap();
        let nobody = vec![false; panel.codes().len()];
        for (i, row) in rows.iter().enumerate() {
            let choice = choose(&strategy, &section, i, &nobody);
            let all: f64 = choice.weight.iter().sum::<f64>() + choice.cash;
            let nothing = !choice.target.contains(&true);
            assert!(nothing || (all - 1.0).abs() < 1e-12, "{all} on day {row}");
            assert!(choice.weight.iter().all(|&weight| weight >= 0.0) && choice.cash >= 0.0);
        }
    }
}

/// A price noted on 7 January: a three-day average reads it on its own day and two bars later, and one more day on
/// where the stock had no bar between; the day before and a stock that reads volume alone do not.
#[test]
fn a_decision_uses_the_anomalies_its_window_holds() {
    let days = weekdays("2026-01-05", 7);
    let full = [10.0; 7];
    let gap = [10.0, 10.0, 10.0, GAP, 10.0, 10.0, 10.0];
    let home = Home::new(
        days.clone(),
        vec![
            Stock::new("000001.SZ", "甲", &full),
            Stock::new("000002.SZ", "乙", &gap),
        ],
    );
    let home = home
        .noted("000001.SZ", days[2], "price_noted")
        .noted("000002.SZ", days[2], "price_noted");
    let (_folder, store) = stored(&home, "noted");
    let panel = Panel::load(&store, Load::default()).unwrap();
    let average = strategy(serde_json::json!({
        "factors": [{"name": "x", "expr": ["MA", "adj_close", 3]}], "top_n": 1
    }));
    let used = |strategy: &Strategy, col: usize| -> Vec<usize> {
        let decided = |row| Decided {
            row,
            col,
            decision: "candidate",
        };
        let decided: Vec<Decided> = (0..7).map(decided).collect();
        let uses = signal_uses(strategy, &panel, &decided).unwrap();
        uses.iter().map(|used| used.row).collect()
    };
    assert_eq!(used(&average, 0), [2, 3, 4]);
    assert_eq!(used(&average, 1), [2, 3, 4, 5], "no bar on the fourth day");
    let volume = strategy(serde_json::json!({"factors": [{"name": "x", "expr": "volume"}], "top_n": 1}));
    assert_eq!(used(&volume, 0), Vec::<usize>::new());
}
