//! data_build against a server with a made-up market (wq_data::fake::made_up): what it answers, what the folder is
//! before, between and after, and what stops it. The data a build makes is tested in wq-data, tests/build.rs.

mod common;

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use common::market::{Setup, waited};
use common::{A_DATA_FILE, call, detail, files, folder, while_closed, write};
use serde_json::{Value, json};
use wq_service::{Context, events};
use wq_source::fake::{Action, FakeServer, Fault, Received};
use wq_store::scope::Scope;
use wq_store::{BUILD, BuildPlan};

impl Setup {
    /// Starts the build as a job: its id, as the operations take it.
    fn start(&self, request: Value) -> Value {
        self.start_job("data_build", request)
    }

    /// Starts the build and cancels it while it waits for what method answers of the stock.
    fn cut_short(&self, request: Value, method: &'static str, stock: &'static str) {
        self.server.fault(Fault::new(method, Action::Stall).with_field(stock));
        let id = self.start(request);
        let asked =
            |request: &Received| request.method() == method && request.fields.iter().any(|field| field == stock);
        waited(|| self.server.requests().iter().any(asked));
        self.ask("jobs_cancel", id.clone());
        waited(|| !self.ask("jobs_show", id.clone())["ended_at"].is_null());
    }

    fn build(&self) -> Value {
        self.ask("data_build", listed(&["600000.SH", "002001.SZ"]))
    }

    fn check(&self) -> Value {
        self.ask("folder_check", json!({"path": self.home}))
    }

    /// The build refused with nothing asked of BaoStock and no file touched: its name and its one detail.
    fn refused(&self) -> (String, Value) {
        let before = self.home.exists().then(|| files(&self.home));
        let refused = self.build();
        assert_eq!(self.server.connections(), 0, "{refused}");
        assert_eq!(self.home.exists().then(|| files(&self.home)), before);
        let detail = refused["detail"][0].clone();
        assert_eq!(detail["loc"], json!([]), "{refused}");
        (refused["name"].as_str().unwrap().into(), detail)
    }
}

fn listed(stocks: &[&str]) -> Value {
    json!({"years": 1, "scope": {"stocks": stocks}})
}

#[test]
fn a_build_answers_what_it_made_with_the_days_since() {
    let mut setup = Setup::new("build-days");
    // Tuesday evening: a day has closed since yesterday.
    setup.context.fresh.now = || "2026-01-06T11:00:00+00:00".into();
    let request = json!({"years": 1, "scope": {"indexes": ["000300.SH"], "stocks": ["002001.SZ"]}});
    let done = setup.ask("data_build", request);
    let status = setup.ask("data_status", json!({}));
    let requests = setup.server.requests();
    let sent = requests.iter().filter(|request| request.method() != "logout").count();
    let expected = [
        ("status", json!("built")),
        ("version", status["current_version"].clone()),
        ("version_name", status["data_version_name"].clone()),
        ("first", json!("2025-01-07")),
        ("last", json!("2026-01-06")),
        ("days", json!(261)),
        ("requests", json!(sent)),
        ("stocks", json!(5)),
        ("text", Value::Null),
    ];
    for (field, value) in expected {
        assert_eq!(done[field], value, "{field}: {done}");
    }
    let pool = setup.ask("pools_show", json!({"id": done["pool_id"]}));
    assert_eq!(pool["name"], "首次建库名单");
    assert_eq!(pool["stocks"].as_array().unwrap().len(), 1, "{pool}");
    assert_eq!(status["update_due"], false);
    assert_eq!(setup.check()["kind"], "app_data");
    assert_eq!(setup.ask("setup_status", json!({}))["has_data"], true);
}

/// BaoStock's calendar has days whose rows it has not published yet; the market with them comes later.
#[test]
fn a_build_ends_with_the_last_day_published_and_an_update_adds_those_after_it() {
    let mut setup = Setup::new("build-late-days");
    let last = wq_store::date::parse_iso("2026-01-07").unwrap();
    let late = FakeServer::answering(wq_data::fake::made_up_until(3, last));
    let whole = setup.context.baostock.replace(late.address());
    let built = setup.ask("data_build", listed(&["600000.SH"]));
    assert_eq!(built["last"], "2026-01-07", "{built}");
    assert_eq!(setup.ask("data_status", json!({}))["update_due"], true);
    setup.context.baostock = whole;
    let updated = setup.ask("data_update", json!({}));
    assert_eq!(updated["days"], json!(["2026-01-08", "2026-01-09"]), "{updated}");
}

