//! data_build against a server with a made-up market (wq_data::fake::made_up): what it answers, what the folder is
//! before, between and after, and what stops it. The data a build makes is tested in wq-data, tests/build.rs.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::{A_DATA_FILE, call, detail, files, folder, write};
use serde_json::{Value, json};
use wq_service::Context;
use wq_service::jobs::Queue;
use wq_source::fake::{Action, FakeServer, Fault};
use wq_store::BUILD;

/// The market's stocks are 600000.SH to 600005.SH and 002000.SZ to 002005.SZ, the first four of CSI 300.
const STOCKS: usize = 12;

/// An empty data root and a server; the time is Saturday 2026-01-10, so that the last day has a version of its own.
struct Setup {
    home: PathBuf,
    server: FakeServer,
    context: Context,
}

impl Setup {
    fn new(test: &str) -> Setup {
        let base = folder(test);
        fs::create_dir_all(&base).unwrap();
        let (home, settings) = (base.join("data"), base.join("settings.json"));
        let server = FakeServer::answering(wq_data::fake::made_up(STOCKS));
        let mut context = Context {
            home: Some(home.clone()),
            jobs: Some(Queue::beside(&settings)),
            settings: Some(settings),
            baostock: Some(server.address()),
            ..Context::default()
        };
        context.fresh.now = || "2026-01-10T01:00:00+00:00".into();
        Setup { home, server, context }
    }

    fn ask(&self, operation: &str, request: Value) -> Value {
        call(&self.context, operation, &request)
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
    setup.context.fresh.now = || "2026-01-06T11:00:00+00:00".into(); // Tuesday evening: a day has closed since yesterday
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

/// BaoStock cannot be reached at the second stock; the user cancels while the build waits to ask again.
#[test]
fn a_build_cancelled_while_it_waits_leaves_a_folder_that_says_what_it_was_asked_for_and_is_built_on() {
    let setup = Setup::new("build-cancelled");
    let codes = ["002001.SZ", "600000.SH"];
    let mut request = listed(&codes);
    request["pool_name"] = json!("我的股票");
    let fault = Fault::new("query_history_k_data_plus", Action::Close).with_field("sh.600000");
    setup.server.fault(fault.times(4));

    let started = setup.ask("jobs_start", json!({"kind": "data_build", "request": request}));
    let id = json!({"id": started["id"]});
    let job = || setup.ask("jobs_show", id.clone());
    waited(|| job()["stage"] == "build_reconnect");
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

fn waited(done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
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
}

#[test]
fn stocks_without_a_bar_make_no_version_and_the_text_says_that_it_is_they() {
    let setup = Setup::new("build-no-bars");
    let done = setup.ask("data_build", listed(&["605999.SH"]));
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
        assert_eq!(done["pool_id"].is_string(), true, "the pool of the stocks built");
        let text = done["text"].as_str().unwrap_or_default();
        assert_eq!(text.contains("最近 1 年") && text.contains("2 只"), told, "{text}");
    }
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

#[test]
fn a_folder_whose_data_does_not_open_is_not_built_in() {
    let lost = |home: &Path| {
        let setup = Setup::new("build-lost-source");
        setup.build();
        fs::rename(&setup.home, home).unwrap();
        fs::remove_file(home.join("manifest.json")).unwrap();
        fs::remove_dir_all(home.join("versions")).unwrap();
    };
    let python = |home: &Path| _ = write(&home.join("manifest.json"), br#"{"version": 1, "tables": {}}"#);
    let newer = |home: &Path| _ = write(&home.join(BUILD), br#"{"format": 99}"#);
    let cases: [(&str, &dyn Fn(&Path), &str, &str); 3] = [
        ("incomplete", &lost, "data_root_incomplete", "没有版本记录"),
        ("python_data", &python, "python_data_root", "Python 版"),
        ("incomplete", &newer, "data_root_incomplete", "请先更新桌面版"),
    ];
    for (n, (kind, make, code, words)) in cases.into_iter().enumerate() {
        let setup = Setup::new(&format!("build-refused-{n}"));
        make(&setup.home);
        assert_eq!(setup.check()["kind"], kind, "{words}");
        let (name, detail) = setup.refused();
        assert_eq!((name.as_str(), &detail["code"]), ("USAGE", &json!(code)), "{words}");
        assert!(detail["hint"].as_str().unwrap().contains(words), "{detail}");
    }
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
    let fault = Fault::new("query_history_k_data_plus", Action::Close).with_field("2026-01-06");
    setup.server.fault(fault.times(4));
    let done = setup.build();
    assert_eq!(
        (&done["status"], &done["last"]),
        (&json!("built"), &json!("2026-01-05"))
    );
    let text = done["text"].as_str().unwrap();
    assert!(text.contains("连不上 BaoStock") && text.contains("下次更新"), "{text}");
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
