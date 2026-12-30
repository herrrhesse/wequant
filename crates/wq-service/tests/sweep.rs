//! backtest_sweep: each row is what a backtest of its own comes to, a set that cannot be played keeps no other from it,
//! and what cannot be varied is refused.

mod common;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::home::{Home, Stock, market, weekdays};
use common::{call, folder};
use serde_json::{Value, json};
use wq_service::jobs::Queue;
use wq_service::models::JobInfo;
use wq_service::{Context, events};

fn app(home: &Home, test: &str) -> Context {
    let root = folder(test);
    home.write(&root);
    Context {
        home: Some(root),
        ..Context::default()
    }
}

/// The code and place of a refusal's one detail.
fn fault(refusal: &Value) -> (&str, &Value) {
    let [detail] = &refusal["detail"].as_array().unwrap()[..] else {
        panic!("one detail: {refusal}");
    };
    (detail["code"].as_str().unwrap(), &detail["loc"])
}

fn rows(answer: &Value) -> &Vec<Value> {
    answer["rows"].as_array().unwrap_or_else(|| panic!("no rows: {answer}"))
}

/// Something of everything whose numbers can be varied.
fn strategy() -> Value {
    json!({
        "filters": [
            {"name": "traded", "expr": ["GT", "volume", 500_000]},
            {"name": "either", "mode": "any", "conditions": [
                {"name": "rises", "expr": ["GT", ["DIV", "adj_close", ["REF", "adj_close", 5]], 1.01]},
                {"name": "priced", "expr": ["BETWEEN", "close", 8, 20.5]}
            ]}
        ],
        "factors": [
            {"name": "gain", "expr": ["DIV", "adj_close", ["REF", "adj_close", 5]]},
            {"name": "small", "expr": "amount", "prefer": "low"}
        ],
        "top_n": 5,
        "period": "day",
        "every": 3,
        "backups": 2,
        "sell": {
            "stop_loss": 0.03,
            "take_profit": 0.05,
            "sell_when": {"name": "falls", "expr": ["LT", ["DIV", "adj_close", ["REF", "adj_close", 3]], 0.95]},
            "keep_when": {"name": "grows", "expr": ["GT", ["DIV", "adj_close", ["REF", "adj_close", 2]], 1.02]}
        }
    })
}

/// A place written with points between its steps.
fn place(text: &str) -> Value {
    let step = |step: &str| step.parse::<i64>().map_or_else(|_| json!(step), |k| json!(k));
    text.split('.').map(step).collect()
}

/// The value at a place of a request; null: left out there.
fn at<'v>(request: &'v Value, place: &Value) -> &'v Value {
    let steps = place.as_array().unwrap().iter();
    steps.fold(request, |value, step| match step.as_u64() {
        Some(k) => &value[k as usize],
        None => &value[step.as_str().unwrap()],
    })
}