/// A stock's days are 2 s, one request and 243 days of 40 bytes, its factors half a second, one request and 8 KB; the
/// indexes' 24 lists of members, 3 minutes, are there before the first stock.
#[test]
fn an_estimate_leaves_out_what_a_build_cut_short_downloaded() {
    let codes = ["600000.SH", "600001.SH", "600002.SH", "002000.SZ"];
    for (at, already, less) in [
        ("query_history_k_data_plus", 2, [24 + 2, 180 + 2 * 2, 2 * 243 * 40]),
        (
            "query_adjust_factor",
            4,
            [24 + 4 + 2, 180 + 4 * 2 + 1, 4 * 243 * 40 + 2 * 8192],
        ),
    ] {
        let setup = Setup::new(&format!("build-already-{already}"));
        let before = setup.ask("data_build_estimate", listed(&codes));
        assert_eq!((&before["stocks"], &before["already"]), (&json!(4), &json!(0)));
        setup.cut_short(listed(&codes), at, "sh.600002");
        let sent = setup.server.requests().len();
        let after = setup.ask("data_build_estimate", listed(&codes));
        assert_eq!(setup.server.requests().len(), sent, "sends no request");
        assert_eq!((&after["stocks"], &after["already"]), (&json!(4), &json!(already)));
        let of = |field: &str| before[field].as_i64().unwrap() - after[field].as_i64().unwrap();
        assert_eq!(["requests", "seconds", "bytes"].map(of), less, "{at}");
        assert_eq!(["days", "history_bytes"].map(of), [0, 0], "{at}");
    }
}

/// The setup's first step picks a folder that is the data root only after the second, which shows the estimate.
#[test]
fn an_estimate_is_of_the_folder_it_names() {
    let request = listed(&["600000.SH", "600001.SH"]);
    let (mut begun, built) = (Setup::new("estimate-begun"), Setup::new("estimate-built"));
    let nothing = begun.ask("data_build_estimate", request.clone());
    begun.cut_short(request.clone(), BARS, "sh.600001");
    built.build();
    let of = |setup: &Setup, home: &Path| {
        let mut request = request.clone();
        request["home"] = json!(home);
        setup.ask("data_build_estimate", request)
    };

    let left = begun.ask("data_build_estimate", request.clone());
    assert_eq!((&nothing["already"], &left["already"]), (&json!(0), &json!(1)));
    assert_eq!(built.ask("data_build_estimate", request.clone()), nothing);
    assert_eq!(of(&begun, Path::new("")), left, "the one in use");
    assert_eq!(of(&built, &begun.home), left);
    assert_eq!(
        of(&built, &begun.home.join("missing/..")),
        left,
        "written as folder_check takes it"
    );

    let elsewhere = folder("estimate-elsewhere");
    fs::create_dir_all(elsewhere.join("empty")).unwrap();
    write(&elsewhere.join("a file"), b"");
    for (path, what) in [
        (elsewhere.join("empty"), "empty"),
        (elsewhere.join("missing"), "missing"),
        (elsewhere.join("a file"), "no folder"),
        (built.home.clone(), "with data"),
    ] {
        assert_eq!(of(&begun, &path), nothing, "{what}");
    }
    begun.context.protected_dirs = vec![begun.home.clone()];
    assert_eq!(of(&begun, &begun.home), nothing, "the App's own");
}

/// Whatever is asked for: only the last step is done. Its 20 MB are what the estimate of any build has over.
#[test]
fn an_estimate_of_a_version_written_downloads_nothing() {
    let setup = Setup::new("build-already-written");
    let built = setup.build();
    fs::remove_file(setup.home.join("manifest.json")).unwrap();
    let estimate = setup.ask("data_build_estimate", json!({"years": 5, "scope": {"all": true}}));
    let of = |field: &str| estimate[field].as_i64().unwrap();
    assert_eq!(
        (&estimate["stocks"], &estimate["already"]),
        (&built["stocks"], &built["stocks"])
    );
    assert_eq!((of("seconds"), of("requests"), of("bytes")), (0, 10, 20_000_000));
}

#[test]
fn a_data_root_with_data_is_not_built_again() {
    let setup = Setup::new("build-exists");
    let built = setup.build();
    let connections = setup.server.connections();
    let again = setup.build();
    assert_eq!(
        (&again["status"], &again["version"]),
        (&json!("exists"), &built["version"])
    );
    assert_eq!((&again["first"], &again["stocks"]), (&Value::Null, &json!(0)));
    assert_eq!(setup.server.connections(), connections);
}

/// The time is Tuesday evening: a day has closed since the build's last one. The answer of that day's bars does not
/// come.
fn job_in_its_update(test: &str) -> (Setup, Value) {
    let mut setup = Setup::new(test);
    setup.context.fresh.now = || "2026-01-06T11:00:00+00:00".into();
    setup
        .server
        .fault(Fault::new(BARS, Action::Stall).with_field("2026-01-06"));
    let request = listed(&["600000.SH", "002001.SZ"]);
    let id = setup.start(request);
    waited(|| of_tuesday(&setup.server.requests()));
    (setup, id)
}

