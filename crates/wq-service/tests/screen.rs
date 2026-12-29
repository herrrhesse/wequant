//! screen and explain, the formula trial that ranks among every stock and the code check's trial, on small markets
//! worked out by hand; and on a made-up one, what must hold whatever the data.

mod common;

use std::path::PathBuf;

use common::home::{Home, Stock, market, weekdays};
use common::{call, detail, folder};
use serde_json::{Value, json};
use wq_service::Context;

const GAP: f64 = f64::NAN;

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
}

/// Seven stocks over five days, from Monday 5 January 2026. The gain over two days on the last: 甲 +50 %, 乙 +20 %,
/// 丙 +30 %; 丁 is ST, 戊 has no bar that day, 己 fell, 庚 came the day before.
fn seven() -> Home {
    let special = Stock {
        st: true,
        ..Stock::new("000004.SZ", "丁", &[10.0, 10.0, 10.0, 11.0, 12.0])
    };
    let stocks = vec![
        Stock::new("000001.SZ", "甲", &[10.0, 10.0, 10.0, 12.0, 15.0]),
        Stock::new("000002.SZ", "乙", &[10.0, 10.0, 10.0, 11.0, 12.0]),
        Stock::new("000003.SZ", "丙", &[10.0, 10.0, 10.0, 11.0, 13.0]),
        special,
        Stock::new("000005.SZ", "戊", &[10.0, 10.0, 10.0, 11.0, GAP]),
        Stock::new("000006.SZ", "己", &[10.0, 10.0, 10.0, 9.0, 8.0]),
        Stock::new("000007.SZ", "庚", &[GAP, GAP, GAP, 10.0, 11.0]),
    ];
    Home::new(weekdays("2026-01-05", 5), stocks)
}

/// The two best gains over two days among stocks that rose, one backup.
fn rising() -> Value {
    json!({
        "pool": {"exclude_st": true},
        "filters": [{"name": "rose", "expr": ["GT", "close", "preclose"]}],
        "factors": [{"name": "gain", "expr": ["DIV", "adj_close", ["REF", "adj_close", 2]]}],
        "top_n": 2,
        "backups": 1
    })
}

fn near(found: &Value, expected: f64) -> bool {
    (found.as_f64().unwrap() - expected).abs() < 1e-12
}

fn each<'a>(list: &'a Value, field: &str) -> Vec<&'a Value> {
    list.as_array().unwrap().iter().map(|item| &item[field]).collect()
}

