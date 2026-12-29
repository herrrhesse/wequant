//! data_update on a copy of the demo market, against a server that goes on where the data ends
//! (wq_data::fake): what it answers and what the other operations say afterwards. The data an update makes is tested in
//! wq-data, tests/update.rs.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::market::{STOCKS, Setup, waited};
use common::{call, detail, homes};
use serde_json::{Value, json};
use wq_service::Context;
use wq_service::jobs::Queue;
use wq_source::Query;
use wq_source::fake::{Action, Answer, Answers, FakeServer, Fault};
use wq_store::Store;

const OVERRIDES: &str = "overrides/delisting.toml";

/// The demo data, whose last day is Wednesday 2025-12-31, and a server with the trading days after it.
struct Demo {
    home: PathBuf,
    server: FakeServer,
    context: Context,
}

impl Demo {
    /// On Tuesday 2026-01-06 in the evening, the market having traded on so many days since: Thursday first, as its
    /// calendar has no holidays.
    fn after(days: usize, test: &str) -> Demo {
        Demo::answered(test, |home| wq_data::fake::after(home, days).unwrap())
    }

    /// The same evening, with the server's answers made for the data.
    fn answered(test: &str, answers: impl FnOnce(&Store) -> Answers) -> Demo {
        let home = homes::demo(test);
        let server = FakeServer::answering(answers(&Store::open(&home).unwrap()));
        let mut context = Context {
            home: Some(home.clone()),
            baostock: Some(server.address()),
            ..Context::default()
        };
        context.fresh.now = || "2026-01-06T11:00:00+00:00".into();
        Demo { home, server, context }
    }

    fn ask(&self, operation: &str) -> Value {
        call(&self.context, operation, &json!({}))
    }

    fn put_overrides(&self, bytes: &[u8]) {
        fs::create_dir_all(self.home.join("overrides")).unwrap();
        fs::write(self.home.join(OVERRIDES), bytes).unwrap();
    }

    fn pending(&self) -> Value {
        self.ask("data_delistings")["overrides_pending"].take()
    }
}

#[test]
fn an_update_answers_what_it_added_and_leaves_none_due() {
    let demo = Demo::after(2, "update-days");
    let before = demo.ask("data_status");
    assert_eq!(before["update_due"], true);

    let done = demo.ask("data_update");
    let after = demo.ask("data_status");
    let requests = demo.server.requests();
    let sent = requests.iter().filter(|request| request.method() != "logout").count();
    let expected = [
        ("ok", json!(true)),
        ("status", json!("updated")),
        ("previous_version", before["current_version"].clone()),
        ("data_version", after["current_version"].clone()),
        ("data_version_name", after["data_version_name"].clone()),
        ("days", json!(["2026-01-01", "2026-01-02"])),
        ("waiting", Value::Null),
        ("indexes", json!({"000300.SH": 2, "000905.SH": 2})),
        ("problems", json!([])),
        ("requests", json!(sent)),
        ("joined", json!(0)),
        ("text", json!("更新完成：新增 2 个交易日，数据到 2026-01-02")),
    ];
    for (field, value) in expected {
        assert_eq!(done[field], value, "{field}: {done}");
    }
    assert_ne!(done["data_version"], done["previous_version"]);
    assert_eq!(after["last_trade_date"], "2026-01-02");
    assert_eq!(after["update_due"], false);
}

