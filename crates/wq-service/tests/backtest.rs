//! backtest, runs_rerun, a screen with simulated holdings and the explanation of a run: a run worked out by hand, and
//! on a made-up market what must hold whatever the data, from the backtest to the run read again.

mod common;

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::home::{Home, Stock, market, weekdays};
use common::{call, detail, folder};
use serde_json::{Value, json};
use wq_service::jobs::Queue;
use wq_service::models::JobInfo;
use wq_service::{Context, events};
use wq_store::{RecordFile, record_bytes};

struct App(Context);

impl App {
    fn on(home: &Home, test: &str) -> App {
        let root: PathBuf = folder(test);
        home.write(&root);
        App(Context {
            home: Some(root),
            ..Context::default()
        })
    }

    fn ask(&self, operation: &str, request: Value) -> Value {
        call(&self.0, operation, &request)
    }

    fn run_file(&self, id: &Value) -> PathBuf {
        let name = format!("{}.wqrun", id.as_str().unwrap());
        self.0.home.as_ref().unwrap().join("runs").join(name)
    }

    /// Changes a document of an archived run.
    fn change(&self, id: &Value, document: &str, change: impl Fn(&mut Value)) {
        let path = self.run_file(id);
        let file = RecordFile::open(&path).unwrap();
        let part = |name: &str| file.part(name).unwrap().unwrap().into_owned();
        let changed = |name: &str| match name == document {
            true => {
                let mut value: Value = serde_json::from_slice(&part(name)).unwrap();
                change(&mut value);
                serde_json::to_vec(&value).unwrap()
            }
            false => part(name),
        };
        let parts = file
            .parts()
            .iter()
            .map(|part| (part.name.as_str(), changed(&part.name)));
        let bytes = record_bytes(&parts.collect::<Vec<_>>()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
}

/// The best gain over a day, looked at every day, all the money in it.
fn best() -> Value {
    json!({
        "factors": [{"name": "gain", "expr": ["DIV", "close", ["REF", "close", 1]]}],
        "top_n": 1,
        "period": "day"
    })
}

/// No costs but the taxes and fees that the rules have.
fn free() -> Value {
    json!({"commission_rate": 0.0, "min_commission": 0.0, "slippage_bps": 0.0})
}

/// 甲 gains most on Tuesday and Wednesday, 乙 on Thursday.
fn two() -> Home {
    let stocks = vec![
        Stock::new("000001.SZ", "甲", &[10.0, 10.5, 10.6, 10.6, 10.6]),
        Stock::new("000002.SZ", "乙", &[10.0, 10.0, 10.0, 10.8, 10.8]),
    ];
    Home::new(weekdays("2026-01-05", 5), stocks)
}

fn list<'v>(value: &'v Value, field: &str) -> &'v Vec<Value> {
    value[field].as_array().unwrap_or_else(|| panic!("no {field}: {value}"))
}

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap_or_else(|| panic!("{value} is no number"))
}

/// Bought on Wednesday at 10.60: 9,400 shares for 99,640 and a transfer fee of 1.00, which leaves 359.00. Sold on
/// Friday at the same price, less a stamp tax of 49.82 and 1.00; and 9,200 of the other at 10.80 for 99,360 and 0.99.
#[test]
fn a_backtest_buys_the_day_after_what_it_chose_and_pays_the_fees_of_the_rules() {
    let app = App::on(&two(), "backtest-two");
    let request = json!({"strategy": best(), "cash": 100_000.0, "execution": free(), "report": true});
    let found = app.ask("backtest", request);
    assert_eq!(
        [&found["start"], &found["end"], &found["run_days"], &found["decisions"]],
        [&json!("2026-01-05"), &json!("2026-01-09"), &json!(4), &json!(4)]
    );
    assert_eq!(
        (&found["orders"]["filled"], &found["orders"]["total"]),
        (&json!(3), &json!(3))
    );
    let end = 99_360.0 + 359.0 + 99_640.0 - 49.82 - 1.0 - 99_360.0 - 0.99;
    let gained = number(&found["metrics"]["total_return"]["value"]);
    assert!((gained - (end / 100_000.0 - 1.0)).abs() < 1e-12, "{gained}");

    let shown = app.ask("runs_show", json!({"id": found["run_id"]}));
    let cash: Vec<f64> = list(&shown, "daily").iter().map(|day| number(&day["cash"])).collect();
    assert_eq!(cash, [100_000.0, 100_000.0, 359.0, 359.0, 587.19]);
    let same = ["metrics", "orders", "warnings", "strategy_hash", "data_version_name"];
    for field in same {
        assert_eq!(shown[field], found[field], "{field}");
    }
    assert_eq!(
        app.ask("runs_report", json!({"id": found["run_id"]}))["report"],
        found["report"]
    );
}

