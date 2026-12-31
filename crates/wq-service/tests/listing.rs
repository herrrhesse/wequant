//! What a list of the user's is read against: the data's stocks, and BaoStock's list of all, of its downloads or asked
//! for (ops/listing.rs). The server is a stand-in on this computer.

mod common;

use std::fs;
use std::net::TcpListener;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::{call, detail, files, folder, stop_jobs, while_closed, write};
use serde_json::{Value, json};
use wq_service::Context;
use wq_service::jobs::Queue;
use wq_source::fake::{Action, Answer, FakeServer, Fault};
use wq_source::{Query, RawCache};

const LIST: &str = "query_stock_basic";

/// WeQuant with nothing in its data root yet, and a server whose market has 600000.SH to 600005.SH (股票1 to 股票6) and
/// 002000.SZ to 002005.SZ.
struct Setup {
    base: PathBuf,
    home: PathBuf,
    server: FakeServer,
    context: Context,
}

impl Setup {
    fn new(test: &str) -> Setup {
        Setup::of(test, FakeServer::answering(wq_data::fake::made_up(12)))
    }

    fn of(test: &str, server: FakeServer) -> Setup {
        let base = folder(test);
        fs::create_dir_all(&base).unwrap();
        let (home, settings) = (base.join("data"), base.join("settings.json"));
        let mut context = Context {
            home: Some(home.clone()),
            jobs: Some(Queue::beside(&settings)),
            settings: Some(settings),
            baostock: Some(server.address()),
            ..Context::default()
        };
        context.fresh.now = || "2026-01-10T01:00:00+00:00".into();
        Setup {
            base,
            home,
            server,
            context,
        }
    }

    fn ask(&self, operation: &str, request: Value) -> Value {
        call(&self.context, operation, &request)
    }

    fn parse(&self, text: &str) -> Value {
        self.ask("pools_parse", json!({"text": text}))
    }

    fn build(&self, stocks: &[&str]) {
        let request = json!({"years": 1, "scope": {"stocks": stocks}});
        assert_eq!(self.ask("data_build", request)["status"], "built");
    }

    fn list(&self) -> PathBuf {
        let found = RawCache::in_data_dir(&self.home).path(&Query::stock_basic());
        assert!(found.is_file());
        found
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        stop_jobs(&self.context);
    }
}

/// (code, name) of the stocks read.
fn stocks(parsed: &Value) -> Vec<(&str, Option<&str>)> {
    let read = parsed["stocks"].as_array().unwrap_or_else(|| panic!("{parsed}"));
    read.iter()
        .map(|stock| (stock["code"].as_str().unwrap(), stock["name"].as_str()))
        .collect()
}

/// The setup reads the user's list before the user has said where the data is to be.
#[test]
fn before_a_build_baostock_s_list_is_asked_for_once_a_day_and_written_nowhere() {
    let mut setup = Setup::new("listing-asked");
    let parsed = setup.parse("600001 股票7 601999");
    assert_eq!(
        stocks(&parsed),
        [("600001.SH", Some("股票2")), ("002000.SZ", Some("股票7"))]
    );
    assert_eq!(parsed["unparsed"][0]["reason"], "not_found");
    assert_eq!((setup.server.count(LIST), setup.server.connections()), (1, 1));
    assert_eq!(files(&setup.base).into_keys().collect::<Vec<_>>(), ["jobs/.lock"]);

    let imported = setup.ask("pools_import", json!({"name": "自选", "text": "股票1"}));
    assert_eq!(
        imported["pool"]["stocks"],
        json!([{"code": "600000.SH", "name": null}]),
        "the data names no stock"
    );
    assert_eq!(setup.server.connections(), 1, "the same day");
    setup.context.fresh.now = || "2026-01-10T16:00:00+00:00".into();
    assert_eq!(stocks(&setup.parse("600000")), [("600000.SH", Some("股票1"))]);
    assert_eq!(setup.server.connections(), 2, "past midnight in Shanghai");
}