/// Over a year's end, with every place that can be varied, two at a time: the metrics, trades, years and warnings of
/// each row are those of the backtest it names, which has its values; and they are not all the same.
#[test]
fn each_row_is_what_its_backtest_comes_to_alone() {
    let mut home = market("2024-10-08", 100, 60, 7);
    for (k, day) in weekdays("2024-10-08", 100).into_iter().enumerate() {
        let kind = if k % 2 == 0 { "price_noted" } else { "price_order" };
        home = home.noted(&format!("{:06}.SZ", 1 + k % 60), day, kind);
    }
    let app = app(&home, "sweep-alone");
    let mut warned = Vec::new();
    let varied = [
        (
            "strategy.top_n",
            json!([3, 8]),
            "strategy.sell.stop_loss",
            json!([null, 0.01]),
        ),
        (
            "strategy.factors.1.weight",
            json!([0.25, 3]),
            "strategy.backups",
            json!([0, 4]),
        ),
        (
            "strategy.filters.0.expr.2",
            json!([100_000, 3_000_000]),
            "strategy.every",
            json!([1, 5]),
        ),
        (
            "strategy.filters.1.conditions.0.expr.2",
            json!([0.98, 1.04]),
            "strategy.filters.1.conditions.1.expr.3",
            json!([9, 15.5]),
        ),
        (
            "strategy.band",
            json!([null, 0.02]),
            "strategy.max_weight",
            json!([0.1, 0.3]),
        ),
        (
            "strategy.hold_rank",
            json!([null, 12]),
            "strategy.pool.min_list_days",
            json!([null, 30]),
        ),
        (
            "strategy.sell.take_profit",
            json!([0.02, 0.2]),
            "strategy.sell.trailing_stop",
            json!([null, 0.02]),
        ),
        (
            "strategy.sell.max_hold_days",
            json!([2, 9]),
            "strategy.sell.min_hold_days",
            json!([null, 2]),
        ),
        (
            "strategy.sell.sell_when.expr.2",
            json!([0.9, 0.99]),
            "strategy.sell.keep_when.expr.2",
            json!([1, 1.1]),
        ),
        (
            "strategy.sell.cooldown_days",
            json!([0, 6]),
            "execution.slippage_bps",
            json!([0, 30.5]),
        ),
        (
            "execution.commission_rate",
            json!([0, 0.002]),
            "execution.min_commission",
            json!([0, 50]),
        ),
    ];
    for (one, values, other, others) in varied {
        let vary = [(one, values), (other, others)].map(|(at, values)| json!({"at": place(at), "values": values}));
        let request = json!({"strategy": strategy(), "start": "2024-11-01", "cash": 200_000.0, "vary": vary});
        let found = call(&app, "backtest_sweep", &request);
        assert_eq!(rows(&found).len(), 4, "{found}");
        let mut seen = Vec::new();
        for (k, row) in rows(&found).iter().enumerate() {
            let values = [&vary[0]["values"][k / 2], &vary[1]["values"][k % 2]];
            assert_eq!(row["values"], json!(values.map(Value::as_f64)));
            for (varied, value) in vary.iter().zip(values) {
                let there = at(&row["request"], &varied["at"]);
                assert_eq!(there.as_f64(), value.as_f64(), "{varied}");
            }
            let run = call(&app, "backtest", &row["request"]);
            let id = json!({"id": run["run_id"]});
            let (shown, trades) = (call(&app, "runs_show", &id), call(&app, "runs_trades", &id));
            assert_eq!(row["metrics"], run["metrics"], "{vary:?} {k}");
            assert_eq!(row["trades"], trades["closed"], "{vary:?} {k}");
            assert_eq!(row["yearly"], shown["periods"]["year"], "{vary:?} {k}");
            assert_eq!(row["warnings"], run["warnings"], "{vary:?} {k}");
            assert_eq!(row["error"], Value::Null);
            for field in ["data_version", "data_version_name", "start", "end", "run_days"] {
                assert_eq!(found[field], run[field], "{field}");
            }
            assert_eq!(row["yearly"].as_array().unwrap().len(), 2);
            seen.push(row["metrics"].to_string());
            let warnings = row["warnings"].as_array().unwrap().iter();
            warned.extend(warnings.map(|warning| warning["code"].as_str().unwrap().to_string()));
        }
        seen.sort();
        seen.dedup();
        assert!(seen.len() > 1, "{vary:?} change nothing");
    }
    assert!(warned.iter().any(|code| code == "data_anomaly"), "{warned:?}");
}

/// 甲 gains most on Tuesday and Wednesday, 乙 on Thursday: bought and sold as tests/backtest.rs works it out by hand.
fn two() -> Home {
    let stocks = vec![
        Stock::new("000001.SZ", "甲", &[10.0, 10.5, 10.6, 10.6, 10.6]),
        Stock::new("000002.SZ", "乙", &[10.0, 10.0, 10.0, 10.8, 10.8]),
    ];
    Home::new(weekdays("2026-01-05", 5), stocks)
}

fn best() -> Value {
    json!({
        "factors": [{"name": "gain", "expr": ["DIV", "close", ["REF", "close", 1]]}],
        "top_n": 1,
        "period": "day"
    })
}