/// Of the same run: the first stock was bought for 99,641.00 and sold for 99,589.18, the second bought for 99,360.99
/// and is worth 99,360.00 at the end.
#[test]
fn a_run_s_trades_say_what_each_stock_made() {
    let app = App::on(&two(), "backtest-trades");
    let run = app.ask(
        "backtest",
        json!({"strategy": best(), "cash": 100_000.0, "execution": free()}),
    );
    let ended = app.ask("runs_trades", json!({"id": run["run_id"]}));
    let near = |value: &Value, expected: f64| assert!((number(value) - expected).abs() < 1e-9, "{value}: {expected}");
    assert_eq!(ended["total"], 1);
    let row = &ended["rows"][0];
    assert_eq!(
        json!([
            row["code"],
            row["name"],
            row["bought"],
            row["sold"],
            row["days"],
            row["value"]
        ]),
        json!(["000001.SZ", "甲", "2026-01-07", "2026-01-09", 2, null])
    );
    assert_eq!(
        (&row["exit"], &row["cause"]),
        (&json!("rebalance"), &json!("exit_rank"))
    );
    near(&row["invested"], 99_641.0);
    near(&row["returned"], 99_589.18);
    near(&row["profit"], -51.82);
    near(&row["profit_rate"], -51.82 / 99_641.0);

    let held = app.ask("runs_trades", json!({"id": run["run_id"], "held": true}));
    let row = &held["rows"][0];
    assert_eq!(
        json!([
            held["total"],
            row["code"],
            row["bought"],
            row["sold"],
            row["days"],
            row["exit"],
            row["cause"]
        ]),
        json!([1, "000002.SZ", "2026-01-09", null, 1, null, null])
    );
    near(&row["value"], 99_360.0);
    near(&row["profit"], -0.99);
    for page in [&ended, &held] {
        assert_eq!(
            (&page["closed"]["trades"], &page["held"]["count"]),
            (&json!(1), &json!(1))
        );
        assert_eq!(
            (&page["closed"]["losses"], &page["closed"]["mean_gain"]),
            (&json!(1), &json!(null))
        );
        assert_eq!(page["by_exit"], json!([{"exit": "rebalance", "stats": page["closed"]}]));
        near(&page["closed"]["profit"], -51.82);
        near(&page["held"]["profit"], -0.99);
    }
}

/// Bought on the second day and sold on the fifth, after three closes; bought again on the sixth.
#[test]
fn a_stock_sold_for_how_long_it_was_held_was_held_that_many_days() {
    let close: Vec<f64> = (0..12).map(|day| 10.0 + f64::from(day) / 10.0).collect();
    let home = Home::new(weekdays("2026-01-05", 12), vec![Stock::new("000001.SZ", "甲", &close)]);
    let app = App::on(&home, "backtest-trades-days");
    let strategy = json!({
        "factors": [{"name": "price", "expr": "close"}],
        "top_n": 1,
        "period": "day",
        "sell": {"max_hold_days": 3}
    });
    let run = app.ask("backtest", json!({"strategy": strategy}));
    let ended = app.ask(
        "runs_trades",
        json!({"id": run["run_id"], "sort": "bought", "descending": false}),
    );
    let rows = list(&ended, "rows");
    assert_eq!(
        (&rows[0]["bought"], &rows[0]["sold"]),
        (&json!("2026-01-06"), &json!("2026-01-09"))
    );
    assert!(rows.len() > 1);
    for row in rows {
        assert_eq!((&row["days"], &row["exit"]), (&json!(3), &json!("max_hold")), "{row}");
    }
}