/// The first time the rows of 2026-01-01 are asked for, one stock's is not among them.
#[test]
fn a_row_that_came_late_is_filled_in_by_the_next_update_and_named_in_what_it_says() {
    let late = Arc::new(Mutex::new(None));
    let left_out = Arc::clone(&late);
    let demo = Demo::answered("update-late", move |home| {
        let answers = wq_data::fake::after(home, 2).unwrap();
        Box::new(move |query| {
            let mut answer = answers(query);
            let mut late = left_out.lock().unwrap();
            if late.is_none() && *query == Query::daily_snapshot("2026-01-01") {
                let row = answer.rows.pop().unwrap();
                *late = Some(row[1].clone());
            }
            answer
        })
    });
    let first = demo.ask("data_update");
    assert_eq!((&first["status"], &first["filled"]), (&json!("updated"), &json!([])));

    let done = demo.ask("data_update");
    let theirs = late.lock().unwrap().clone().unwrap();
    let (exchange, digits) = theirs.split_once('.').unwrap();
    let code = format!("{digits}.{}", exchange.to_uppercase());
    assert_eq!(
        done["filled"],
        json!([{"date": "2026-01-01", "codes": [code]}]),
        "{done}"
    );
    let text = done["text"].as_str().unwrap();
    assert!(text.contains("2026-01-01") && text.contains(&code), "{text}");
    assert_eq!((&done["ok"], &done["status"]), (&json!(true), &json!("up_to_date")));
    assert_eq!(demo.ask("data_update")["filled"], json!([]));
}

/// Without a calendar an update is due by the weekdays, which are holidays here. It brings no new day, but a calendar
/// that knows.
#[test]
fn an_update_that_was_only_estimated_is_not_due_once_it_was_made() {
    let demo = Demo::after(0, "update-estimate");
    fs::remove_file(demo.home.join("trading_days.json")).unwrap();
    assert_eq!(demo.ask("data_status")["update_due"], true);
    let done = demo.ask("data_update");
    assert_eq!((&done["ok"], &done["status"]), (&json!(true), &json!("up_to_date")));
    assert_eq!(done["days"], json!([]));
    assert_eq!(done["data_version"], done["previous_version"]);
    assert!(demo.home.join("trading_days.json").is_file());
    assert_eq!(demo.ask("data_status")["update_due"], false);
}

/// Whatever the day: it is five in the afternoon of the data's last day, so no day can have closed since.
#[test]
fn an_update_is_due_while_the_calendar_does_not_read_and_mends_it() {
    let mut demo = Demo::after(0, "update-calendar");
    demo.context.fresh.now = || "2025-12-31T09:00:00+00:00".into();
    assert_eq!(demo.ask("data_status")["update_due"], false);
    fs::write(demo.home.join("trading_days.json"), "{").unwrap();
    assert_eq!(demo.ask("data_status")["update_due"], true);
    assert_eq!(demo.ask("data_update")["status"], "up_to_date");
    assert_eq!(demo.ask("data_status")["update_due"], false);
}

/// data_delistings says that the next update takes the file.
#[test]
fn an_update_without_a_new_day_takes_the_overrides_file_that_changed() {
    let demo = Demo::after(0, "update-overrides");
    demo.put_overrides("# 没有要改的\n".as_bytes());
    assert_eq!(demo.pending()["code"], "changed");
    let done = demo.ask("data_update");
    assert_eq!(done["status"], "up_to_date");
    assert_ne!(done["data_version"], done["previous_version"]);
    assert_eq!(demo.pending(), Value::Null);
    let again = demo.ask("data_update");
    assert_eq!(again["data_version"], again["previous_version"]);
    assert_ne!(again["text"], done["text"], "the text says what was done");
}

/// Asked for the rows of 2026-01-02, the server gives those of the day before. The job has done its work, and it is its
/// result that says no.
#[test]
fn an_update_given_rows_of_another_day_ends_with_a_result_that_is_not_ok() {
    let mut demo = Demo::answered("update-rejected", |home| {
        let right = wq_data::fake::after(home, 2).unwrap();
        Box::new(move |query| match *query == Query::daily_snapshot("2026-01-02") {
            true => right(&Query::daily_snapshot("2026-01-01")),
            false => right(query),
        })
    });
    demo.context.jobs = Some(Queue::beside(
        &common::folder("update-rejected-app").join("settings.json"),
    ));
    let before = demo.ask("data_status")["current_version"].take();
    let started = call(&demo.context, "jobs_start", &json!({"kind": "data_update"}));
    let id = json!({"id": started["id"]});
    let job = || call(&demo.context, "jobs_show", &id);
    let running = |job: &Value| job["state"] == "queued" || job["state"] == "running";
    let deadline = Instant::now() + Duration::from_secs(60);
    while running(&job()) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(job()["state"], "succeeded");
    let result = call(&demo.context, "jobs_result", &id);
    assert_eq!((&result["ok"], &result["status"]), (&json!(false), &json!("rejected")));
    let problems = result["problems"].as_array().unwrap();
    assert!(problems.len() == 1 && problems[0] != "", "{result}");
    assert_eq!(
        (&result["data_version"], &result["previous_version"]),
        (&before, &before)
    );
    assert_eq!(demo.ask("data_status")["current_version"], before);
}

