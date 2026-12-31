//! data_fill as a job: what it answers and what the data's state says then. The versions it makes are tested in
//! wq-data, tests/fill.rs.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use common::market::{STOCKS, Setup, waited};
use serde_json::{Value, json};
use wq_source::Query;

/// The result of a data_fill job.
fn filled(setup: &Setup) -> Value {
    let id = setup.start_job("data_fill", json!({}));
    waited(|| !setup.ask("jobs_show", id.clone())["ended_at"].is_null());
    setup.ask("jobs_result", id)
}

/// BaoStock does not have the rows of 600000.SH on Monday 2025-11-03 and the day after at first.
#[test]
fn days_that_baostock_does_not_have_are_told_until_they_come() {
    let has_all = Arc::new(AtomicBool::new(false));
    let (answers, has) = (wq_data::fake::made_up(STOCKS), has_all.clone());
    let setup = Setup::answered(
        "fill",
        Box::new(move |query: &Query| {
            let mut answer = answers(query);
            let is_gone = |row: &Vec<String>| {
                let is_of_it = row.iter().any(|text| text == "sh.600000");
                is_of_it && row.iter().any(|text| text == "2025-11-03" || text == "2025-11-04")
            };
            answer.rows.retain(|row| has.load(Ordering::SeqCst) || !is_gone(row));
            answer
        }),
    );
    let scope = json!({"stocks": ["600000.SH", "002001.SZ"]});
    setup.ask("data_build", json!({"years": 1, "scope": scope}));
    let status = || setup.ask("data_status", json!({}));
    let days = json!({
        "stocks": [{"code": "600000.SH", "name": "股票1", "first": "2025-11-03", "last": "2025-11-04"}],
        "count": 1,
    });
    let before = status();
    assert_eq!((&before["missing"], before.get("absent")), (&days, None));
    let sent = setup.server.requests().len();
    let ahead = || setup.ask("data_fill_estimate", json!({}));
    let expected = json!({"missing": days, "days": 2, "requests": 4, "seconds": 16, "calendar_days": 1});
    assert_eq!(ahead(), expected);
    assert_eq!(setup.server.requests().len(), sent);

    let done = filled(&setup);
    assert_eq!(
        (&done["status"], &done["absent"]),
        (&json!("nothing_came"), &days),
        "{done}"
    );
    assert_eq!((done.get("missing"), done.get("filled")), (None, None));
    let after = status();
    assert_eq!((after.get("missing"), &after["absent"]), (None, &days));
    assert_eq!(after["data_version"], before["data_version"]);
    let again = ahead();
    assert_eq!(
        (again.get("missing"), &again["absent"], &again["requests"]),
        (None, &days, &json!(4))
    );

    has_all.store(true, Ordering::SeqCst);
    let done = filled(&setup);
    assert_eq!(
        (&done["status"], &done["filled"], &done["days"]),
        (&json!("filled"), &days, &json!(2))
    );
    assert_ne!(done["data_version"], before["data_version"]);
    assert_eq!(status().get("absent"), None);
    assert_eq!(filled(&setup)["status"], "whole");
    assert_eq!((ahead().get("absent"), &ahead()["days"]), (None, &json!(0)));
}