/// Bought on the second day, gone from the sixth on: a company that was forced to leave is worth nothing.
#[test]
fn a_stock_that_leaves_the_market_ends_its_trade() {
    let close = [[10.0; 5], [f64::NAN; 5]].concat();
    let gone = Stock {
        left: Some(("forced", Some("2026-01-12"))),
        ..Stock::new("000001.SZ", "甲", &close)
    };
    let stocks = vec![gone, Stock::new("000002.SZ", "乙", &[9.0; 10])];
    let app = App::on(&Home::new(weekdays("2026-01-05", 10), stocks), "backtest-trades-gone");
    let dearest = json!({"factors": [{"name": "price", "expr": "close"}], "top_n": 1, "period": "day"});
    let run = app.ask("backtest", json!({"strategy": dearest}));
    let ended = app.ask("runs_trades", json!({"id": run["run_id"]}));
    let [row] = &list(&ended, "rows")[..] else {
        panic!("{ended}");
    };
    assert_eq!(
        json!([
            row["code"],
            row["bought"],
            row["sold"],
            row["days"],
            row["exit"],
            row["returned"]
        ]),
        json!(["000001.SZ", "2026-01-06", "2026-01-12", 4, "delisting", 0.0])
    );
    assert_eq!(number(&row["profit"]), -number(&row["invested"]));
}

/// On a made-up market: the summaries, the pages, the file and the run's equity agree.
#[test]
fn a_run_s_trades_add_up_to_what_it_made() {
    let app = App::on(&market("2026-01-05", 80, 60, 7), "backtest-trades-sum");
    let id = app.ask("backtest", json!({"strategy": ruled(), "start": "2026-02-02"}))["run_id"].clone();
    let ask = |more: Value| {
        let mut request = json!({"id": id, "limit": 500});
        request
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        app.ask("runs_trades", request)
    };
    let (ended, held) = (ask(json!({})), ask(json!({"held": true})));
    let profit = |rows: &[Value]| rows.iter().map(|row| number(&row["profit"])).sum::<f64>();
    let made = profit(list(&ended, "rows")) + profit(list(&held, "rows"));
    let shown = app.ask("runs_show", json!({"id": id}));
    let days = list(&shown, "daily");
    let gained = number(&days.last().unwrap()["equity"]) - number(&days[0]["cash"]);
    assert!((made - gained).abs() < 1e-6, "{made} of {gained}");
    let summed = number(&ended["closed"]["profit"]) + number(&ended["held"]["profit"]);
    assert!((summed - gained).abs() < 1e-6, "{summed} of {gained}");

    let exits = list(&ended, "by_exit");
    assert!(exits.len() > 1, "{exits:?}");
    for exit in exits {
        let of = ask(json!({"exit": exit["exit"]}));
        assert_eq!(
            (&of["total"], &of["closed"]),
            (&exit["stats"]["trades"], &ended["closed"])
        );
        assert!(list(&of, "rows").iter().all(|row| row["exit"] == exit["exit"]));
    }
    for sort in ["days", "invested", "profit", "profit_rate"] {
        let sorted = ask(json!({"sort": sort}));
        assert!(
            list(&sorted, "rows").is_sorted_by(|a, b| number(&a[sort]) >= number(&b[sort])),
            "{sort}"
        );
    }
    let second = ask(json!({"offset": 3, "limit": 2}));
    assert_eq!(list(&second, "rows")[..], list(&ended, "rows")[3..5]);

    let file = app.ask("runs_table_export", json!({"id": id, "table": "trades"}));
    let text = std::fs::read_to_string(file["path"].as_str().unwrap()).unwrap();
    let lines: Vec<Vec<&str>> = text
        .trim_end()
        .lines()
        .skip(1)
        .map(|line| line.split(',').collect())
        .collect();
    let oldest = ask(json!({"descending": false}));
    let rows = list(&oldest, "rows").iter().chain(list(&held, "rows"));
    assert_eq!(lines.len(), list(&ended, "rows").len() + list(&held, "rows").len());
    for (line, row) in lines.iter().zip(rows) {
        assert_eq!(
            line[0],
            if row["sold"].is_null() {
                "还持有"
            } else {
                "已清仓"
            }
        );
        assert_eq!(
            (line[1], line[3]),
            (row["code"].as_str().unwrap(), row["bought"].as_str().unwrap())
        );
        assert_eq!(line[9].parse::<f64>().unwrap(), number(&row["profit"]));
        assert_eq!(line[11].is_empty(), row["cause"].is_null(), "{line:?}");
    }
}