const BARS: &str = "query_history_k_data_plus";

/// Whether that day's bars were asked for.
fn of_tuesday(requests: &[Received]) -> bool {
    let day = |request: &&Received| request.fields.iter().any(|field| field == "2026-01-06");
    requests.iter().filter(day).any(|request| request.method() == BARS)
}

/// The result of the job once it has ended.
fn built_all_the_same(setup: &Setup, id: &Value) -> Value {
    waited(|| !setup.ask("jobs_show", id.clone())["ended_at"].is_null());
    let job = setup.ask("jobs_show", id.clone());
    assert_eq!((&job["state"], &job["fraction"]), (&json!("succeeded"), &json!(1.0)));
    let result = setup.ask("jobs_result", id.clone());
    assert_eq!(
        (&result["status"], &result["last"]),
        (&json!("built"), &json!("2026-01-05"))
    );
    let text = result["text"].as_str().unwrap();
    assert!(text.contains("没有补上") && text.contains("下次更新"), "{text}");
    assert!(result["pool_id"].is_string(), "{result}");
    result
}

/// Closing the window waits seconds for a job, and the days since may take minutes.
#[test]
fn the_stocks_listed_are_a_pool_before_the_days_since_are_asked_for() {
    let pools = |setup: &Setup| setup.ask("pools_list", json!({}))["rows"].clone();
    let (setup, id) = job_in_its_update("build-pool-early");
    assert_eq!(pools(&setup)[0]["name"], "首次建库名单");
    setup.ask("jobs_cancel", id.clone());
    built_all_the_same(&setup, &id);

    // the same for a version that only lacks its last step
    for left in ["manifest.json", "pools"] {
        let path = setup.home.join(left);
        fs::remove_file(&path).or_else(|_| fs::remove_dir_all(&path)).unwrap();
    }
    let sent = setup.server.requests().len();
    let id = setup.start(listed(&["600000.SH"]));
    waited(|| of_tuesday(&setup.server.requests()[sent..]));
    let found = pools(&setup);
    assert_eq!(
        (&found[0]["name"], found[0]["count"].as_i64()),
        (&json!("首次建库名单"), Some(2)),
        "{found}"
    );
    setup.ask("jobs_cancel", id.clone());
    built_all_the_same(&setup, &id);
}

#[test]
fn a_build_cancelled_once_its_version_is_there_has_succeeded() {
    let (setup, id) = job_in_its_update("build-cancelled-late");
    setup.ask("jobs_cancel", id.clone());
    built_all_the_same(&setup, &id);
}

#[test]
fn a_build_stopped_with_the_window_once_its_version_is_there_has_succeeded() {
    let (setup, id) = job_in_its_update("build-closed-late");
    assert!(setup.context.jobs.as_ref().unwrap().stop_all());
    built_all_the_same(&setup, &id);
}

#[test]
fn a_build_that_loses_baostock_once_its_version_is_there_has_succeeded() {
    for (test, action, times, kind) in [
        ("build-blocked-late", blocked(), 1, "blocked"),
        ("build-kicked-late", Action::Kick, 2, "taken_over"),
    ] {
        let mut setup = Setup::new(test);
        setup.context.fresh.now = || "2026-01-06T11:00:00+00:00".into();
        let fault = Fault::new("query_history_k_data_plus", action).with_field("2026-01-06");
        setup.server.fault(fault.times(times));
        let id = setup.start(listed(&["600000.SH", "002001.SZ"]));
        let stopped = built_all_the_same(&setup, &id)["stopped"].take();
        assert_eq!(
            (&stopped["source"]["kind"], &stopped["kept"]["last_day"]),
            (&json!(kind), &json!("2026-01-05"))
        );
        assert_eq!(setup.ask("data_status", json!({}))["update_due"], true);
    }
}

