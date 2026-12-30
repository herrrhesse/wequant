//! data_extend and its estimate against a server with a made-up market (wq_data::fake::made_up): what they answer, and
//! what is left of one that is stopped. The data it makes is tested in wq-data, tests/extend.rs.

mod common;

use common::market::{STOCKS, Setup, waited};
use serde_json::{Value, json};
use wq_source::Query;
use wq_source::fake::{Action, Fault};

const HISTORIES: &str = "query_history_k_data_plus";

fn listed(stocks: &[&str]) -> Value {
    json!({"all": false, "indexes": [], "stocks": stocks})
}

fn every() -> Value {
    json!({"all": true, "indexes": [], "stocks": []})
}

/// The scope's history from 2017 on, up to 2026-01-09.
fn filled(setup: Setup, scope: Value) -> Setup {
    let build = json!({"years": 1, "scope": scope});
    assert_eq!(setup.ask("data_build", build)["status"], "built");
    setup.ask("data_backfill", json!({"oldest": 2017}));
    setup
}

fn built_of(test: &str, scope: Value) -> Setup {
    filled(Setup::new(test), scope)
}

/// That of 600000.SH.
fn built(test: &str) -> Setup {
    built_of(test, listed(&["600000.SH"]))
}

fn asked(setup: &Setup, field: &str) -> bool {
    let requests = setup.server.requests();
    requests.iter().any(|request| request.fields.iter().any(|f| f == field))
}

fn estimate(setup: &Setup, scope: &Value) -> Value {
    setup.ask("data_extend_estimate", json!({"scope": scope}))
}

#[test]
fn an_extension_answers_its_versions_and_the_layers_and_then_all_is_covered() {
    let setup = built("extend");
    let before = estimate(&setup, &every());
    assert_eq!(
        (
            &before["covered"],
            &before["stocks"],
            &before["since"],
            &before["scope"]
        ),
        (&json!(false), &json!(STOCKS - 1), &json!("2017-01-02"), &every()),
        "{before}"
    );
    let id = setup.start_job("data_extend", json!({"scope": {"all": true}}));
    waited(|| setup.ask("jobs_show", id.clone())["state"] == "succeeded");
    let done = setup.ask("jobs_result", id);
    let segments: Vec<Value> = done["segments"].as_array().unwrap().clone();
    let days: Vec<_> = segments.iter().map(|s| (&s["first"], &s["last"])).collect();
    let expected = [
        (&json!("2022-01-03"), &json!("2026-01-09")),
        (&json!("2017-01-02"), &json!("2021-12-31")),
    ];
    assert_eq!(days, expected, "{done}");
    assert!(segments.iter().all(|s| s["seconds"].as_f64() > Some(0.0)), "{done}");
    assert_eq!(
        (&done["status"], &done["added"], &done["pool_id"], &done["text"]),
        (&json!("built"), &json!(STOCKS - 1), &Value::Null, &Value::Null)
    );
    let status = setup.ask("data_status", json!({}));
    assert_eq!(done["layers"], status["scope"]["layers"]);
    assert_eq!(status["scope"]["layers"].as_array().unwrap().len(), 1);
    assert_eq!(status["scope"]["layers"][0]["label"], "沪深全部");
    assert_eq!(segments[1]["version"], status["current_version"]);

    let connections = setup.server.connections();
    let nothing = json!({"scope": every(), "covered": true, "stocks": 0, "requests": 0, "seconds": 0,
        "calendar_days": 1, "since": "2017-01-02", "bytes": 0});
    assert_eq!(estimate(&setup, &every()), nothing);
    let again = setup.ask("data_extend", json!({"scope": every()}));
    let nothing = json!({"status": "covered", "segments": [], "layers": done["layers"], "added": 0, "pool_id": null});
    assert_eq!(again, nothing);
    assert_eq!(setup.server.connections(), connections);
}