/// Bought in halves by two factors, with sell rules: what must be of any run, and of the same one asked for again.
fn ruled() -> Value {
    json!({
        "filters": [{"name": "traded", "expr": ["GT", "volume", 0]}],
        "factors": [
            {"name": "gain", "expr": ["DIV", "adj_close", ["REF", "adj_close", 5]]},
            {"name": "small", "expr": "amount", "prefer": "low"}
        ],
        "top_n": 5,
        "period": "day",
        "every": 3,
        "backups": 2,
        "sell": {"stop_loss": 0.03, "take_profit": 0.05, "cooldown_days": 2}
    })
}

#[test]
fn a_run_is_the_same_when_it_is_asked_for_again_or_computed_again() {
    let app = App::on(&market("2026-01-05", 80, 60, 7), "backtest-again");
    let request = json!({"strategy": ruled(), "start": "2026-02-02"});
    let first = app.ask("backtest", request.clone());
    let kept = std::fs::read(app.run_file(&first["run_id"])).unwrap();
    assert_eq!(app.ask("backtest", request), first);
    assert_eq!(
        std::fs::read(app.run_file(&first["run_id"])).unwrap(),
        kept,
        "the record stays"
    );

    let unsaved = app.ask("backtest", json!({"strategy": ruled(), "save": false}));
    let runs = app.ask("runs_list", json!({}));
    assert_eq!((&runs["total"], &unsaved["saved"]), (&json!(1), &json!(false)));
    assert_eq!(runs["rows"][0]["rerunnable"], true);

    let again = app.ask("runs_rerun", json!({"id": first["run_id"]}));
    assert_eq!((&again["identical"], &again["notes"]), (&json!(true), &json!([])));

    let shown = app.ask("runs_show", json!({"id": first["run_id"]}));
    for day in list(&shown, "daily") {
        let (cash, equity) = (number(&day["cash"]), number(&day["equity"]));
        assert!(
            cash >= 0.0 && (cash + number(&day["invested"]) - equity).abs() < 1e-6,
            "{day}"
        );
        assert!(number(&day["exposure"]) <= 1.0, "{day}");
    }
}

/// The name is no part of what was run. The one a run has stays, whether its results are the same or others, for the
/// user may have given it; one that has none takes the new one.
#[test]
fn a_backtest_names_a_run_that_has_no_name() {
    let app = App::on(&two(), "backtest-named");
    let ask = |name: Value| {
        let found = app.ask("backtest", json!({"strategy": best(), "name": name}));
        (found["run_id"].clone(), found["name"].clone())
    };
    let (id, unnamed) = ask(Value::Null);
    let kept = || app.ask("runs_show", json!({"id": id}))["name"].clone();
    assert_eq!((&unnamed, kept()), (&Value::Null, Value::Null));
    let made = app.ask("runs_show", json!({"id": id}))["created_at"].clone();
    assert_eq!((ask(json!(" 甲 ")), kept()), ((id.clone(), json!("甲")), json!("甲")));
    assert_eq!(
        app.ask("runs_show", json!({"id": id}))["created_at"],
        made,
        "it is the run that was there"
    );
    for name in [json!("乙"), Value::Null] {
        assert_eq!((ask(name), kept()), ((id.clone(), json!("甲")), json!("甲")));
    }
    app.change(&id, "metrics.json", |metrics| {
        metrics["metrics"]["total_return"]["value"] = json!(9.9);
    });
    let found = app.ask("backtest", json!({"strategy": best(), "name": "乙"}));
    assert_eq!(
        (&found["warnings"][0]["code"], &found["name"]),
        (&json!("run_replaced"), &json!("甲"))
    );
    assert_eq!(kept(), "甲");
    let unsaved = app.ask("backtest", json!({"strategy": best(), "name": "乙", "save": false}));
    assert_eq!(unsaved["name"], Value::Null);
}