/// No stock is no number to hold: the set with it says so, and the one beside it comes to 99,360.00 of the second
/// stock and the 587.19 that are left.
#[test]
fn a_set_that_is_not_valid_says_so_and_the_others_are_played() {
    let app = app(&two(), "sweep-invalid");
    let request = json!({
        "strategy": best(),
        "cash": 100_000.0,
        "execution": {"commission_rate": 0.0, "min_commission": 0.0, "slippage_bps": 0.0},
        "vary": [{"at": place("strategy.top_n"), "values": [0, 1, 1.5]}]
    });
    let found = call(&app, "backtest_sweep", &request);
    let [none, one, half] = &rows(&found)[..] else {
        panic!("three rows: {found}");
    };
    for refused in [none, half] {
        let of_the_set = ["metrics", "trades", "request", "yearly", "warnings"].map(|field| &refused[field]);
        assert_eq!(json!(of_the_set), json!([null, null, null, [], []]));
        assert_eq!(fault(&refused["error"]).1, &json!(["strategy", "top_n"]));
    }
    let gained = one["metrics"]["total_return"]["value"].as_f64().unwrap();
    assert!(
        (gained - (99_360.0 + 587.19 - 100_000.0) / 100_000.0).abs() < 1e-12,
        "{gained}"
    );
    let trades = &one["trades"];
    assert_eq!((&trades["trades"], &trades["wins"]), (&json!(1), &json!(0)));
    assert_eq!(call(&app, "runs_list", &json!({}))["total"], 0);
}

#[test]
fn a_saved_strategy_is_varied_at_the_same_places() {
    let app = app(&market("2026-01-05", 40, 30, 9), "sweep-saved");
    let saved = call(&app, "strategy_save", &json!({"name": "试验", "strategy": strategy()}));
    let id = json!({"id": saved["id"]});
    let vary = json!([{"at": place("strategy.top_n"), "values": [2, 4]}]);
    let sweep = |field: &str, strategy: &Value| call(&app, "backtest_sweep", &json!({field: strategy, "vary": vary}));
    assert_eq!(rows(&sweep("saved", &id)), rows(&sweep("strategy", &strategy())));
}

/// Conditions and factors of the page's form, which are trees, and typed formulas; what is off has no number to try.
#[test]
fn the_numbers_of_a_strategy_s_expressions_are_told() {
    let gain = json!(["SUB", ["DIV", "adj_close", ["REF", "adj_close", 20]], 1]);
    let daily = json!(["SUB", ["DIV", "adj_close", ["REF", "adj_close", 1]], 1]);
    let strategy = json!({
        "filters": [
            {"name": "off", "expr": ["GT", "close", 3], "enabled": false},
            {"name": "gains", "expr": ["GT", gain, -0.05]},
            {"name": "some", "conditions": [
                {"name": "first", "expr": ["LE", ["CS_RANK", ["MUL", "amount", -1]], 300]},
                {"name": "typed", "expr": {"text": "N:=5; {5 days}\nMA(C,N)>MA(C, 20)*1.5"}}
            ]}
        ],
        "factors": [
            {"name": "calm", "expr": ["STD", daily, 60]},
            {"name": "off too", "expr": {"text": "C/REF(C,5)"}, "enabled": false}
        ],
        "top_n": 3,
        "weighting": "formula",
        "formula": {"text": "1/C"},
        "sell": {"sell_when": {"name": "falls", "expr": {"text": "C/REF(C,1)-1<-0.03"}}},
        "market": {"index": "000300.SH", "expr": {"text": "C>MA(C,60)"}}
    });
    let context = app(&two(), "sweep-numbers");
    let told = call(&context, "strategy_numbers", &json!({"strategy": strategy}));
    let told: Vec<Value> = (told["numbers"].as_array().unwrap().iter())
        .map(|number| {
            let at = number["at"].as_array().unwrap().iter().skip(1);
            let at: Vec<String> = at.map(|step| step.to_string().replace('"', "")).collect();
            let text = |field: &str| number[field].as_str().unwrap();
            let shown = format!("{}[{}]{}", text("before"), text("written"), text("after"));
            json!([at.join("."), number["value"], shown, number["whole"], number["fixed"]])
        })
        .collect();
    let ratio = "CLOSE / REF(CLOSE, ";
    let expected = json!([
        [
            "filters.1.expr.1.1.2.2",
            20.0,
            format!("{ratio}[20]) - 1 > -0.05"),
            true,
            false
        ],
        [
            "filters.1.expr.1.2",
            1.0,
            "CLOSE / REF(CLOSE, 20) - [1] > -0.05",
            false,
            true
        ],
        [
            "filters.1.expr.2",
            -0.05,
            "CLOSE / REF(CLOSE, 20) - 1 > [-0.05]",
            false,
            false
        ],
        [
            "filters.2.conditions.0.expr.1.1.2",
            -1.0,
            "CS_RANK(AMOUNT * [-1]) <= 300",
            false,
            true
        ],
        [
            "filters.2.conditions.0.expr.2",
            300.0,
            "CS_RANK(AMOUNT * -1) <= [300]",
            false,
            false
        ],
        ["filters.2.conditions.1.expr.text.0", 5.0, "N:=[5]", true, false],
        [
            "filters.2.conditions.1.expr.text.1",
            20.0,
            "{5 days} MA(C,N)>MA(C, [20])*1.5",
            true,
            false
        ],
        [
            "filters.2.conditions.1.expr.text.2",
            1.5,
            "{5 days} MA(C,N)>MA(C, 20)*[1.5]",
            false,
            false
        ],
        [
            "factors.0.expr.1.1.2.2",
            1.0,
            format!("STD({ratio}[1]) - 1, 60)"),
            true,
            true
        ],
        [
            "factors.0.expr.1.2",
            1.0,
            "STD(CLOSE / REF(CLOSE, 1) - [1], 60)",
            false,
            true
        ],
        [
            "factors.0.expr.2",
            60.0,
            "…TD(CLOSE / REF(CLOSE, 1) - 1, [60])",
            true,
            false
        ],
        ["formula.text.0", 1.0, "[1]/C", false, false],
        ["sell.sell_when.expr.text.0", 1.0, "C/REF(C,[1])-1<-0.03", true, false],
        ["sell.sell_when.expr.text.1", 1.0, "C/REF(C,1)-[1]<-0.03", false, false],
        [
            "sell.sell_when.expr.text.2",
            -0.03,
            "C/REF(C,1)-1<[-0.03]",
            false,
            false
        ],
        ["market.expr.text.0", 60.0, "C>MA(C,[60])", true, false]
    ]);
    assert_eq!(json!(told), expected);
}