/// 600001.SH was listed long before the data's 2,355 weekdays from 2017 on. Each costs it 61 bytes in the grids and 40
/// in the downloads, which are the histories of two pieces and a factor table in a file each, on average half filled at
/// its end. They are asked for after the login and the list of stocks.
#[test]
fn the_estimate_is_of_the_stocks_the_data_lacks_alone() {
    let setup = built("extend-estimate");
    let found = estimate(&setup, &listed(&["600000.SH", "600001.SH"]));
    let (stocks, requests, bytes) = (&found["stocks"], &found["requests"], &found["bytes"]);
    assert_eq!((stocks, requests), (&json!(1), &json!(2 + 2 + 1)), "{found}");
    assert_eq!(bytes, &json!(2_355 * (61 + 40) + 3 * 4_096), "{found}");
}

/// 5,418 stocks were listed in the last 5 years and 5,566 in 26.9, so 5,418 + 148 * 4.02 / 21.9 = 5,445 in the 9.02 of
/// the data, which has one of them. The version has the members of both indexes whatever its scope is: CSI 500 has
/// four.
#[test]
fn without_a_list_of_stocks_downloaded_every_stock_is_the_market_s_measured_size() {
    let setup = built("extend-no-list");
    std::fs::remove_dir_all(setup.home.join("raw/baostock")).unwrap();
    let index = estimate(&setup, &json!({"all": false, "indexes": ["000905.SH"], "stocks": []}));
    assert_eq!(
        (&index["covered"], &index["stocks"]),
        (&json!(false), &json!(4)),
        "{index}"
    );
    let found = estimate(&setup, &every());
    assert_eq!(
        (&found["covered"], &found["stocks"]),
        (&json!(false), &json!(5_444)),
        "{found}"
    );
    assert!(found["bytes"].as_i64() > Some(5_444 * 2_355 * 61), "{found}");
    setup.ask("data_extend", json!({"scope": every()}));
    std::fs::remove_dir_all(setup.home.join("raw/baostock")).unwrap();
    assert_eq!(estimate(&setup, &every())["covered"], true);
}

#[test]
fn the_list_is_saved_as_a_pool_and_those_that_did_not_come_are_named() {
    let setup = built("extend-list");
    let list = ["600001.SH", "600999.SH", "830799.BJ"];
    let done = setup.ask("data_extend", json!({"scope": listed(&list), "pool_name": "我的股票"}));
    assert_eq!(done["added"], 1, "{done}");
    assert_eq!(
        done["text"],
        "名单里有 2 只股票 BaoStock 没有这段时间的数据：600999.SH、830799.BJ"
    );
    let pool = setup.ask("pools_show", json!({"id": done["pool_id"]}));
    assert_eq!(
        (&pool["name"], pool["stocks"].as_array().unwrap().len()),
        (&json!("我的股票"), 3)
    );
    let done = setup.ask("data_extend", json!({"scope": listed(&["600002.SH"])}));
    let pool = setup.ask("pools_show", json!({"id": done["pool_id"]}));
    assert_eq!(pool["name"], "扩大范围名单");
    let pools = || setup.ask("pools_list", json!({}))["rows"].clone();
    let before = pools();
    let again = setup.ask("data_extend", json!({"scope": listed(&["600002.SH"])}));
    assert_eq!((&again["status"], &again["pool_id"]), (&json!("covered"), &Value::Null));
    assert_eq!(pools(), before, "none where nothing was added");
}

#[test]
fn a_list_of_beijing_stocks_alone_is_refused_before_anything_is_asked() {
    let setup = built("extend-beijing");
    let connections = setup.server.connections();
    for operation in ["data_extend", "data_extend_estimate"] {
        let refused = setup.ask(operation, json!({"scope": listed(&["830799.BJ"])}));
        let detail = &refused["detail"][0];
        assert_eq!(
            (&refused["name"], &detail["code"], &detail["loc"]),
            (&json!("NOT_FOUND"), &json!("no_data"), &json!(["scope", "stocks"])),
            "{operation}: {refused}"
        );
    }
    assert_eq!(setup.server.connections(), connections);
}