/// The record of another program's numbers makes way, and the user is told which; one that is damaged, too.
#[test]
fn a_run_with_other_results_takes_the_place_of_the_one_that_is_there() {
    let app = App::on(&two(), "backtest-replaced");
    let request = json!({"strategy": best()});
    let first = app.ask("backtest", request.clone());
    let id = &first["run_id"];
    app.change(id, "metrics.json", |metrics| {
        metrics["metrics"]["max_drawdown"]["value"] = json!(-0.5)
    });
    let compared = app.ask("runs_rerun", json!({"id": id}));
    assert_eq!(compared["identical"], false);
    assert_eq!(
        compared["differences"].as_object().unwrap().keys().collect::<Vec<_>>(),
        ["metrics.json"]
    );

    let second = app.ask("backtest", request.clone());
    let replaced = &list(&second, "warnings")[0];
    assert_eq!(replaced["code"], "run_replaced");
    assert!(
        replaced["params"]["what"].as_str().unwrap().contains("最大回撤"),
        "{replaced}"
    );
    assert_eq!(app.ask("runs_rerun", json!({"id": id}))["identical"], true);

    std::fs::write(app.run_file(id), "nothing").unwrap();
    assert_eq!(app.ask("backtest", request), first);
    assert_eq!(app.ask("runs_rerun", json!({"id": id}))["identical"], true);
}

/// A run of older rules, one of a newer WeQuant's, and one whose data are gone or another data folder's.
#[test]
fn a_run_that_cannot_be_computed_again_is_not_offered_and_says_why() {
    type Change = (&'static str, fn(&mut Value), &'static str);
    let changes: [Change; 3] = [
        (
            "older",
            |run| run["inputs"]["versions"]["strategy"] = json!(0),
            "run_outdated",
        ),
        (
            "newer",
            |run| run["inputs"]["versions"]["strategy"] = json!(999),
            "saved_by_newer",
        ),
        (
            "gone",
            |run| run["inputs"]["data_key"] = json!("another"),
            "version_not_kept",
        ),
    ];
    for (name, change, code) in changes {
        let app = App::on(&two(), &format!("backtest-no-rerun-{name}"));
        let app = with_jobs(app, &format!("backtest-no-rerun-{name}-queue"));
        let id = app.ask("backtest", json!({"strategy": best()}))["run_id"].clone();
        app.change(&id, "run.json", |run| {
            change(run);
            let inputs = wq_service::pyjson::loads(&run["inputs"].to_string()).unwrap();
            run["id"] = json!(wq_core::canonical::digest(&wq_service::pyjson::form(&inputs)));
        });
        let changed: Value = serde_json::from_slice(
            &RecordFile::open(&app.run_file(&id))
                .unwrap()
                .part("run.json")
                .unwrap()
                .unwrap(),
        )
        .unwrap();
        std::fs::rename(app.run_file(&id), app.run_file(&changed["id"])).unwrap();
        assert_eq!(
            app.ask("runs_list", json!({}))["rows"][0]["rerunnable"],
            false,
            "{name}"
        );
        let refused = app.ask("runs_rerun", json!({"id": changed["id"]}));
        assert_eq!(detail(&refused).0, code, "{name}");
        assert!(!detail(&refused).2.is_empty(), "{name}: no hint");
        let start = json!({"kind": "runs_rerun", "request": {"id": changed["id"]}});
        let refused = app.ask("jobs_start", start);
        let (found, at, _) = detail(&refused);
        assert_eq!((found, at), (code, &json!(["request", "id"])));
    }
}

