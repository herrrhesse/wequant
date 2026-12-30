//! data_backfill against a server with a made-up market (wq_data::fake::made_up): what it answers, where it ends, and
//! what is left of one that is stopped. The data it makes is tested in wq-data, tests/backfill.rs.

mod common;

use common::market::{STOCKS, Setup, waited};
use serde_json::{Value, json};
use wq_source::Query;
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

fn asked(setup: &Setup, field: &str) -> bool {
    let requests = setup.server.requests();
    requests.iter().any(|request| request.fields.iter().any(|f| f == field))
}

/// A backfill in its second piece, and an update started then; it is Tuesday 2026-01-13 by the time that runs, in the
/// morning. The faults come after the backfill's answers.
fn giving_way(setup: &mut Setup, faults: Option<Fault>) -> [Value; 2] {
    let stall = Fault::new(HISTORIES, Action::Stall).with_field("2016-01-01");
    setup.server.fault(stall);
    let history = setup.start_job("data_backfill", json!({}));
    waited(|| asked(setup, "2016-01-01"));
    if let Some(fault) = faults {
        setup.server.fault(fault);
    }
    setup.context.fresh.now = || "2026-01-13T01:00:00+00:00".into();
    let update = setup.start_job("data_update", json!({}));
    for id in [&update, &history] {
        setup.hurried(id);
    }
    [history, update]
}