/// Before anything is asked of BaoStock, and in the words data_delistings has for it.
#[test]
fn a_mistake_in_the_overrides_file_stops_the_update_before_it_connects() {
    let demo = Demo::after(2, "update-bad-overrides");
    for mistake in ["000001.SZ = 1".as_bytes(), b"\xff"] {
        demo.put_overrides(mistake);
        let refused = demo.ask("data_update");
        let pending = demo.pending();
        assert_eq!(refused["name"], "USAGE");
        let (code, loc, hint) = detail(&refused);
        assert_eq!((code, loc), ("bad_file", &json!([])));
        assert_eq!(pending["code"], code);
        assert_eq!(hint, format!("{}。改好后再更新一次", pending["hint"].as_str().unwrap()));
    }
    assert_eq!(demo.server.connections(), 0);
}

/// The file may be whole: the answer is that of every file the system keeps closed, not of one with a mistake.
fn stops_at_a_closed_file(demo: &Demo, name: &str, code: &str) {
    let refused = demo.ask("data_update");
    assert_eq!(
        (&refused["name"], detail(&refused).0),
        (&json!(name), code),
        "{refused}"
    );
    assert_eq!(demo.server.connections(), 0);
}

#[cfg(unix)]
#[test]
fn an_overrides_file_without_permission_stops_the_update_as_any_closed_file() {
    use std::os::unix::fs::PermissionsExt;
    let demo = Demo::after(2, "update-closed-overrides");
    demo.put_overrides(b"");
    let file = demo.home.join(OVERRIDES);
    fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
    assert!(
        fs::read(&file).is_err(),
        "permissions bind no root user: run the tests as another one"
    );
    stops_at_a_closed_file(&demo, "USAGE", "no_access");
}

#[cfg(windows)]
#[test]
fn an_overrides_file_in_use_stops_the_update_as_any_closed_file() {
    use std::os::windows::fs::OpenOptionsExt;
    let demo = Demo::after(2, "update-closed-overrides");
    demo.put_overrides(b"");
    let file = demo.home.join(OVERRIDES);
    let _open = fs::File::options().read(true).share_mode(0).open(file).unwrap();
    stops_at_a_closed_file(&demo, "LOCKED", "file_in_use");
}

/// Even where it leads back into the data root.
#[cfg(unix)]
#[test]
fn an_update_writes_through_no_link() {
    for folder in ["raw", "raw/baostock"] {
        let demo = Demo::after(2, "update-linked");
        let (real, link) = (demo.home.join("elsewhere"), demo.home.join(folder));
        fs::create_dir_all(&real).unwrap();
        fs::remove_dir_all(&link).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let refused = demo.ask("data_update");
        assert_eq!(
            (&refused["name"], detail(&refused).0),
            (&json!("USAGE"), "outside_data_root"),
            "{folder}"
        );
        assert_eq!(demo.server.connections(), 0);
        assert_eq!(fs::read_dir(&real).unwrap().count(), 0);
    }
}

#[test]
fn a_build_that_may_not_reach_baostock_says_so() {
    let mut demo = Demo::after(2, "update-refused");
    demo.context.baostock = None;
    let refused = demo.ask("data_update");
    assert_eq!(
        (&refused["name"], detail(&refused).0),
        (&json!("UNREACHABLE"), "source_missing")
    );
}