/// A build cancelled at its second stock, then one that goes on with it and adds a day: every progress the page hears.
#[test]
fn the_share_done_that_a_page_hears_never_goes_back() {
    let mut setup = Setup::new("build-progress");
    setup.context.fresh.now = || "2026-01-06T11:00:00+00:00".into();
    let heard = Arc::new(Mutex::new(Vec::new()));
    let (hears, home) = (Arc::clone(&heard), setup.home.display().to_string());
    events::listen(Box::new(move |job| {
        if job.home.as_ref() == Some(&home) {
            hears.lock().unwrap().push(serde_json::to_value(job).unwrap());
        }
    }));
    let request = listed(&["600000.SH", "600001.SH", "002001.SZ"]);
    let stall = Fault::new("query_history_k_data_plus", Action::Stall);
    setup.server.fault(stall.with_field("sh.600001"));
    let first = setup.start(request.clone());
    let at = |job: &Value| job["stage"] == "build_stocks" && job["params"]["code"] == "600001.SH";
    waited(|| at(&setup.ask("jobs_show", first.clone())));
    setup.ask("jobs_cancel", first.clone());
    waited(|| setup.ask("jobs_show", first.clone())["state"] == "cancelled");
    let second = setup.start(request);
    waited(|| setup.ask("jobs_show", second.clone())["state"] == "succeeded");
    waited(|| heard.lock().unwrap().iter().any(|job| job["stage"] == "done")); // a moment after jobs_show knows it
    events::stop_listening();

    let mut heard = heard.lock().unwrap().clone();
    heard.sort_by_key(|job| job["seq"].as_i64());
    let of = |id: &Value| {
        heard
            .iter()
            .filter(|job| job["id"] == id["id"])
            .cloned()
            .collect::<Vec<_>>()
    };
    let share = |job: &Value| job["fraction"].as_f64().unwrap();
    for id in [&first, &second] {
        let shares: Vec<f64> = of(id).iter().map(share).collect();
        assert!(shares.is_sorted(), "{shares:?}");
    }
    let (before, after) = (of(&first), of(&second));
    assert!((share(after.last().unwrap()) - 1.0).abs() < 1e-9);
    assert!(after.iter().any(|job| job["stage"] == "update_commit"));
    let there = |jobs: &[Value]| share(jobs.iter().find(|job| at(job)).unwrap());
    assert!(
        (there(&before) - there(&after)).abs() < 1e-9,
        "what is downloaded counts"
    );
}

/// The page that sets WeQuant up goes on with a build while another folder with data is in use.
#[test]
fn going_on_with_a_build_from_another_folder_leaves_that_folder_alone() {
    let setup = Setup::new("build-from-elsewhere");
    let base = setup.home.parent().unwrap();
    let (other, unfinished) = (base.join("other"), base.join("unfinished"));
    let mut context = setup.context.clone();
    let ask = |context: &Context, operation: &str, request: Value| call(context, operation, &request);
    context.home = Some(other.clone());
    let built = ask(&context, "data_build", listed(&["600000.SH"]));
    assert_eq!(built["status"], "built", "{built}");
    (context.home, context.default_home) = (None, Some(base.join("default")));
    let used = ask(&context, "data_use_home", json!({"path": other}));
    assert_eq!(used["home"], json!(other), "{used}");
    fs::create_dir(&unfinished).unwrap();
    plan().write(&unfinished).unwrap();
    assert_eq!(
        ask(&context, "folder_check", json!({"path": unfinished}))["kind"],
        "unfinished_build"
    );

    let before = files(&other);
    let used = ask(&context, "data_use_home", json!({"path": unfinished, "empty_ok": true}));
    assert_eq!(used["home"], json!(unfinished), "{used}");
    let job = ask(
        &context,
        "jobs_start",
        json!({"kind": "data_build", "request": listed(&["600000.SH"])}),
    );
    assert_eq!(job["home"], json!(unfinished));
    let show = || ask(&context, "jobs_show", json!({"id": job["id"]}));
    waited(|| show()["state"] == "succeeded");
    assert_eq!(files(&other), before);
    assert_eq!(ask(&context, "data_status", json!({}))["home"], json!(unfinished));
}

fn plan() -> BuildPlan {
    let day = |text| wq_store::date::parse_iso(text).unwrap();
    BuildPlan {
        first: day("2025-01-08"),
        last: day("2026-01-07"),
        years: 1,
        scope: Scope::new(false, &[], &["600000.SH".into()]).unwrap(),
        pool_name: None,
        started_at: "2026-01-08T01:00:00+00:00".into(),
    }
}

/// The calendar fails once and is answered, a stock's days fail once and are not answered in time: the page shows the
/// second failure alone, at the stage the build is at.
#[test]
fn a_build_that_asks_again_after_a_failure_shows_it_until_it_is_answered() {
    let setup = Setup::new("build-short-retry");
    let days = |action| Fault::new(BARS, action).with_field("sh.600000");
    for fault in [
        Fault::new("query_trade_dates", Action::Close),
        days(Action::Close),
        days(Action::Stall),
    ] {
        setup.server.fault(fault);
    }
    let id = setup.start(listed(&["600000.SH"]));
    let asked = || {
        setup
            .server
            .requests()
            .iter()
            .filter(|request| request.fields.iter().any(|field| field == "sh.600000"))
            .count()
    };
    waited(|| asked() == 2);
    let job = setup.ask("jobs_show", id.clone());
    assert_eq!(
        (&job["state"], &job["stage"]),
        (&json!("running"), &json!("build_stocks"))
    );
    let source = &job["source"];
    assert_eq!(
        (&source["kind"], &source["tries"], &source["until"]),
        (&json!("no_answer"), &json!(1), &Value::Null)
    );
    assert!(source["next_at"].is_string());
    setup.ask("jobs_cancel", id.clone());
    setup.hurried(&id);
}