/// The four members of the index are all of the list.
#[test]
fn a_scope_that_lacks_no_stock_is_made_the_data_s_all_the_same() {
    let setup = built_of("extend-scope-alone", json!({"indexes": ["000300.SH"]}));
    let more = listed(&["600000.SH", "600001.SH", "600002.SH", "600003.SH"]);
    let found = estimate(&setup, &more);
    let counts = ["covered", "stocks", "bytes"].map(|field| found[field].clone());
    assert_eq!(counts, [json!(false), json!(0), json!(0)], "{found}");
    assert_eq!(found["requests"], 2, "the login and the list of stocks");
    let done = setup.ask("data_extend", json!({"scope": more}));
    assert_eq!(
        (&done["status"], &done["added"]),
        (&json!("built"), &json!(0)),
        "{done}"
    );
    assert!(done["text"].as_str().unwrap().contains("数据范围已经记下"), "{done}");
    assert_eq!(done["layers"][0]["label"], "沪深300 + 自定义名单 4 只");
    assert_eq!(estimate(&setup, &more)["covered"], true);
}

/// BaoStock has no row of 600001.SH before 2022, though it says that the stock was listed: the second piece has none.
#[test]
fn nothing_is_said_to_be_new_only_where_no_piece_has_a_row() {
    let market = wq_data::fake::made_up(STOCKS);
    let without_early_rows = move |query: &Query| {
        let mut answer = market(query);
        if matches!(query, Query::HistoryKDataPlus { code, end_date, .. }
            if code == "sh.600001" && end_date.as_str() < "2022")
        {
            answer.rows.clear();
        }
        answer
    };
    let setup = Setup::answered("extend-no-early-rows", Box::new(without_early_rows));
    let setup = filled(setup, listed(&["600000.SH"]));
    let done = setup.ask("data_extend", json!({"scope": listed(&["600001.SH"])}));
    let days: Vec<_> = done["segments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| &s["days"])
        .collect();
    assert_eq!((days[0] == 0, days[1] == 0), (false, true), "{done}");
    assert_eq!((&done["added"], &done["text"]), (&json!(1), &Value::Null));
}

/// Stopped in its second piece, the extension leaves two layers: 600005.SH is in the scope of the newest years alone.
#[test]
fn the_estimate_s_scope_is_that_of_the_newest_years_and_what_is_added() {
    let setup = built_of("extend-two-layers", json!({"indexes": ["000300.SH"]}));
    let stall = Fault::new(HISTORIES, Action::Stall).with_field("2021-12-31");
    setup.server.fault(stall);
    let id = setup.start_job("data_extend", json!({"scope": listed(&["600005.SH"])}));
    waited(|| asked(&setup, "2021-12-31"));
    setup.ask("jobs_cancel", id.clone());
    waited(|| !setup.ask("jobs_show", id.clone())["ended_at"].is_null());
    let layers = setup.ask("data_status", json!({}))["scope"]["layers"].clone();
    assert_eq!(layers.as_array().unwrap().len(), 2, "{layers}");
    assert_eq!(
        estimate(&setup, &listed(&["600004.SH"]))["scope"],
        json!({"all": false, "indexes": ["000300.SH"], "stocks": ["600004.SH", "600005.SH"]})
    );
}

/// The update brings Monday's rows of all stocks there are; the second piece brings no stock more.
#[test]
fn an_extension_that_gave_way_to_an_update_answers_the_versions_and_stocks_of_every_run() {
    let mut setup = built("extend-gives-way");
    let base = setup.ask("data_status", json!({}))["current_version"].as_i64().unwrap();
    let stall = Fault::new(HISTORIES, Action::Stall).with_field("2021-12-31");
    setup.server.fault(stall);
    let id = setup.start_job("data_extend", json!({"scope": {"all": true}}));
    waited(|| asked(&setup, "2021-12-31"));
    setup.context.fresh.now = || "2026-01-13T01:00:00+00:00".into();
    let update = setup.start_job("data_update", json!({}));
    for id in [&update, &id] {
        waited(|| !setup.ask("jobs_show", id.clone())["ended_at"].is_null());
    }
    let done = setup.ask("jobs_result", id);
    let versions: Vec<i64> = done["segments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["version"].as_i64().unwrap())
        .collect();
    assert_eq!(versions, [base + 1, base + 3], "{done}");
    assert_eq!(done["added"], STOCKS - 1);
}