/// Two numbers of one formula, the market's and one of a tree: each row is the backtest of the strategy that is typed
/// with them, by its id too. One whose formula does not compile says so, and the others are played.
#[test]
fn a_formula_is_played_with_other_numbers_as_if_it_were_typed_with_them() {
    let app = app(&market("2024-10-08", 100, 60, 7), "sweep-formulas");
    let strategy = |short: &str, long: &str, market: i64, days: i64| {
        json!({
            "filters": [{"name": "rises", "expr": {"text": format!("MA(C,{short}) {{short 5}} >\n MA(C, {long})")}}],
            "factors": [{"name": "gain", "expr": ["DIV", "adj_close", ["REF", "adj_close", days]]}],
            "top_n": 5,
            "period": "day",
            "market": {"index": "000300.SH", "expr": {"text": format!("C > MA(C,{market})")}, "otherwise": "sell_all"}
        })
    };
    let (rises, market) = ("strategy.filters.0.expr.text", "strategy.market.expr.text.0");
    let sweep = |one: (&str, i64, Value), other: (&str, i64, Value)| {
        let vary = [one, other].map(|(at, now, values)| json!({"at": place(at), "now": now, "values": values}));
        let request = json!({"strategy": strategy("5", "20", 10, 5), "start": "2024-11-01", "vary": vary});
        call(&app, "backtest_sweep", &request)
    };
    let mut results = Vec::new();
    let mut check = |row: &Value, typed: Value| {
        assert_eq!(
            row["request"]["strategy"]["filters"],
            call(&app, "strategy_validate", &json!({"strategy": typed}))["form"]["filters"]
        );
        let run = |strategy: &Value| call(&app, "backtest", &json!({"strategy": strategy, "start": "2024-11-01"}));
        let (typed, again) = (run(&typed), run(&row["request"]["strategy"]));
        assert_eq!(
            (&row["metrics"], &again["run_id"]),
            (&typed["metrics"], &typed["run_id"])
        );
        results.push(row["metrics"].to_string());
    };
    let found = sweep(
        (&format!("{rises}.0"), 5, json!([3, 7.5])),
        (&format!("{rises}.1"), 20, json!([10, 30])),
    );
    check(&rows(&found)[0], strategy("3", "10", 10, 5));
    check(&rows(&found)[1], strategy("3", "30", 10, 5));
    for row in &rows(&found)[2..] {
        let error = &row["error"]["detail"][0];
        assert_eq!(
            (&error["code"], &row["metrics"]),
            (&json!("needs_integer"), &Value::Null)
        );
        assert_eq!(error["loc"], place("strategy.filters.0.expr"));
    }
    let found = sweep(
        (market, 10, json!([5])),
        ("strategy.factors.0.expr.2.2", 5, json!([2, 9])),
    );
    check(&rows(&found)[0], strategy("5", "20", 5, 2));
    check(&rows(&found)[1], strategy("5", "20", 5, 9));
    results.sort();
    results.dedup();
    assert_eq!(results.len(), 4, "they differ");
}