#[test]
fn a_stock_outside_the_data_s_scope_is_read_by_the_list_among_the_downloads() {
    let setup = Setup::new("listing-scope");
    setup.build(&["600000.SH"]);
    let connections = setup.server.connections();
    assert_eq!(stocks(&setup.parse("600001")), [("600001.SH", Some("股票2"))]);
    let pool = setup.ask("pools_import", json!({"name": "自选", "text": "600000 600001"}))["pool"].take();
    assert_eq!(pool["missing"], json!(["600001.SH"]), "of the data itself");

    // the downloads may be deleted, or not read: the data has stocks to go by
    fs::write(setup.list(), b"half").unwrap();
    let of_the_data = setup.parse("600000 600001");
    fs::remove_file(setup.list()).unwrap();
    assert_eq!(setup.parse("600000 600001"), of_the_data);
    assert_eq!(stocks(&of_the_data), [("600000.SH", Some("股票1"))]);
    assert_eq!(setup.server.connections(), connections);
}

/// The user builds anew because of them, and the setup reads their list while they are still the ones in use.
#[test]
fn a_list_is_read_whatever_is_wrong_with_the_data_in_use() {
    let setup = Setup::new("listing-damaged");
    setup.build(&["600000.SH"]);
    let connections = setup.server.connections();
    let manifest = setup.home.join("manifest.json");
    let sound = fs::read(&manifest).unwrap();
    let mut newer: Value = serde_json::from_slice(&sound).unwrap();
    newer["format"] = json!(99);
    let damages = [None, Some(b"{".to_vec()), Some(newer.to_string().into_bytes())];
    for (n, damage) in damages.iter().enumerate() {
        match damage {
            None => fs::remove_file(&manifest).unwrap(),
            Some(bytes) => fs::write(&manifest, bytes).unwrap(),
        }
        assert_eq!(
            setup.ask("data_status", json!({}))["detail"][0]["code"],
            "data_root_incomplete"
        );
        assert_eq!(stocks(&setup.parse("600001")), [("600001.SH", Some("股票2"))], "{n}");
        fs::write(&manifest, &sound).unwrap();
    }
    let closed = while_closed(&manifest, || setup.parse("600001"));
    assert_eq!(stocks(&closed), [("600001.SH", Some("股票2"))]);
    assert_eq!(setup.server.connections(), connections, "the downloads have the list");

    fs::remove_file(setup.list()).unwrap();
    fs::remove_file(&manifest).unwrap();
    let imported = setup.ask("pools_import", json!({"name": "自选", "text": "600001"}));
    assert_eq!(imported["pool"]["stocks"], json!([{"code": "600001.SH", "name": null}]));
    assert_eq!(setup.server.connections(), connections + 1);
}

#[test]
fn a_list_is_read_with_python_s_data_in_use_and_nothing_of_it_changes() {
    let setup = Setup::new("listing-of-python");
    let manifest = json!({"version": 3, "schema": 2, "tables": {}});
    write(&setup.home.join("manifest.json"), manifest.to_string().as_bytes());
    write(&setup.home.join("raw/baostock/meta/stock_basic.parquet"), b"PAR1");
    let before = files(&setup.home);
    assert_eq!(
        setup.ask("data_status", json!({}))["detail"][0]["code"],
        "python_data_root"
    );
    assert_eq!(stocks(&setup.parse("600001")), [("600001.SH", Some("股票2"))]);
    assert_eq!((setup.server.connections(), files(&setup.home) == before), (1, true));
}

/// BaoStock's list has funds and indexes too, and a code again where a stock got another name: the last row counts.
#[test]
fn of_baostock_s_list_the_stocks_of_shanghai_and_shenzhen_count_under_their_last_names() {
    let row = |code: &str, name: &str, kind: &str| [code, name, "2001-01-01", "", kind, "1"].map(String::from).to_vec();
    let answer = Answer {
        fields: ["code", "code_name", "ipoDate", "outDate", "type", "status"]
            .map(String::from)
            .into(),
        rows: vec![
            row("sh.600007", "以前的名字", "1"),
            row("sz.000008", "", "1"),
            row("sh.600009", "一只基金", "5"),
            row("bj.430047", "北交所一", "1"),
            row("sh.600007", "现在的名字", "1"),
        ],
        blank_when_empty: false,
    };
    let setup = Setup::of("listing-rows", FakeServer::answering(Box::new(move |_| answer.clone())));
    let parsed = setup.parse("现在的名字 000008 以前的名字 600009 一只基金 430047 北交所一");
    assert_eq!(
        stocks(&parsed),
        [("600007.SH", Some("现在的名字")), ("000008.SZ", None)]
    );
    let unparsed = parsed["unparsed"].as_array().unwrap().iter();
    let unparsed: Vec<_> = unparsed
        .map(|u| (u["item"].as_str().unwrap(), u["reason"].as_str().unwrap()))
        .collect();
    assert_eq!(
        unparsed,
        [
            ("以前的名字", "not_found"),
            ("600009", "not_found"),
            ("一只基金", "not_found"),
            ("430047", "beijing"),
            ("北交所一", "not_found")
        ]
    );
}