/// The connection breaks at a stock's days, and five logins after that: so many as a job tries before it waits.
fn down_at(server: &FakeServer, stock: &str) {
    server.fault(Fault::new(BARS, Action::Close).with_field(stock));
    let logins = Fault::new("login", Action::Close).times(5);
    server.fault(Fault { from: 2, ..logins });
}

/// The user has it tried now instead of in a minute.
#[test]
fn a_build_goes_on_once_baostock_answers_again() {
    let setup = Setup::new("build-tried-now");
    down_at(&setup.server, "sz.002001");
    let id = setup.start(listed(&["002001.SZ", "600000.SH"]));
    let job = || setup.ask("jobs_show", id.clone());
    waited(|| job()["stage"] == "source_wait");
    setup.ask("jobs_try_now", id.clone());
    waited(|| !job()["ended_at"].is_null());
    let done = job();
    assert_eq!(
        (&done["state"], done.get("source")),
        (&json!("succeeded"), None),
        "{done}"
    );
    let result = setup.ask("jobs_result", id.clone());
    assert_eq!((&result["stocks"], &result["missing"]), (&json!(2), &Value::Null));
}

fn blocked() -> Action {
    Action::Error {
        code: "10001011".into(),
        message: "黑名单用户".into(),
    }
}

/// BaoStock says at the second stock that this computer is on its blacklist.
#[test]
fn a_build_that_baostock_blocks_ends_and_says_so_with_its_code() {
    static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());
    events::listen_log(Box::new(|line| LINES.lock().unwrap().push(line.into())));
    let setup = Setup::new("build-blocked");
    setup.server.fault(Fault::new(BARS, blocked()).with_field("sz.002001"));
    let id = setup.start(listed(&["002001.SZ", "600000.SH"]));
    waited(|| !setup.ask("jobs_show", id.clone())["ended_at"].is_null());
    let job = setup.ask("jobs_show", id);
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(job["error"]["detail"][0]["code"], "source_blocked");
    let source = json!({"kind": "blocked", "number": "10001011", "next_at": null, "until": null, "tries": 1});
    assert_eq!(job["source"], source);
    assert_eq!((&job["kept"]["stocks"], &job["kept"]["of"]), (&json!(1), &json!(2)));
    let last = setup.server.requests().pop().unwrap();
    assert!(
        last.method() == BARS && last.fields.contains(&"sz.002001".into()),
        "{last:?}"
    );
    let lines = LINES.lock().unwrap();
    assert!(lines.iter().any(|line| line.contains("10001011")), "{lines:?}");
}

/// The stock's days do not come, twice and twice again after the other's.
#[test]
fn a_stock_that_data_go_without_is_named_until_an_update_brings_it() {
    let setup = Setup::new("build-without-one");
    let broken = Fault::new(BARS, Action::Close).with_field("sh.600000");
    setup.server.fault(broken.times(4));
    let built = setup.build();
    let named = &built["missing"]["stocks"][0];
    assert_eq!(
        (&built["status"], &built["missing"]["count"]),
        (&json!("built"), &json!(1))
    );
    assert_eq!(
        (&named["code"], &named["name"]),
        (&json!("600000.SH"), &json!("股票1")),
        "{built}"
    );
    assert_eq!(setup.ask("data_status", json!({}))["missing"], built["missing"]);

    let updated = setup.ask("data_update", json!({}));
    assert!(updated["text"].as_str().unwrap().contains("600000.SH"), "{updated}");
    assert_eq!((updated.get("missing"), &updated["filled"]), (None, &json!([])));
    assert_eq!(setup.ask("data_status", json!({})).get("missing"), None);
}

#[test]
fn a_build_without_too_many_stocks_ends_and_names_them() {
    let setup = Setup::new("build-without-many");
    for stock in ["sh.600000", "sh.600001"] {
        let broken = Fault::new(BARS, Action::Close).with_field(stock);
        setup.server.fault(broken.times(4));
    }
    let id = setup.start(listed(&["002001.SZ", "600000.SH", "600001.SH"]));
    waited(|| !setup.ask("jobs_show", id.clone())["ended_at"].is_null());
    let job = setup.ask("jobs_show", id);
    assert_eq!(job["error"]["detail"][0]["code"], "source_too_many_missing", "{job}");
    let missing = &job["source"]["missing"];
    assert_eq!(
        (&job["source"]["kind"], &missing["count"]),
        (&json!("too_many_missing"), &json!(2))
    );
    assert_eq!((&job["kept"]["stocks"], &job["kept"]["of"]), (&json!(1), &json!(3)));
}

