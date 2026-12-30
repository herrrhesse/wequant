//! A strategy with a market condition from the screen to its run's trades, on three weeks worked out by hand.

mod common;

use common::home::{Home, Stock, weekdays};
use common::{call, detail, folder};
use serde_json::{Value, json};
use wq_service::Context;

const GAP: f64 = f64::NAN;

/// From Monday 5 January 2026 on. The index is above 3,000 but from the first Wednesday to the first Friday, and has
/// no bar on the third Wednesday and on the last day, the third Friday.
fn app(test: &str) -> Context {
    let mut index = vec![3100.0; 15];
    index[2..5].fill(2900.0);
    (index[12], index[14]) = (GAP, GAP);
    let stocks = vec![
        Stock::new("000001.SZ", "甲", &[10.0; 15]),
        Stock::new("000002.SZ", "乙", &[20.0; 15]),
    ];
    let root = folder(test);
    let home = Home::new(weekdays("2026-01-05", 15), stocks);
    Home { index, ..home }.write(&root);
    Context {
        home: Some(root),
        ..Context::default()
    }
}

/// The cheapest stock, at the end of each week.
fn strategy(otherwise: &str) -> Value {
    json!({
        "factors": [{"name": "price", "expr": "close", "prefer": "low"}],
        "top_n": 1,
        "market": {"index": "000300.SH", "expr": {"text": "C > 3000"}, "otherwise": otherwise}
    })
}

/// The run of it, and the run's id.
fn ran(app: &Context, otherwise: &str) -> (Value, String) {
    let request = json!({"strategy": strategy(otherwise), "benchmark": null});
    let found = call(app, "backtest", &request);
    let id = found["run_id"]
        .as_str()
        .unwrap_or_else(|| panic!("{found}"))
        .to_string();
    (found, id)
}

fn orders(app: &Context, id: &str) -> Vec<(String, String, String)> {
    let found = call(app, "runs_orders", &json!({"id": id}));
    let word = |row: &Value, field: &str| row[field].as_str().unwrap().to_string();
    let rows = found["rows"].as_array().unwrap().iter();
    rows.map(|row| (word(row, "date"), word(row, "side"), word(row, "cause")))
        .collect()
}

/// Bought on the first Tuesday, sold on the Thursday after the first close that does not meet it, and bought again on
/// the Monday after the next Friday, a rebalance day, that does.
#[test]
fn a_run_that_sells_all_says_when_and_why() {
    let app = app("market-sells");
    let (found, id) = ran(&app, "sell_all");
    let of = |date: &str, side: &str, cause: &str| (date.into(), side.into(), cause.into());
    assert_eq!(
        orders(&app, &id),
        [
            of("2026-01-06", "buy", "enter"),
            of("2026-01-08", "sell", "market"),
            of("2026-01-19", "buy", "enter")
        ]
    );
    let summary = json!({
        "index": "000300.SH", "name": "沪深300", "text": "CLOSE > 3000", "period": "day", "otherwise": "sell_all",
        "days": 15, "not_met": 3, "periods": [{"start": "2026-01-07", "end": "2026-01-09"}],
        "unknown": {"days": 2, "start": "2026-01-21", "end": "2026-01-23"}
    });
    assert_eq!(found["market"], summary);
    assert_eq!(call(&app, "runs_show", &json!({"id": id}))["market"], summary);
    let trades = call(&app, "runs_trades", &json!({"id": id}));
    assert_eq!(trades["rows"][0]["exit"], "market", "{trades}");

    let on = |date: &str| {
        let day = call(&app, "runs_day", &json!({"id": id, "date": date}));
        let market = &day["market"];
        json!([day["decision_day"], market["holds"], market["reason"], market["action"]])
    };
    assert_eq!(on("2026-01-07"), json!([false, false, null, "sell_all"]));
    assert_eq!(on("2026-01-09"), json!([true, false, null, "no_buys"]));
    assert_eq!(on("2026-01-16"), json!([true, true, null, null]));
    assert_eq!(on("2026-01-21"), json!([false, null, "no_bar", null]));
    let explained = call(
        &app,
        "explain",
        &json!({"run": id, "code": "000001.SZ", "date": "2026-01-09"}),
    );
    assert_eq!(
        (&explained["role"], &explained["market"]["holds"]),
        (&json!("none"), &json!(false))
    );
}