/// BaoStock ends one login with the next: a download that runs would be cut off.
#[test]
fn a_list_is_refused_at_once_while_a_job_downloads() {
    let setup = Setup::new("listing-busy");
    setup.server.fault(Fault::new(LIST, Action::Stall));
    let request = json!({"years": 1, "scope": {"stocks": ["600000.SH"]}});
    let job = setup.ask("jobs_start", json!({"kind": "data_build", "request": request}));
    let job = json!({"id": job["id"]});
    waited(|| setup.server.count(LIST) == 1);
    let (began, connections) = (Instant::now(), setup.server.connections());
    let refused = setup.parse("600000");
    assert!(began.elapsed() < Duration::from_secs(5));
    assert_eq!((&refused["name"], detail(&refused).0), (&json!("LOCKED"), "store_busy"));
    assert_eq!(setup.server.connections(), connections);
    assert_eq!(setup.ask("jobs_show", job.clone())["state"], "running");
    setup.ask("jobs_cancel", job.clone());
    waited(|| setup.ask("jobs_show", job.clone())["state"] == "cancelled");
    assert_eq!(
        stocks(&setup.parse("600000")).len(),
        1,
        "asked for once the job is over"
    );
}

#[test]
fn a_list_that_does_not_come_is_refused_with_why_and_asked_for_again_the_next_time() {
    let setup = Setup::new("listing-refused");
    let refused = |context: &Context| {
        let answer = call(context, "pools_parse", &json!({"text": "600000"}));
        assert_eq!(answer["name"], "UNREACHABLE", "{answer}");
        let (code, _, hint) = detail(&answer);
        (code.to_string(), hint.to_string())
    };
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let of = |baostock| Context {
        baostock,
        ..setup.context.clone()
    };
    let code = |context| refused(&context).0;
    assert_eq!(
        code(of(None)),
        "source_missing",
        "a development build asks no real server"
    );
    assert_eq!(code(of(Some(closed.to_string()))), "source_no_connection");
    assert_eq!(setup.server.connections(), 0);
    let says = |message: &str| Action::Error {
        code: "10005001".into(),
        message: message.into(),
    };
    let faults = [
        (Action::Kick, "source_taken_over", "别的程序"),
        (Action::Close, "source_no_answer", "没有回答"),
        (says("服务器忙"), "source_server_error", "服务器忙"),
    ];
    for (asked, (action, kind, words)) in (1..).zip(faults) {
        setup.server.fault(Fault::new(LIST, action.clone()));
        let (code, hint) = refused(&setup.context);
        assert_eq!(code, kind, "{action:?}");
        assert!(hint.contains(words), "{hint}");
        assert_eq!(setup.server.connections(), asked, "one try each: {action:?}");
    }
    assert_eq!(stocks(&setup.parse("600000")).len(), 1);
}

/// Taken for a list, every stock of the user's would be not found.
#[test]
fn an_answer_that_lists_no_stock_is_none() {
    let fields = ["code", "code_name", "ipoDate", "outDate", "type", "status"];
    let index = ["sh.000300", "沪深300", "2005-04-08", "", "2", "1"];
    let stock = ["sh.600000", "股票1", "2001-01-01", "", "1", "1"];
    let mut other = fields;
    other.swap(0, 1);
    for (n, (fields, rows)) in [(fields, vec![]), (fields, vec![index]), (other, vec![stock])]
        .into_iter()
        .enumerate()
    {
        let texts = |row: [&str; 6]| row.map(String::from).to_vec();
        let answer = Answer {
            fields: texts(fields),
            rows: rows.into_iter().map(texts).collect(),
            blank_when_empty: false,
        };
        let server = FakeServer::answering(Box::new(move |_| answer.clone()));
        let refused = Setup::of(&format!("listing-none-{n}"), server).parse("600000");
        assert_eq!(detail(&refused).0, "source_garbled", "{n}: {refused}");
    }
}

fn waited(done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
}