/// Told when the job is asked for, not once it has waited.
#[test]
fn what_cannot_be_varied_is_refused() {
    let mut app = app(&two(), "sweep-refused");
    app.jobs = Some(Queue::beside(&folder("sweep-refused-queue").join("settings.json")));
    let filtered = json!({
        "filters": [
            {"name": "dear", "expr": ["GT", ["MA", "close", 2], 9]},
            {"name": "typed", "expr": {"text": "C > 9"}},
            {"name": "both", "expr": ["AND", ["GT", "close", 1], ["GT", "close", 2]]},
            {"name": "off", "expr": ["GT", "close", 2], "enabled": false}
        ],
        "factors": best()["factors"],
        "top_n": 1
    });
    let not_varied = [
        "strategy.period",
        "cash",
        "vary.0.values.0",
        "strategy.factors.1.weight",
        "strategy.factors.-1.weight",
        "strategy.filters.0.expr.1",
        "strategy.filters.1.expr.2",
        "strategy.filters.2.expr.2",
        "strategy.filters.3.expr.2",
        "strategy.sell.sell_when.expr.2",
    ];
    let top = place("strategy.top_n");
    let mut cases: Vec<(Value, &str, Value)> = (not_varied.iter())
        .map(|at| {
            (
                json!([{"at": place(at), "values": [1]}]),
                "cannot_vary",
                json!([0, "at"]),
            )
        })
        .collect();
    let many: Vec<i64> = (1..=11).collect();
    cases.extend([
        (json!([{"at": [], "values": [1]}]), "cannot_vary", json!([0, "at"])),
        (
            json!([{"at": top, "values": [1, 2, 1.0]}]),
            "duplicate_value",
            json!([0, "values", 2]),
        ),
        (
            json!([{"at": top, "values": [1]}, {"at": top, "values": [2]}]),
            "duplicate_value",
            json!([1, "at"]),
        ),
        (
            json!([{"at": top, "values": many}, {"at": place("strategy.every"), "values": [1, 2, 3]}]),
            "too_many_sets",
            json!([]),
        ),
        (json!([]), "out_of_range", json!([])),
        (
            json!([{"at": place("strategy.filters.0.expr.2"), "values": [1, null]}]),
            "wrong_type",
            json!([0, "values", 1]),
        ),
    ]);
    let typed = |k: i64, now: Value| {
        let at = place(&format!("strategy.filters.1.expr.text.{k}"));
        json!([{"at": at, "values": [5], "now": now}])
    };
    cases.extend([
        (typed(0, json!(8)), "number_changed", json!([0, "now"])),
        (typed(1, json!(9)), "number_changed", json!([0, "now"])),
        (typed(0, Value::Null), "missing_key", json!([0, "now"])),
    ]);
    for (vary, code, rest) in cases {
        let request = json!({"strategy": filtered, "vary": vary});
        let asked = [
            (json!(["vary"]), call(&app, "backtest_sweep", &request)),
            (
                json!(["request", "vary"]),
                call(
                    &app,
                    "jobs_start",
                    &json!({"kind": "backtest_sweep", "request": request}),
                ),
            ),
        ];
        for (before, refused) in asked {
            let loc = [before.as_array().unwrap().clone(), rest.as_array().unwrap().clone()].concat();
            assert_eq!(fault(&refused), (code, &json!(loc)), "{vary}");
        }
    }
    assert_eq!(call(&app, "jobs_list", &json!({}))["jobs"], json!([]));
}