/// BaoStock is down from the second stock on; the user cancels while the build waits to ask again.
#[test]
fn a_build_cancelled_while_it_waits_leaves_a_folder_that_says_what_it_was_asked_for_and_is_built_on() {
    let setup = Setup::new("build-cancelled");
    let codes = ["002001.SZ", "600000.SH"];
    let mut request = listed(&codes);
    request["pool_name"] = json!("我的股票");
    down_at(&setup.server, "sz.002001");

    let id = setup.start(request.clone());
    let job = || setup.ask("jobs_show", id.clone());
    waited(|| job()["stage"] == "source_wait");
    let waiting = job();
    assert_eq!(waiting["source"]["kind"], "no_answer", "{waiting}");
    assert_eq!(
        waiting["kept"],
        json!({"stocks": 1, "of": 2, "first_day": null, "last_day": null})
    );
    setup.ask("jobs_cancel", id.clone());
    waited(|| job()["state"] == "cancelled");

    let left = setup.check();
    assert_eq!(
        (&left["kind"], &left["why"]),
        (&json!("unfinished_build"), &Value::Null)
    );
    assert_eq!((&left["years"], &left["pool_name"]), (&json!(1), &json!("我的股票")));
    assert_eq!(left["scope"], json!({"all": false, "indexes": [], "stocks": codes}));
    assert_eq!(setup.ask("setup_status", json!({}))["needs_setup"], true);
    let missing = setup.ask("data_status", json!({}));
    assert_eq!(detail(&missing).0, "no_store");

    let done = setup.ask("data_build", request);
    assert_eq!(done["status"], "built");
    let pool = setup.ask("pools_show", json!({"id": done["pool_id"]}));
    assert_eq!(pool["name"], "我的股票");
}

/// Its days are not known then, but they are not lost: nothing is downloaded anew.
#[test]
fn a_build_whose_plan_does_not_read_now_waits_until_it_does() {
    let setup = Setup::new("build-plan-closed");
    let request = listed(&["600000.SH", "600001.SH"]);
    let histories = |code: &str| {
        let requests = setup.server.requests();
        let of = |request: &&Received| request.method() == BARS && request.fields.iter().any(|field| field == code);
        requests.iter().filter(of).count()
    };
    setup.cut_short(request.clone(), BARS, "sh.600001");

    let (before, connections) = (files(&setup.home), setup.server.connections());
    let (estimate, refused) = while_closed(&setup.home.join(BUILD), || {
        let refused = [setup.check(), setup.ask("data_build", request.clone())];
        (setup.ask("data_build_estimate", request.clone()), refused)
    });
    for (refused, at) in refused.iter().zip([json!(["path"]), json!([])]) {
        let (code, loc, hint) = detail(refused);
        assert_eq!(loc, &at, "{refused}");
        assert_eq!(code, if cfg!(windows) { "file_in_use" } else { "no_access" });
        assert!(hint.contains("build.json"), "{hint}");
    }
    assert_eq!(estimate["already"], 0);
    assert_eq!(files(&setup.home), before);
    assert_eq!(setup.server.connections(), connections);

    assert_eq!(setup.check()["kind"], "unfinished_build");
    assert_eq!(setup.ask("data_build", request)["status"], "built");
    assert_eq!(histories("sh.600000"), 1, "not downloaded again");
}

/// The page fills in what was asked for before; another folder may be in use by now.
#[test]
fn a_folder_with_an_unfinished_build_is_used_with_empty_ok_only() {
    let setup = Setup::new("build-use");
    setup.server.fault(Fault::new("login", Action::Close).times(100));
    write(&setup.home.join("raw/baostock/meta/stock_basic/all.bsr"), b"x");
    let unknown = setup.check();
    assert_eq!(unknown["kind"], "unfinished_build");
    for field in ["years", "scope", "pool_name"] {
        assert_eq!(unknown.get(field), None, "{field}: not known");
    }
    let other = Context {
        home: Some(setup.home.with_file_name("other")),
        ..setup.context.clone()
    };
    let before = files(&setup.home);
    let use_home = |empty_ok| {
        let request = json!({"path": setup.home, "empty_ok": empty_ok});
        call(&other, "data_use_home", &request)
    };
    let refused = use_home(false);
    let (code, _, hint) = detail(&refused);
    assert_eq!((&refused["name"], code), (&json!("USAGE"), "data_root_incomplete"));
    assert!(hint.contains("接着建"), "{hint}");
    assert_eq!(use_home(true)["home"], json!(setup.home));
    assert_eq!(files(&setup.home), before);
}