/// The oldest go once there are more than the limit allows; the one just saved stays, though it alone is beyond it.
#[test]
fn a_saved_run_makes_room_for_itself() {
    let app = App::on(&two(), "backtest-room");
    app.ask("settings_update", json!({"runs_limit_gb": 1e-6}));
    let mut ids = Vec::new();
    for cash in [100_000.0, 200_000.0] {
        ids.push(app.ask("backtest", json!({"strategy": best(), "cash": cash}))["run_id"].clone());
        let runs = app.ask("runs_list", json!({}));
        assert_eq!(
            (&runs["total"], &runs["rows"][0]["id"]),
            (&json!(1), ids.last().unwrap())
        );
    }
}

#[test]
fn a_refused_backtest_says_which_field_of_the_request_it_is() {
    let app = App::on(&two(), "backtest-refused");
    let late = json!({"strategy": best(), "start": "2026-01-09"});
    let unknown = json!({"strategy": best(), "benchmark": "000905.SH"});
    let mut before = best();
    before["anchor"] = json!("2026-01-04");
    for (request, code, loc) in [
        (late, "out_of_range", json!(["end"])),
        (unknown, "no_data", json!(["benchmark"])),
        (
            json!({"strategy": best(), "end": "2025-12-31"}),
            "not_a_trading_day",
            json!(["end"]),
        ),
        (
            json!({"strategy": before}),
            "not_a_trading_day",
            json!(["strategy", "anchor"]),
        ),
    ] {
        let refused = app.ask("backtest", request.clone());
        let (found, at, _) = detail(&refused);
        assert_eq!((found, at), (code, &loc), "{request}");
    }
    assert!(!app.0.home.as_ref().unwrap().join("runs").exists());
}

/// What a simulation holds on a day is what the run that ends there held, chosen from as that run would.
#[test]
fn simulated_holdings_are_those_of_the_backtest_to_that_day() {
    let app = App::on(&market("2026-01-05", 80, 60, 11), "backtest-simulated");
    let day = "2026-04-14";
    let simulate = json!({"start": "2026-02-02", "cash": 500_000.0});
    let screened = app.ask(
        "screen",
        json!({"strategy": ruled(), "date": day, "simulate": simulate}),
    );
    let holdings = &screened["holdings"];
    assert_eq!(holdings["simulated_from"], "2026-02-02");
    let run = app.ask(
        "backtest",
        json!({"strategy": ruled(), "start": "2026-02-02", "end": day, "cash": 500_000.0}),
    );
    let held = app.ask("runs_day", json!({"id": run["run_id"], "date": day}));
    let told = |rows: &Vec<Value>| {
        let row = |row: &Value| (row["code"].to_string(), number(&row["shares"]).to_bits());
        let mut rows: Vec<_> = rows.iter().map(row).collect();
        rows.sort();
        rows
    };
    assert_eq!(told(list(holdings, "rows")), told(list(&held, "positions")));
    assert!(!list(holdings, "rows").is_empty());
    for row in list(holdings, "rows") {
        assert_eq!(row["action"] == "sell", !row["cause"].is_null(), "{row}");
        assert_eq!(list(row, "rules").len(), 2, "{row}");
    }
    let codes: Vec<_> = list(&screened, "warnings")
        .iter()
        .map(|warning| &warning["code"])
        .collect();
    assert!(!codes.contains(&&json!("screen_without_holdings")));

    let refused = app.ask(
        "screen",
        json!({"strategy": ruled(), "date": day, "simulate": {"start": day}}),
    );
    assert_eq!(detail(&refused).1, &json!(["simulate", "start"]));
}

/// 2026-04-15 is a Wednesday: whom the strategy would not choose that day stays until a Friday leaves it out.
#[test]
fn only_a_rebalance_day_sells_whom_the_strategy_no_longer_chooses() {
    let app = App::on(&market("2026-01-05", 80, 60, 11), "backtest-rebalance-days");
    let mut strategy = ruled();
    (strategy["period"], strategy["every"]) = (json!("week"), json!(1));
    for (day, rebalances, next, expected) in [
        ("2026-04-15", false, "2026-04-17", json!(["keep", null])),
        ("2026-04-17", true, "2026-04-24", json!(["sell", "rebalance"])),
    ] {
        let screened = app.ask("screen", json!({"strategy": strategy, "date": day, "simulate": {}}));
        let holdings = &screened["holdings"];
        assert_eq!(holdings["rebalance_day"], rebalances, "{day}");
        assert_eq!(
            holdings["next_rebalance"],
            json!({"date": next, "source": "stored"}),
            "{day}"
        );
        let targets = list(&screened, "rows").iter().filter(|row| row["role"] == "target");
        let targets: Vec<_> = targets.map(|row| &row["code"]).collect();
        let left_out = list(holdings, "rows")
            .iter()
            .filter(|row| !targets.contains(&&row["code"]));
        let told: Vec<Value> = left_out.map(|row| json!([row["action"], row["cause"]])).collect();
        assert!(
            !told.is_empty() && told.iter().all(|told| *told == expected),
            "{day}: {told:?}"
        );
    }
}