#[test]
fn a_screen_ranks_what_is_left_and_says_what_turned_the_others_away() {
    let app = App::on(&seven(), "screen-seven");
    let found = app.ask("screen", json!({"strategy": rising()}));
    assert_eq!(
        (&found["date"], &found["next_day"]),
        (&json!("2026-01-09"), &Value::Null)
    );
    let funnel: Vec<(&str, i64, i64)> = found["funnel"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| {
            let number = |field: &str| step[field].as_i64().unwrap_or(-1);
            (step["step"].as_str().unwrap(), number("passed"), number("left"))
        })
        .collect();
    assert_eq!(
        funnel,
        [
            ("listed", 7, 7),
            ("bar", 6, 6),
            ("universe", 6, 6),
            ("exclude_st", 5, 5),
            ("rose", 4, 4),
            ("scored", 3, 3),
            ("targets", 2, 2),
            ("backups", 1, 1)
        ]
    );
    assert_eq!(each(&found["rows"], "code"), ["000001.SZ", "000003.SZ", "000002.SZ"]);
    assert_eq!(each(&found["rows"], "name"), ["甲", "丙", "乙"]);
    assert_eq!(each(&found["rows"], "role"), ["target", "target", "backup"]);
    assert_eq!(each(&found["rows"], "weight"), [&json!(0.5), &json!(0.5), &Value::Null]);
    // the percentiles among three: 3/3, 2/3 and 1/3, all of the score
    for (score, thirds) in each(&found["rows"], "score").into_iter().zip([3.0, 2.0, 1.0]) {
        assert!(near(score, thirds / 3.0), "{score}");
    }
    assert!(near(&found["rows"][1]["factors"][0]["value"], 1.3));
    let turned: Vec<(&str, &str, &Value)> = found["rejects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["name"].as_str().unwrap(), r["step"].as_str().unwrap(), &r["missing"]))
        .collect();
    assert_eq!(
        turned,
        [
            ("丁", "exclude_st", &Value::Null),
            ("戊", "bar", &Value::Null),
            ("己", "rose", &Value::Null),
            ("庚", "scored", &json!("gain"))
        ]
    );
    assert_eq!(found["warnings"], json!([]));
}

/// 己 closed at 8: neither condition of the group holds, and both say what they read. 戊 has
/// no bar, so the group never judged it.
#[test]
fn a_stock_a_group_turned_away_shows_what_each_of_its_conditions_read() {
    let app = App::on(&seven(), "screen-group");
    let formula = json!({"text": "PRICE:=CLOSE;\nCHEAP:=PRICE<9;\nCHEAP AND CLOSE>8.5"});
    let group = json!({"name": "either", "mode": "any", "conditions": [
        {"name": "dear", "expr": ["GE", "close", 10]},
        {"name": "between", "expr": formula},
    ]});
    let strategy = json!({"filters": [group], "factors": [{"name": "price", "expr": "close"}], "top_n": 2});
    let found = app.ask("screen", json!({"strategy": strategy}));
    let turned = found["rejects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["step"] == "either");
    let members = turned.expect("a stock the group turned away")["members"]
        .as_array()
        .unwrap();
    let (dear, between) = (&members[0], &members[1]);
    assert_eq!((&dear["name"], &dear["passed"]), (&json!("dear"), &json!(false)));
    assert_eq!(
        (&dear["value"], &dear["op"], &dear["threshold"]),
        (&json!(8.0), &json!("ge"), &json!(10.0))
    );
    let lines = each(&found["formula_lines"]["between"], "name");
    let read: Vec<(&Value, &Value)> = lines
        .into_iter()
        .zip(between["formula_values"].as_array().unwrap())
        .collect();
    assert_eq!(read, [(&json!("CHEAP"), &json!(1.0)), (&json!("PRICE"), &json!(8.0))]);
}

/// A made-up market has no member list of 中证1000: whatever is asked about it, the answer says that it picks nothing.
#[test]
fn an_index_the_data_has_no_member_list_of_is_said_to_pick_nothing() {
    let app = App::on(&seven(), "screen-unlisted");
    let strategy = json!({"pool": {"index": "000852.SH"}, "factors": [{"name": "price", "expr": "close"}], "top_n": 2});
    let checked = app.ask("strategy_validate", json!({"strategy": strategy}));
    let screened = app.ask("screen", json!({"strategy": strategy}));
    for answer in [&checked, &screened] {
        let told = answer["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["code"] == "index_not_in_data");
        assert_eq!(
            told.expect("the warning")["params"],
            json!({"name": "中证1000"}),
            "{answer}"
        );
    }
    assert_eq!(screened["rows"], json!([]));
}

/// The day before the last: every gain is over 7 January, a day of all tens, and 庚 has its first bar.
#[test]
fn a_screen_of_an_earlier_day_knows_nothing_later() {
    let app = App::on(&seven(), "screen-earlier");
    let found = app.ask("screen", json!({"strategy": rising(), "date": "2026-01-08"}));
    assert_eq!(found["next_day"], "2026-01-09");
    // 乙, 丙 and 戊 gained the same: the lower code comes first
    assert_eq!(
        each(&found["rows"], "code"),
        ["000001.SZ", "000002.SZ", "000003.SZ", "000005.SZ"]
    );
    let refused = app.ask("screen", json!({"strategy": rising(), "date": "2026-01-10"}));
    let (code, at, _) = detail(&refused);
    assert_eq!((code, at), ("not_a_trading_day", &json!(["date"])));
}

#[test]
fn an_explanation_tells_each_check_of_one_stock() {
    let app = App::on(&seven(), "explain-seven");
    let ask = |code: &str| {
        app.ask(
            "explain",
            json!({"strategy": rising(), "code": code, "date": "2026-01-09"}),
        )
    };
    let third = ask("000003.SZ");
    assert_eq!(
        (&third["name"], &third["role"], &third["weight"]),
        (&json!("丙"), &json!("target"), &json!(0.5))
    );
    assert_eq!(
        third["pool"],
        json!([
            {"name": "bar", "passed": true, "value": 13.0, "note": null},
            {"name": "universe", "passed": true, "value": null, "note": null},
            {"name": "exclude_st", "passed": true, "value": false, "note": null}
        ])
    );
    let score = &third["score"];
    assert_eq!((&score["rank"], &score["scored_count"]), (&json!(2), &json!(3)));
    assert!(near(&score["factors"][0]["contribution"], 2.0 / 3.0));
    let fell = ask("000006.SZ");
    assert_eq!((&fell["role"], &fell["score"]), (&json!("none"), &Value::Null));
    assert_eq!(
        (&fell["steps"][0]["name"], &fell["steps"][0]["passed"]),
        (&json!("rose"), &json!(false))
    );
    let late = ask("000007.SZ");
    assert_eq!(
        (&late["steps"][0]["passed"], &late["missing"]),
        (&json!(true), &json!("gain"))
    );
    let unknown = &ask("600000.SH")["detail"][0];
    assert_eq!(
        (&unknown["code"], &unknown["loc"]),
        (&json!("unknown_code"), &json!(["code"]))
    );
}

/// A: the average of the last two closes, 11.5 and 8.5 on the last day for 乙 and 己.
#[test]
fn a_formula_condition_shows_the_lines_it_used() {
    let app = App::on(&seven(), "screen-lines");
    let mut strategy = rising();
    strategy["filters"] = json!([{"name": "above", "expr": {"text": "A:=MA(C,2);\nXG:C>A;", "period": "day"}}]);
    let found = app.ask("screen", json!({"strategy": strategy}));
    assert_eq!(
        found["formula_lines"],
        json!({"above": [{"name": "A", "kind": "num", "direct": true}]})
    );
    let fell = found["rejects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "己")
        .unwrap();
    assert_eq!(
        (&fell["step"], &fell["formula_values"]),
        (&json!("above"), &json!([8.5]))
    );
    let second = app.ask(
        "explain",
        json!({"strategy": strategy, "code": "000002.SZ", "date": "2026-01-09"}),
    );
    let lines = json!([{"name": "A", "kind": "num", "direct": true, "value": 11.5}]);
    assert_eq!(second["steps"][0]["formula_values"], lines);
}

/// The week of 5 January ends on Friday the 9th, the data's last day: its close counts from that day on, and on
/// Thursday there is no week yet.
#[test]
fn a_weekly_condition_reads_the_last_week_that_ended() {
    let app = App::on(&seven(), "screen-week");
    let mut strategy = rising();
    strategy["filters"] = json!([{"name": "week", "expr": {"text": "C>12.5;", "period": "week"}}]);
    let found = app.ask("screen", json!({"strategy": strategy}));
    assert_eq!(each(&found["rows"], "name"), ["甲", "丙"]);
    assert_eq!(
        found["periods"],
        json!({"week": [{"period": "week", "end": "2026-01-09"}]})
    );
    let earlier = app.ask("screen", json!({"strategy": strategy, "date": "2026-01-08"}));
    assert_eq!(earlier["rows"], json!([]));
    assert_eq!(earlier["periods"], json!({"week": [{"period": "week", "end": null}]}));
    assert_eq!(each(&earlier["warnings"], "code"), ["no_picks"]);
}

/// Whatever the strategy, every listed stock appears once, the chain only shrinks, the parts of a score add up, no
/// more than all the money is given out, and an explanation says of each stock what the screen does.
#[test]
fn a_screen_and_its_explanations_agree_on_every_stock() {
    let app = App::on(&market("2024-01-02", 200, 30, 5), "screen-market");
    let momentum = json!({"name": "gain", "expr": ["DIV", "adj_close", ["REF", "adj_close", 20]]});
    let quiet = json!({"name": "quiet", "expr": ["CS_RANK", ["MA", "volume", 5]], "prefer": "low", "weight": 2.0});
    let above = json!({"name": "above", "expr": ["GT", "adj_close", ["MA", "adj_close", 10]]});
    let rank = json!({"name": "large", "expr": ["GT", ["CS_PCT", "amount"], 0.3]});
    let either = json!({"name": "either", "mode": "any", "conditions": [above, rank]});
    for strategy in [
        json!({"factors": [momentum, quiet], "top_n": 6, "backups": 3, "weighting": "score", "max_weight": 0.2}),
        json!({"pool": {"exclude_st": true, "min_list_days": 60}, "filters": [either], "factors": [quiet], "top_n": 4}),
        json!({"filters": [above], "factors": [momentum], "top_n": 5, "weighting": "formula", "formula": "adj_close"}),
    ] {
        let found = app.ask("screen", json!({"strategy": strategy}));
        let (rows, rejects) = (found["rows"].as_array().unwrap(), found["rejects"].as_array().unwrap());
        assert!(!rows.is_empty(), "{found}");
        let mut codes: Vec<&str> = rows
            .iter()
            .chain(rejects)
            .map(|row| row["code"].as_str().unwrap())
            .collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), rows.len() + rejects.len(), "a stock appears twice");
        assert_eq!(codes.len() as i64, found["funnel"][0]["left"].as_i64().unwrap());
        let left: Vec<i64> = found["funnel"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|step| step["chain"] == true)
            .map(|step| step["left"].as_i64().unwrap())
            .collect();
        assert!(left.is_sorted_by(|before, after| before >= after), "{left:?}");
        let sum = |values: Vec<&Value>| values.iter().filter_map(|v| v.as_f64()).sum::<f64>();
        let given = sum(each(&found["rows"], "weight")) + found["cap_cash"].as_f64().unwrap();
        assert!((given - 1.0).abs() < 1e-9, "{given}");
        for row in rows {
            assert!(near(&row["score"], sum(each(&row["factors"], "contribution"))), "{row}");
        }
        for row in rows.iter().chain(rejects) {
            let request = json!({"strategy": strategy, "code": row["code"], "date": found["date"]});
            let told = app.ask("explain", request);
            let scored = row.get("rank").is_some();
            assert_eq!(told["score"].is_object(), scored, "{row}: {told}");
            if scored {
                assert_eq!((&told["role"], &told["weight"]), (&row["role"], &row["weight"]));
                assert_eq!(
                    (&told["score"]["rank"], &told["score"]["score"]),
                    (&row["rank"], &row["score"])
                );
            } else {
                assert_eq!((&told["role"], &told["missing"]), (&json!("none"), &row["missing"]));
                let failed = |checks: &Value| {
                    let checks = checks.as_array().unwrap().iter();
                    let failed = checks.filter(|check| check["passed"] != true && check["chain"] != false);
                    failed.map(|check| check["name"].clone()).next()
                };
                let first = failed(&told["pool"]).or_else(|| failed(&told["steps"]));
                assert_eq!(first.unwrap_or(json!("scored")), row["step"], "{told}");
            }
        }
    }
}

/// 甲 ranks among the closes of every stock with a bar: all alike at first, then first of seven, then of six.
#[test]
fn a_formula_trial_ranks_the_stock_among_the_whole_market() {
    let app = App::on(&seven(), "trial-ranks");
    let found = app.ask(
        "formula_trial",
        json!({"code": "000001.SZ", "text": "R:CS_RANK(C);\nM:MA(R,2);"}),
    );
    let value = |row: usize, line: &str| found["rows"][row]["values"][line].clone();
    assert_eq!((value(3, "R"), value(4, "R")), (json!(7.0), json!(6.0)), "{found}");
    assert_eq!(value(4, "M"), json!(6.5));
}

#[test]
fn a_code_check_tries_the_strategy_on_the_last_day() {
    let app = App::on(&seven(), "code-trial");
    let check = |strategy: Value| {
        let code = serde_json::to_string_pretty(&strategy).unwrap();
        app.ask("strategy_code_check", json!({"code": code, "trial": true}))
    };
    let trial = |found: &Value| {
        let layers = found["layers"].as_array().unwrap().iter();
        layers
            .filter(|layer| layer["layer"] == "trial")
            .map(|layer| layer["state"].clone())
            .next()
    };
    let fine = check(rising());
    let tried = &fine["trial"];
    assert_eq!((trial(&fine), &fine["issues"]), (Some(json!("ok")), &json!([])));
    assert_eq!(
        (&tried["scored"], &tried["chosen"], &tried["backups"]),
        (&json!(3), &json!(2), &json!(1))
    );

    let mut nobody = rising();
    nobody["filters"][0]["expr"] = json!(["GT", "close", 100]);
    let found = check(nobody);
    assert_eq!(
        (each(&found["issues"], "code"), trial(&found)),
        (vec![&json!("trial_none_left")], Some(json!("warnings")))
    );
    assert_eq!(found["issues"][0]["loc"], json!(["filters", 0]));
    assert!(found["issues"][0]["position"].is_object());

    let mut few = rising();
    (few["top_n"], few["filters"][0]["expr"]) = (json!(5), json!(["GT", "close", 1]));
    let found = check(few);
    assert_eq!(
        each(&found["issues"], "code"),
        ["trial_no_effect", "trial_short"],
        "{found}"
    );
}

/// A strategy saved once, then screened, explained and checked by its name, with data that has a doubtful price.
#[test]
fn a_saved_strategy_is_screened_from_first_to_last() {
    let days = weekdays("2026-01-05", 5);
    let app = App::on(&seven().noted("000001.SZ", days[3], "price_unverified"), "screen-saved");
    let saved = app.ask(
        "strategy_save",
        json!({"id": "s1", "name": "上涨", "strategy": rising()}),
    );
    assert_eq!(saved["n"], 1, "{saved}");
    let by_name = json!({"id": "s1"});
    let found = app.ask("screen", json!({"saved": by_name}));
    assert_eq!(
        (&found["saved_as"][0]["id"], found["rows"].as_array().unwrap().len()),
        (&json!("s1"), 3)
    );
    assert_eq!(each(&found["warnings"], "code"), ["data_anomaly"]);
    assert_eq!(
        (
            &found["anomalies"]["codes"],
            &found["anomalies"]["sample"][0]["decision"]
        ),
        (&json!(1), &json!("target"))
    );
    let told = app.ask(
        "explain",
        json!({"saved": by_name, "code": "000001.SZ", "date": "2026-01-09"}),
    );
    assert_eq!(
        (&told["strategy_hash"], &told["role"]),
        (&found["strategy_hash"], &json!("target"))
    );
    assert_eq!(told["anomalies"], found["anomalies"]["sample"]);
    // the day left out: its gain over two days has no such day, and 甲 rose from the 10 before
    let left_out = json!({"anomalies": "exclude_day", "exclude_suspicious": true});
    let without = app.ask("screen", json!({"saved": by_name, "data": left_out}));
    assert_eq!(without["anomalies"], Value::Null);
    assert_eq!(each(&without["rows"], "code")[0], "000001.SZ");
}