/// An update cut short while it fetched the history of new index members: the next one goes on with it.
#[test]
fn an_update_is_due_while_the_data_lacks_the_history_of_new_members() {
    let demo = Demo::after(0, "update-joining");
    demo.ask("data_update");
    assert_eq!(demo.ask("data_status")["update_due"], false);
    edit_version(&demo.home, |version| {
        version["source"]["joining_since"] = json!("2025-12-01")
    });
    assert_eq!(demo.ask("data_status")["update_due"], true);
}

/// The data of a build on 2026-01-10 and a year without an update: 296 weekdays up to Monday 2027-03-01, of which a
/// version adds 250 at most. BaoStock's answers are the made-up market's, but what other says.
fn long_ago(test: &str, other: impl Fn(&Query) -> Option<Answer> + Send + Sync + 'static) -> Setup {
    let market = wq_data::fake::made_up(STOCKS);
    let answers = move |query: &Query| other(query).unwrap_or_else(|| market(query));
    let mut setup = Setup::answered(test, Box::new(answers));
    let build = json!({"years": 1, "scope": {"indexes": ["000300.SH"]}});
    assert_eq!(setup.ask("data_build", build)["status"], "built");
    setup.context.fresh.now = || "2027-03-01T11:00:00+00:00".into();
    setup
}

fn ended(setup: &Setup, id: &Value) -> Value {
    waited(|| !setup.ask("jobs_show", id.clone())["ended_at"].is_null());
    let job = setup.ask("jobs_show", id.clone());
    assert_eq!(job["state"], "succeeded", "{job}");
    setup.ask("jobs_result", id.clone())
}

/// Cancelled, or the window closed, while it waits for a day of its second version.
#[test]
fn a_long_update_stopped_on_the_way_says_up_to_which_day_the_data_are_and_what_is_left() {
    for (test, closed) in [("update-long-cancel", false), ("update-long-close", true)] {
        let setup = long_ago(test, |_| None);
        let snapshots = "query_daily_history_k_AStock";
        setup
            .server
            .fault(Fault::new(snapshots, Action::Stall).with_field("2027-01-05"));
        let id = setup.start_job("data_update", json!({}));
        waited(|| setup.ask("jobs_show", id.clone())["params"]["day"] == "2027-01-05");
        match closed {
            true => drop(setup.context.jobs.as_ref().unwrap().stop_all()),
            false => drop(setup.ask("jobs_cancel", id.clone())),
        }
        let done = ended(&setup, &id);
        assert_eq!(
            (&done["status"], done["days"].as_array().unwrap().len()),
            (&json!("updated"), 250)
        );
        assert_eq!(
            done["text"],
            "已经更新到 2026-12-25，后面还有 46 个交易日没有更新（任务中途停下了），再更新一次会从那里接着"
        );
        assert_eq!(setup.ask("data_status", json!({}))["update_due"], true);
        if !closed {
            let id = setup.start_job("data_update", json!({}));
            assert_eq!(
                ended(&setup, &id)["text"],
                "更新完成：新增 46 个交易日，数据到 2027-03-01"
            );
        }
    }
}

/// The rows of 2027-01-05 are those of the day before.
#[test]
fn a_long_update_given_bad_rows_on_the_way_says_so_with_the_days_it_has() {
    let market = wq_data::fake::made_up(STOCKS);
    let setup = long_ago("update-long-rejected", move |query| match query {
        Query::DailyHistoryKAStock { date } if date == "2027-01-05" => {
            Some(market(&Query::daily_snapshot("2027-01-04")))
        }
        _ => None,
    });
    let done = setup.ask("data_update", json!({}));
    let text = done["text"].as_str().unwrap();
    let (kept, left) = (
        "已经更新到 2026-12-25，后面还有 46 个交易日没有更新（",
        "），再更新一次会从那里接着",
    );
    assert!(text.starts_with(kept) && text.ends_with(left), "{text}");
    assert!(text.contains("2027-01-04"), "{text}");
}

fn edit_version(home: &Path, edit: impl Fn(&mut Value)) {
    let path = home.join(format!("versions/{}.json", Store::open(home).unwrap().id()));
    let mut version = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    edit(&mut version);
    fs::write(&path, version.to_string()).unwrap();
}