/// Also every third day, whichever day the simulation would start on by itself.
#[test]
fn the_holdings_rebalance_on_the_days_that_the_schedule_names() {
    let app = App::on(&market("2025-01-06", 260, 20, 5), "backtest-same-schedule");
    for every in [3, 7] {
        let mut strategy = ruled();
        strategy["every"] = json!(every);
        let schedule = app.ask("strategy_schedule", json!({"strategy": strategy, "count": 2}));
        let screened = app.ask("screen", json!({"strategy": strategy, "simulate": {}}));
        let (named, holdings) = (&schedule["days"], &screened["holdings"]);
        let today = named[0]["date"] == screened["date"];
        assert_eq!(holdings["rebalance_day"], today, "every {every}");
        assert_eq!(holdings["next_rebalance"], named[usize::from(today)], "every {every}");
    }
}

/// Every stock a run decided about on a day, explained from the run: as the run's own page has it.
#[test]
fn an_explanation_of_a_run_says_what_the_run_did() {
    let app = App::on(&market("2026-01-05", 80, 60, 7), "backtest-explained");
    let id = &app.ask("backtest", json!({"strategy": ruled(), "start": "2026-02-02"}))["run_id"];
    let days = weekdays("2026-03-02", 5).into_iter().map(wq_store::date::iso);
    let days: Vec<Value> = days
        .map(|day| app.ask("runs_day", json!({"id": id, "date": day})))
        .collect();
    let decided = days.iter().position(|day| day["decision_day"] == true).unwrap();
    let (made, next, later) = (&days[decided], &days[decided + 1], &days[decided + 2]["date"]);
    let day = &made["date"];
    let mut rules = 0;
    for one in list(made, "decisions") {
        let code = &one["code"];
        let found = app.ask("explain", json!({"run": id, "date": day, "code": code}));
        for field in ["role", "weight", "raw_weight", "held", "action", "sell_reason"] {
            assert_eq!(found[field], one[field], "{code} {field}: {found}");
        }
        assert_eq!(found["next_day"], next["date"]);
        let orders: Vec<&Value> = list(next, "orders")
            .iter()
            .filter(|order| order["code"] == *code)
            .collect();
        assert_eq!(list(&found, "execution").iter().collect::<Vec<_>>(), orders, "{code}");
        let position = list(made, "positions").iter().any(|held| held["code"] == *code);
        assert_eq!(!found["rules"].is_null(), position, "{code}");
        rules += usize::from(position);
        // the day it is filled explains the same decision
        let filled = app.ask("explain", json!({"run": id, "date": next["date"], "code": code}));
        assert_eq!(filled, found, "{code}");
    }
    assert!(rules > 0);
    let refused = app.ask("explain", json!({"run": id, "date": later, "code": "000001.SZ"}));
    assert_eq!(
        (detail(&refused).0, detail(&refused).1),
        ("not_a_decision_day", &json!(["date"]))
    );
}

/// An app with a queue of jobs of its own.
fn with_jobs(mut app: App, test: &str) -> App {
    let settings = folder(test).join("settings.json");
    app.0.jobs = Some(Queue::beside(&settings));
    app
}