/// Of a list, by what it was asked for: the page has only the status else.
#[test]
fn listed_stocks_that_baostock_has_no_data_of_are_named() {
    let setup = Setup::new("build-missing");
    let done = setup.ask("data_build", listed(&["600000.SH", "430017.BJ", "605999.SH"]));
    assert_eq!((&done["status"], &done["stocks"]), (&json!("built"), &json!(1)));
    let text = done["text"].as_str().unwrap();
    assert!(text.contains("2 只") && text.contains("430017.BJ、605999.SH"), "{text}");
    let pool = setup.ask("pools_show", json!({"id": done["pool_id"]}));
    assert_eq!(
        pool["stocks"].as_array().unwrap().len(),
        3,
        "the pool is the user's list"
    );
}

#[test]
fn a_list_of_beijing_s_stocks_alone_is_refused_before_anything_is_asked() {
    let setup = Setup::new("build-beijing");
    let refused = setup.ask("data_build", listed(&["430017.BJ", "920000.BJ"]));
    let (code, loc, hint) = detail(&refused);
    assert_eq!((&refused["name"], code), (&json!("NOT_FOUND"), "no_data"));
    assert_eq!(loc, &json!(["scope", "stocks"]));
    assert!(hint.contains("北京"), "{hint}");
    assert_eq!((setup.server.connections(), setup.home.exists()), (0, false));

    let with_an_index = json!({"years": 1, "scope": {"indexes": ["000300.SH"], "stocks": ["430017.BJ"]}});
    assert_eq!(setup.ask("data_build", with_an_index)["status"], "built");
}

#[test]
fn stocks_without_a_bar_make_no_version_and_the_text_says_that_it_is_they() {
    let setup = Setup::new("build-no-bars");
    let done = setup.ask("data_build", listed(&["605999.SH"]));
    let requests = setup.server.requests();
    assert!(
        requests.iter().all(|asked| asked.method() != "query_adjust_factor"),
        "needless"
    );
    assert_eq!(
        (&done["status"], &done["version"]),
        (&json!("not_published"), &Value::Null)
    );
    assert_eq!((&done["pool_id"], &done["days"]), (&Value::Null, &json!(0)));
    assert!(done["text"].as_str().unwrap().contains("一根日线都没有"), "{done}");
}

/// Only manifest.json was missing. The version is of what was asked for then, and the text says of what.
#[test]
fn a_version_completed_for_another_request_is_told_by_its_years_and_stocks() {
    for (request, told) in [
        (listed(&["600000.SH", "002001.SZ"]), false),
        (json!({"years": 3, "scope": {"indexes": ["000300.SH"]}}), true),
    ] {
        let setup = Setup::new("build-completed");
        let built = setup.build();
        fs::remove_file(setup.home.join("manifest.json")).unwrap();
        let left = setup.check();
        assert_eq!((&left["kind"], &left["years"]), (&json!("unfinished_build"), &json!(1)));
        assert_eq!(left["scope"]["stocks"], json!(["002001.SZ", "600000.SH"]));
        let status = setup.ask("data_status", json!({}));
        let (code, _, hint) = detail(&status);
        assert!(code == "data_root_incomplete" && hint.contains("接着建"), "{status}");

        let done = setup.ask("data_build", request);
        for field in ["status", "version", "version_name", "first", "last", "days", "stocks"] {
            assert_eq!(done[field], built[field], "{field}");
        }
        assert!(done["pool_id"].is_string(), "the pool of the stocks built");
        let text = done["text"].as_str().unwrap_or_default();
        assert_eq!(text.contains("最近 1 年") && text.contains("2 只"), told, "{text}");
    }
}

/// build.json is there still: the process ended right before it was deleted.
#[test]
fn a_version_completed_saves_its_stocks_under_the_name_given_then() {
    let setup = Setup::new("build-completed-pool");
    setup.build();
    fs::remove_file(setup.home.join("manifest.json")).unwrap();
    let elsewhere = setup.home.with_file_name("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let named = BuildPlan {
        pool_name: Some("那时的名单".into()),
        ..plan()
    };
    named.write(&elsewhere).unwrap();
    fs::rename(elsewhere.join(BUILD), setup.home.join(BUILD)).unwrap();
    assert_eq!(setup.check()["pool_name"], "那时的名单");
    let mut request = listed(&["600001.SH"]);
    request["pool_name"] = json!("这次的名单");
    let done = setup.ask("data_build", request);
    let pool = setup.ask("pools_show", json!({"id": done["pool_id"]}));
    assert_eq!(pool["name"], "那时的名单");
    assert_eq!(pool["stocks"].as_array().unwrap().len(), 2, "{pool}");
}