/// What would keep every set from being played is refused as it is without a number to vary.
#[test]
fn a_backtest_that_is_not_valid_is_refused_whatever_is_varied() {
    let app = app(&two(), "sweep-base");
    let vary = json!([{"at": place("strategy.top_n"), "values": [1, 2]}]);
    let base = json!({"strategy": best(), "vary": vary});
    let cases = [
        ("start", json!("2030-01-01")),
        ("benchmark", json!("000905.SH")),
        ("strategy", json!({"top_n": 1})),
    ];
    for (field, value) in cases {
        let mut request = base.clone();
        request[field] = value;
        let refused = call(&app, "backtest_sweep", &request);
        let mut alone = request.clone();
        alone.as_object_mut().unwrap().remove("vary");
        assert_eq!(refused, call(&app, "backtest", &alone), "{field}");
        assert_eq!(refused["name"], "USAGE", "{refused}");
    }
}

/// It says which set it plays; one that is stopped then ends without a result.
#[test]
fn a_sweep_runs_as_a_job_that_says_how_many_sets_it_has_played() {
    let mut app = app(&market("2026-01-05", 60, 40, 3), "sweep-job");
    app.jobs = Some(Queue::beside(&folder("sweep-job-queue").join("settings.json")));
    let (heard, stops) = (Arc::new(Mutex::new(Vec::<JobInfo>::new())), Arc::new(Mutex::new(false)));
    let (hears, stop, context) = (heard.clone(), stops.clone(), app.clone());
    events::listen(Box::new(move |job| {
        hears.lock().unwrap().push(job.clone());
        if job.stage == "sweep" && *stop.lock().unwrap() {
            call(&context, "jobs_cancel", &json!({"id": job.id}));
        }
    }));
    let vary = json!([
        {"at": place("strategy.top_n"), "values": [0, 2, 4, 6]},
        {"at": place("strategy.sell.stop_loss"), "values": [0.02, null]}
    ]);
    let ended = || {
        let asked = json!({"kind": "backtest_sweep", "request": {"strategy": strategy(), "vary": vary}});
        let id = json!({"id": call(&app, "jobs_start", &asked)["id"]});
        let until = Instant::now() + Duration::from_secs(60);
        let job = loop {
            let job = call(&app, "jobs_show", &id);
            if !job["ended_at"].is_null() {
                break job;
            }
            assert!(Instant::now() < until, "{job}");
            std::thread::sleep(Duration::from_millis(5));
        };
        while !heard
            .lock()
            .unwrap()
            .iter()
            .any(|heard| job["id"] == heard.id && heard.ended_at.is_some())
        {
            std::thread::sleep(Duration::from_millis(1)); // told a moment after jobs_show knows it
        }
        job
    };
    let job = ended();
    assert_eq!(rows(&call(&app, "jobs_result", &json!({"id": job["id"]}))).len(), 8);
    let mut own = std::mem::take(&mut *heard.lock().unwrap());
    own.sort_by_key(|job| job.seq);
    let mut stages: Vec<&str> = own.iter().map(|job| job.stage.as_str()).collect();
    stages.dedup();
    assert_eq!(stages, ["queued", "start", "signals", "sweep", "done"]);
    assert!(own.is_sorted_by_key(|job| job.fraction), "{own:?}");
    let sets = own.iter().filter(|job| job.stage == "sweep");
    let sets: Vec<Value> = sets.map(|job| serde_json::to_value(&job.params).unwrap()).collect();
    let n = |params: &Value| params["n"].as_i64().unwrap();
    assert!(
        sets.is_sorted_by_key(n) && sets.iter().all(|params| params["total"] == 8),
        "{sets:?}"
    );
    assert_eq!((n(&sets[0]), n(&sets[sets.len() - 1])), (3, 8)); // two of them are not valid

    *stops.lock().unwrap() = true;
    assert_eq!(ended()["state"], "cancelled");
    events::stop_listening();
}