/// The rebalance day that finds it not met counts until the next one.
#[test]
fn a_run_that_only_stops_buying_looks_at_its_rebalance_days() {
    let app = app("market-stops");
    let (found, id) = ran(&app, "no_buys");
    assert_eq!(orders(&app, &id), [("2026-01-06".into(), "buy".into(), "enter".into())]);
    let market = &found["market"];
    assert_eq!(
        json!([market["days"], market["not_met"], market["periods"], market["unknown"]]),
        json!([3, 1, [{"start": "2026-01-09", "end": "2026-01-15"}], null])
    );
}

/// With the holdings of a simulation they are sold; without them the day counts as a rebalance day.
#[test]
fn a_screen_says_what_the_market_makes_of_the_day() {
    let app = app("market-screen");
    let screen = |date: &str, simulate: Value| {
        let request = json!({"strategy": strategy("sell_all"), "date": date, "simulate": simulate});
        call(&app, "screen", &request)
    };
    let held = screen("2026-01-07", json!({"start": "2026-01-05"}));
    let holding = &held["holdings"]["rows"][0];
    assert_eq!(
        json!([holding["code"], holding["action"], holding["cause"]]),
        json!(["000001.SZ", "sell", "market"]),
        "{held}"
    );
    assert_eq!(
        (&held["market"]["holds"], &held["market"]["action"]),
        (&json!(false), &json!("sell_all"))
    );

    let last = screen("2026-01-23", Value::Null);
    let market = &last["market"];
    assert_eq!(market["text"], "C > 3000", "as it was written");
    assert_eq!(
        json!([market["holds"], market["reason"], market["action"]]),
        json!([null, "no_bar", "no_buys"])
    );
    let rows = last["rows"].as_array().unwrap().iter();
    let rows: Vec<_> = rows
        .map(|row| json!([row["rank"], row["role"], row["weight"]]))
        .collect();
    assert_eq!(rows, [json!([1, "none", null]), json!([2, "none", null])]);
    let warning = &last["warnings"][0];
    assert_eq!(warning["code"], "market_day_no_bar");
    assert_eq!(
        warning["params"],
        json!({"index": "000300.SH", "name": "沪深300", "day": "2026-01-23"})
    );

    let met = screen("2026-01-22", Value::Null);
    assert_eq!(
        (&met["market"]["action"], &met["rows"][0]["role"]),
        (&Value::Null, &json!("target"))
    );
}

#[test]
fn a_condition_that_cannot_be_looked_at_is_refused_where_it_is_written() {
    let app = app("market-refused");
    let mut other = strategy("no_buys");
    other["market"]["index"] = json!("000905.SH");
    let place = json!(["strategy", "market", "index"]);
    for operation in ["screen", "backtest"] {
        let found = call(&app, operation, &json!({"strategy": other}));
        let (code, loc, _) = detail(&found);
        assert_eq!((code, loc), ("no_index_bars", &place), "{operation}");
    }
    let checked = |text: &str| {
        let found = call(&app, "formula_check", &json!({"text": text, "role": "market"}));
        let error = &found["errors"][0];
        json!([error["code"], error["token"]])
    };
    let points = call(&app, "formula_check", &json!({"text": "C > 3000", "role": "market"}));
    assert_eq!(
        (&points["ok"], &points["warnings"]),
        (&json!(true), &json!([])),
        "points are not adjusted"
    );
    assert_eq!(checked("C > MA(C, 5) AND HSL > 1"), json!(["not_on_index", "HSL"]));
    assert_eq!(checked("INDEXC > 3000"), json!(["formula_no_data", "INDEXC"]));
}