/// It is asked for while the second piece loads, and reads the first; the history goes on after it.
#[test]
fn a_backtest_does_not_wait_for_the_end_of_a_backfill() {
    let setup = built("backfill-backtest", json!({"stocks": ["600000.SH", "002001.SZ"]}));
    let stall = Fault::new(HISTORIES, Action::Stall).with_field("2016-01-01");
    setup.server.fault(stall);
    let history = setup.start_job("data_backfill", json!({}));
    waited(|| asked(&setup, "2016-01-01"));
    let strategy = json!({"factors": [{"name": "price", "expr": "close"}], "top_n": 1});
    let backtest = setup.start_job("backtest", json!({"strategy": strategy, "start": "2021-03-01"}));
    waited(|| setup.ask("jobs_show", backtest.clone())["state"] == "succeeded");
    assert_eq!(setup.ask("jobs_show", history.clone())["ended_at"], Value::Null);
    waited(|| setup.ask("jobs_show", history.clone())["state"] == "succeeded");
    assert_eq!(setup.ask("jobs_result", history)["status"], "complete");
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
    assert_eq!(status["scope"]["no_earlier"], true);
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

/// 600005.SH is a member of CSI 500, whose lists begin a year later. The data has it from 2022 on alone, those of CSI
/// 300 from 2017.
#[test]
fn a_backfill_goes_back_to_the_first_member_list_of_the_stocks_the_oldest_years_are_of() {
    let with_csi500 = |query: &Query| {
        let mut answer = wq_data::fake::made_up(STOCKS)(query);
        if let Query::Zz500Stocks { date } = query {
            answer.rows.push([date, "sh.600005", ""].map(String::from).into());
        }
        answer
    };
    let setup = Setup::answered("backfill-two-layers", Box::new(with_csi500));
    setup.ask("data_build", json!({"years": 1, "scope": {"indexes": ["000300.SH"]}}));
    setup.ask("data_backfill", json!({"oldest": 2017}));
    setup
        .server
        .fault(Fault::new(HISTORIES, Action::Stall).with_field("2021-12-31"));
    let id = setup.start_job("data_extend", json!({"scope": {"indexes": ["000905.SH"]}}));
    waited(|| setup.ask("jobs_show", id.clone())["params"]["first_year"] == 2017); // its second piece
    setup.ask("jobs_cancel", id.clone());
    waited(|| !setup.ask("jobs_show", id.clone())["ended_at"].is_null());
    let layers = setup.ask("data_status", json!({}))["scope"]["layers"].clone();
    let labels = [&layers[0], &layers[1]].map(|layer| (&layer["label"], &layer["since"]));
    let expected = [("沪深300 + 中证500", "2022-01-03"), ("沪深300", "2017-01-02")];
    assert_eq!(
        labels.map(|(label, since)| (label.as_str().unwrap(), since.as_str().unwrap())),
        expected
    );
    let done = setup.ask("data_backfill", json!({}));
    assert_eq!(
        done["floor"],
        json!({"index": "000300.SH", "name": "沪深300", "date": "2006-01-04"})
    );
    assert_eq!(setup.ask("data_status", json!({}))["scope"]["first_date"], "2006-01-04");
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

/// How often another program takes the login from a job that is tried now each time it waits: twice before the first
/// of its three waits, and once after each.
const TAKEN: usize = 2 + 3;

/// Stopped by the user, and by another program that goes on logging in, as the second piece begins.
#[test]
fn a_backfill_that_ends_early_leaves_the_versions_it_made() {
    for (test, (action, times), state) in [
        ("backfill-cancelled", (Action::Stall, 1), "cancelled"),
        ("backfill-kicked", (Action::Kick, TAKEN), "failed"),
    ] {
        let setup = built(test, json!({"stocks": ["600000.SH", "002001.SZ"]}));
        let fault = Fault::new(HISTORIES, action).with_field("2016-01-01").times(times);
        setup.server.fault(fault);
        let id = setup.start_job("data_backfill", json!({}));
        waited(|| asked(&setup, "2016-01-01"));
        if state == "cancelled" {
            setup.ask("jobs_cancel", id.clone());
        }
        setup.hurried(&id);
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

/// Version 3 is the update's.
#[test]
fn a_backfill_that_gave_way_to_an_update_answers_the_versions_of_every_run() {
    let mut setup = built("backfill-gives-way", json!({"stocks": ["600000.SH", "002001.SZ"]}));
    let [history, update] = giving_way(&mut setup, None);
    assert_eq!(setup.ask("jobs_result", update)["days"], json!(["2026-01-12"]));
    let done = setup.ask("jobs_result", history);
    let segments = done["segments"].as_array().unwrap();
    let expected = json!([
        [2, "2021-01-01", "2025-01-10"],
        [4, "2016-01-01", "2020-12-31"],
        [5, "2011-01-03", "2015-12-31"],
        [6, "2006-01-02", "2010-12-31"],
        [7, "2001-01-01", "2005-12-30"],
    ]);
    assert_eq!(json!(of(segments, &["version", "first", "last"])), expected);
}

/// As the update begins, and once its day is saved, as it asks for the history of a new member.
#[test]
fn a_backfill_does_not_log_in_again_after_an_update_whose_login_another_program_took() {
    let with_a_new_member = || {
        let market = wq_data::fake::made_up(STOCKS);
        let answers = move |query: &Query| {
            let mut answer = market(query);
            if matches!(query, Query::Hs300Stocks { date } if date.as_str() > "2026-01-10") {
                answer
                    .rows
                    .push(["2026-01-12", "sh.600005", ""].map(String::from).into());
            }
            answer
        };
        Box::new(answers)
    };
    for (state, taken) in [
        ("failed", Fault::new("query_trade_dates", Action::Kick)),
        ("succeeded", Fault::new(HISTORIES, Action::Kick).with_field("sh.600005")),
    ] {
        let mut setup = Setup::answered(&format!("backfill-barred-{state}"), with_a_new_member());
        setup.ask("data_build", json!({"years": 1, "scope": {"indexes": ["000300.SH"]}}));
        let [history, update] = giving_way(&mut setup, Some(taken.times(TAKEN)));
        let connections = setup.server.connections();
        let (history, update) = (setup.ask("jobs_show", history), setup.ask("jobs_show", update));
        assert_eq!(update["state"], state, "{update}");
        assert_eq!(history["state"], "failed", "{history}");
        let why = &history["error"]["detail"][0];
        assert_eq!(why["code"], "source_taken_over");
        assert_eq!(history["source"]["kind"], "taken_over");
        if state == "failed" {
            assert_eq!(history["error"], update["error"]);
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(setup.server.connections(), connections);
        let status = setup.ask("data_status", json!({}));
        assert_eq!(status["scope"]["first_date"], "2021-01-01", "what was saved stays");
    }
}

/// BaoStock does not take one request of the update's, and answers others.
#[test]
fn a_backfill_goes_on_after_an_update_that_failed_for_another_reason() {
    let mut setup = built("backfill-after-failure", json!({"stocks": ["600000.SH", "002001.SZ"]}));
    let not_taken = Action::Error {
        code: "10004012".into(),
        message: "日期格式不正确".into(),
    };
    let [history, update] = giving_way(&mut setup, Some(Fault::new("query_trade_dates", not_taken)));
    assert_eq!(setup.ask("jobs_show", update)["state"], "failed");
    assert_eq!(setup.ask("jobs_show", history)["state"], "succeeded");
}

/// 002001.SZ was listed on 2016-09-19.
#[test]
fn data_says_that_nothing_is_earlier_only_once_the_backfill_is_done() {
    let setup = built("backfill-no-earlier", json!({"stocks": ["002001.SZ"]}));
    let no_earlier = || setup.ask("data_status", json!({}))["scope"]["no_earlier"].take();
    assert_eq!(no_earlier(), Value::Null);
    setup.ask("data_backfill", json!({}));
    assert_eq!(no_earlier(), true);
}