/// A job started and followed to its end, as the page does it.
fn finished(app: &App, kind: &str, request: Value) -> Value {
    let started = app.ask("jobs_start", json!({"kind": kind, "request": request}));
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        let job = app.ask("jobs_show", json!({"id": started["id"]}));
        if !["queued", "running"].contains(&job["state"].as_str().unwrap()) {
            return job;
        }
        assert!(Instant::now() < until, "{job}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// What was heard of a job that succeeded, in the order it happened: its end is told a moment after jobs_show knows it.
fn heard_to_the_end(heard: &Mutex<Vec<JobInfo>>, id: &Value) -> Vec<JobInfo> {
    let own = || {
        heard
            .lock()
            .unwrap()
            .iter()
            .filter(|job| *id == job.id)
            .cloned()
            .collect()
    };
    let mut found: Vec<JobInfo> = own();
    while !found.iter().any(|job| job.stage == "done") {
        std::thread::sleep(Duration::from_millis(1));
        found = own();
    }
    found.sort_by_key(|job| job.seq);
    found
}

/// The data folder is a copy nobody has used: from the backtest on it holds a run, so no later copy may go over it.
#[test]
fn a_backtest_and_the_same_again_run_as_jobs() {
    let app = App::on(&market("2026-01-05", 60, 40, 3), "backtest-job");
    let app = with_jobs(app, "backtest-job-queue");
    let unused = app.0.home.as_ref().unwrap().join(wq_store::relocate::MARK);
    std::fs::write(&unused, "{}").unwrap();
    let (heard, cancels) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new("")));
    let (hears, stops, context) = (heard.clone(), cancels.clone(), app.0.clone());
    events::listen(Box::new(move |job| {
        hears.lock().unwrap().push(job.clone());
        if job.stage == *stops.lock().unwrap() {
            call(&context, "jobs_cancel", &json!({"id": job.id}));
        }
    }));
    let backtest = finished(&app, "backtest", json!({"strategy": ruled()}));
    assert_eq!((&backtest["state"], unused.exists()), (&json!("succeeded"), false));
    let result = app.ask("jobs_result", json!({"id": backtest["id"]}));
    let run = json!({"id": result["run_id"]});
    assert_eq!(app.ask("runs_show", run.clone())["id"], run["id"], "{result}");
    let again = finished(&app, "runs_rerun", run.clone());
    assert_eq!(
        app.ask("jobs_result", json!({"id": again["id"]}))["identical"],
        true,
        "{again}"
    );
    for (job, last) in [(&backtest, "run_save"), (&again, "run_compare")] {
        let own = heard_to_the_end(&heard, &job["id"]);
        let mut stages: Vec<&str> = own.iter().map(|job| job.stage.as_str()).collect();
        stages.dedup();
        assert_eq!(stages, ["queued", "start", "signals", "backtest", last, "done"]);
        assert!(own.is_sorted_by_key(|job| job.fraction), "{own:?}");
    }
    let kept = std::fs::read(app.run_file(&run["id"])).unwrap();
    *cancels.lock().unwrap() = "signals";
    assert_eq!(finished(&app, "runs_rerun", run.clone())["state"], "cancelled");
    *cancels.lock().unwrap() = "run_save";
    let other = json!({"strategy": ruled(), "cash": 50_000.0});
    assert_eq!(finished(&app, "backtest", other)["state"], "cancelled");
    events::stop_listening();
    let listed = app.ask("runs_list", json!({}));
    let runs: Vec<_> = list(&listed, "rows")
        .iter()
        .map(|run| (&run["id"], &run["cash"]))
        .collect();
    assert_eq!(runs, [(&run["id"], &json!(1_000_000.0))]);
    assert_eq!(std::fs::read(app.run_file(&run["id"])).unwrap(), kept);
}

/// The page sets it once the user has changed the strategy: nobody waits for the first answer.
#[test]
fn a_screen_nobody_waits_for_ends() {
    let mut app = App::on(&market("2026-01-05", 60, 40, 5), "screen-unwanted");
    let request = json!({"strategy": ruled(), "simulate": {}});
    app.0.unwanted = Some(Arc::new(AtomicBool::new(true)));
    assert_eq!(app.ask("screen", request.clone())["name"], "INTERRUPTED");
    app.0.unwanted = Some(Arc::default());
    assert!(!list(&app.ask("screen", request), "rows").is_empty());
}
