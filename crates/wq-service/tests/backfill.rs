//! data_backfill against a server with a made-up market (wq_data::fake::made_up): what it answers, where it ends, and
//! what is left of one that is stopped. The data it makes is tested in wq-data, tests/backfill.rs.

mod common;

use common::market::{Setup, waited};
use serde_json::{Value, json};
use wq_source::fake::{Action, Fault};

const HISTORIES: &str = "query_history_k_data_plus";

/// A year of what the scope picks, up to 2026-01-09.
fn built(test: &str, scope: Value) -> Setup {
    let setup = Setup::new(test);
    assert_eq!(
        setup.ask("data_build", json!({"years": 1, "scope": scope}))["status"],
        "built"
    );
    setup
}

fn of(rows: &[Value], fields: &[&str]) -> Vec<Vec<Value>> {
    let row = |row: &Value| fields.iter().map(|field| row[*field].clone()).collect();
    rows.iter().map(row).collect()
}

#[test]
fn a_backfill_answers_each_version_it_made_and_the_member_list_it_ends_at() {
    let setup = built("backfill-floor", json!({"indexes": ["000300.SH"]}));
    let before = setup.server.requests().len();
    let id = setup.start_job("data_backfill", json!({}));
    waited(|| setup.ask("jobs_show", id.clone())["state"] == "succeeded");
    let done = setup.ask("jobs_result", id.clone());
    let floor = json!({"index": "000300.SH", "name": "沪深300", "date": "2006-01-04"});
    assert_eq!(
        (&done["status"], &done["floor"]),
        (&json!("complete"), &floor),
        "{done}"
    );
    let segments = done["segments"].as_array().unwrap();
    let days = [
        ["2021-01-01", "2025-01-10"],
        ["2016-01-01", "2020-12-31"],
        ["2011-01-03", "2015-12-31"],
        ["2006-01-04", "2010-12-31"],
    ];
    assert_eq!(json!(of(segments, &["first", "last"])), json!(days));
    let status = setup.ask("data_status", json!({}));
    assert_eq!(
        (&status["scope"]["first_date"], &status["scope"]["backfill_floor"]),
        (&json!("2006-01-04"), &floor)
    );
    let last = segments.last().unwrap();
    assert_eq!(last["version"], status["current_version"]);
    assert_eq!(last["version_name"], status["data_version_name"]);
    assert_eq!(last["stocks"], status["scope"]["stock_count"]);
    let sent = setup.server.requests()[before..]
        .iter()
        .filter(|request| request.method() != "logout")
        .count();
    assert_eq!(
        segments
            .iter()
            .map(|piece| piece["requests"].as_u64().unwrap())
            .sum::<u64>(),
        sent as u64
    );
}

#[test]
fn a_backfill_to_a_year_ends_there_and_the_next_one_to_it_adds_nothing() {
    let setup = built("backfill-year", json!({"stocks": ["600000.SH", "002001.SZ"]}));
    let done = setup.ask("data_backfill", json!({"oldest": 2022}));
    let segments = done["segments"].as_array().unwrap();
    assert_eq!(
        json!(of(segments, &["first", "last"])),
        json!([["2022-01-03", "2025-01-10"]]),
        "{done}"
    );
    let nothing = json!({"segments": [], "status": "complete", "floor": null});
    let before = setup.server.requests().len();
    assert_eq!(setup.ask("data_backfill", json!({"oldest": 2022})), nothing);
    let requests = &setup.server.requests()[before..];
    let mut asked: Vec<&str> = requests.iter().map(|request| request.method()).collect();
    asked.dedup();
    assert_eq!(
        asked,
        ["login", "query_trade_dates", "logout"],
        "the year began without a trading day"
    );
    let connections = setup.server.connections();
    for oldest in [2030, i64::MAX] {
        assert_eq!(
            setup.ask("data_backfill", json!({"oldest": oldest})),
            nothing,
            "{oldest}"
        );
    }
    assert_eq!(setup.server.connections(), connections);
}

#[test]
fn a_backfill_that_ends_after_the_first_member_list_does_not_name_it() {
    let setup = built("backfill-after-floor", json!({"indexes": ["000300.SH"]}));
    let done = setup.ask("data_backfill", json!({"oldest": 2022}));
    assert_eq!(done["segments"][0]["first"], "2022-01-03", "{done}");
    assert_eq!(done["floor"], Value::Null);
}

#[test]
fn a_folder_without_data_has_no_earlier_years() {
    let setup = Setup::new("backfill-empty");
    let refused = setup.ask("data_backfill", json!({}));
    assert_eq!(
        (&refused["name"], &refused["detail"][0]["code"]),
        (&json!("NOT_FOUND"), &json!("no_store"))
    );
    assert_eq!(setup.server.connections(), 0);
}

/// Stopped by the user, and by another program that logs in twice, as the second piece begins.
#[test]
fn a_backfill_that_ends_early_leaves_the_versions_it_made() {
    for (test, (action, times), state) in [
        ("backfill-cancelled", (Action::Stall, 1), "cancelled"),
        ("backfill-kicked", (Action::Kick, 2), "failed"),
    ] {
        let setup = built(test, json!({"stocks": ["600000.SH", "002001.SZ"]}));
        let fault = Fault::new(HISTORIES, action).with_field("2016-01-01").times(times);
        setup.server.fault(fault);
        let id = setup.start_job("data_backfill", json!({}));
        let asked = || {
            setup
                .server
                .requests()
                .iter()
                .any(|request| request.fields.iter().any(|f| f == "2016-01-01"))
        };
        waited(asked);
        if state == "cancelled" {
            setup.ask("jobs_cancel", id.clone());
        }
        waited(|| !setup.ask("jobs_show", id.clone())["ended_at"].is_null());
        let job = setup.ask("jobs_show", id.clone());
        assert_eq!(job["state"], state, "{job}");
        assert_eq!(
            setup.ask("data_status", json!({}))["scope"]["first_date"],
            "2021-01-01",
            "{state}"
        );
        let done = setup.ask("data_backfill", json!({}));
        assert_eq!(done["segments"][0]["last"], "2020-12-31", "{state}: {done}");
        assert_eq!(done["floor"], Value::Null);
    }
}