/// Nothing says what that build was asked for, and its version is not whole: going on with it would lead here again.
#[test]
fn a_damaged_version_without_its_plan_is_not_said_to_be_built_on() {
    let setup = Setup::new("build-damaged");
    setup.build();
    fs::remove_file(setup.home.join("manifest.json")).unwrap();
    let axis = fs::read_dir(setup.home.join("axis"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let mut bytes = fs::read(&axis).unwrap();
    bytes[0] ^= 1;
    fs::write(&axis, bytes).unwrap();
    let refused = setup.build();
    let (code, _, hint) = detail(&refused);
    assert_eq!((&refused["name"], code), (&json!("USAGE"), "data_root_incomplete"));
    assert!(hint.contains("空文件夹") && !hint.contains("接着建"), "{hint}");
}

/// The folder a test makes is of kind, and a build there is refused with code and words.
fn not_built_in(test: &str, make: impl Fn(&Path), (kind, code, words): (&str, &str, &str)) {
    let setup = Setup::new(test);
    make(&setup.home);
    assert_eq!(setup.check()["kind"], kind);
    let (name, detail) = setup.refused();
    assert_eq!((name.as_str(), &detail["code"]), ("USAGE", &json!(code)));
    assert!(detail["hint"].as_str().unwrap().contains(words), "{detail}");
}

#[test]
fn data_that_lost_its_manifest_and_its_versions_is_not_built_over() {
    let lost = |home: &Path| {
        let setup = Setup::new("build-lost-source");
        setup.build();
        fs::rename(&setup.home, home).unwrap();
        fs::remove_file(home.join("manifest.json")).unwrap();
        fs::remove_dir_all(home.join("versions")).unwrap();
    };
    let refused = ("incomplete", "data_root_incomplete", "没有版本记录");
    not_built_in("build-lost", lost, refused);
}

#[test]
fn the_python_version_s_data_is_not_built_over() {
    let python = |home: &Path| _ = write(&home.join("manifest.json"), br#"{"version": 1, "tables": {}}"#);
    not_built_in("build-python", python, ("python_data", "python_data_root", "Python 版"));
}

#[test]
fn what_a_newer_wequant_began_to_build_is_left_to_it() {
    let newer = |home: &Path| _ = write(&home.join(BUILD), br#"{"format": 99}"#);
    let refused = ("incomplete", "data_root_incomplete", "请先更新桌面版");
    not_built_in("build-newer", newer, refused);
}

/// A strategy or a pool saved before there was any data makes the folder one of other files.
#[test]
fn a_data_root_that_holds_the_user_s_own_files_is_built_in() {
    let setup = Setup::new("build-other");
    write(&setup.home.join("notes.txt"), b"mine");
    setup.ask("pools_save", json!({"name": "mine", "codes": ["600000.SH"]}));
    assert_eq!(setup.check()["kind"], "other");
    assert_eq!(setup.build()["status"], "built");
    assert_eq!(fs::read(setup.home.join("notes.txt")).unwrap(), b"mine");
}

#[test]
fn the_days_since_that_do_not_come_are_told_and_fail_no_build() {
    let mut setup = Setup::new("build-since");
    setup.context.fresh.now = || "2026-01-06T11:00:00+00:00".into();
    setup.server.fault(Fault::new(BARS, blocked()).with_field("2026-01-06"));
    let done = setup.build();
    assert_eq!(
        (&done["status"], &done["last"]),
        (&json!("built"), &json!("2026-01-05"))
    );
    let text = done["text"].as_str().unwrap();
    assert!(text.contains("黑名单") && text.contains("下次更新"), "{text}");
    assert_eq!(setup.ask("data_status", json!({}))["update_due"], true);
}

#[test]
fn a_mistake_in_the_overrides_file_stops_the_build_before_it_connects() {
    let setup = Setup::new("build-overrides");
    write(&setup.home.join("overrides/delisting.toml"), b"000001.SZ = 1");
    let (name, detail) = setup.refused();
    assert_eq!((name.as_str(), &detail["code"]), ("USAGE", &json!("bad_file")));
    assert!(detail["hint"].as_str().unwrap().ends_with("改好后再建库"), "{detail}");
}

/// Its data files are there before its version: they are no data yet, nor lost.
#[test]
fn data_files_beside_the_record_of_a_build_are_an_unfinished_build() {
    let setup = Setup::new("build-files");
    write(&setup.home.join(A_DATA_FILE), b"x");
    assert_eq!(setup.check()["kind"], "incomplete");
    write(&setup.home.join(BUILD), b"{");
    assert_eq!(
        setup.check()["kind"],
        "incomplete",
        "a damaged record alone may be anyone's"
    );
    write(&setup.home.join("raw/baostock/meta/stock_basic/all.bsr"), b"x");
    assert_eq!(setup.check()["kind"], "unfinished_build");
}
