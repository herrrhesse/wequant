//! Parity with the Python client: the same fake server, set up the same way, serves first baostock 0.9.4 with
//! wequant's adapter (tools/baostock_parity.py) and then the Rust client. Both must read the same rows and errors and
//! send the same requests, byte for byte (logout's timestamp aside).
//!
//! - `python_live`: runs when WQ_SOURCE_PYTHON names a Python with baostock, polars and wequant's dependencies
//!   (the repository is put on PYTHONPATH). With WQ_SOURCE_BLESS=1 it also rewrites the record below.
//! - `python_on_record`: always runs (CI too); compares the Rust client with the record of Python's answers,
//!   tests/fixtures/python_parity.txt (row counts and digests, no rows: the numbers are synthetic anyway).

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{Outcome, python_run};
use wq_source::fake::{Action, FakeServer, Fault, Received};
use wq_source::protocol::msg_type;
use wq_source::query::{HISTORY_FIELDS, INDEX_FIELDS};
use wq_source::{Config, Query, Session};

/// Every query WeQuant sends, every paging case, empty answers, and server-side failures both clients recover from
/// (or give up on) the same way. Transport faults (stalls, closed connections, broken zlib) are left out: there the
/// Python client retries on the same dead socket while the Rust one reconnects, so their requests differ by design.
fn scenario() -> Vec<Query> {
    vec![
        Query::trade_dates("2010-01-01", "2021-03-24"), // three pages; the session is lost on page 2
        Query::stock_basic(),                           // two full pages and an empty third
        Query::StockBasic {
            code: "sh.600000".into(),
            code_name: String::new(),
        }, // its CRC is refused once
        Query::all_stock("2024-03-01"),
        Query::daily_bars("sh.600000", HISTORY_FIELDS, "2023-01-01", "2025-12-31"),
        Query::daily_bars("sh.600000", HISTORY_FIELDS, "2010-01-01", "2021-12-31"), // two compressed pages
        Query::daily_bars("sh.000300", INDEX_FIELDS, "2024-01-01", "2024-12-31"),
        Query::daily_snapshot("2024-03-01"), // more than 2,000 rows in one reply
        Query::daily_snapshot("2026-12-14"), // not published: blank data
        Query::adjust_factor("sh.600000", "1990-12-19", "2026-12-11"), // an error code once
        Query::adjust_factor("sh.688001", "1990-12-19", "2026-12-11"), // no events: {"record": []}
        Query::daily_adjust_factor("2024-03-01"),
        Query::daily_adjust_factor("2024-03-04"), // a compressed error reply, every try
        Query::hs300_stocks("2024-03-01"),
        Query::zz500_stocks("2024-03-01"), // the session is lost once
        Query::hs300_stocks(""),
        Query::trade_dates("2024-01-01", "2024-01-31"), // an error code every try
    ]
}

fn faults() -> Vec<Fault> {
    let error = |code: &str, message: &str| Action::Error {
        code: code.into(),
        message: message.into(),
    };
    vec![
        Fault::new("query_trade_dates", Action::Kick).on_page(2),
        Fault::new("query_stock_basic", Action::RejectCrc).with_field("sh.600000"),
        Fault::new("query_adjust_factor", error("10004011", "无效的证券代码")).with_field("sh.600000"),
        Fault::new(
            "query_daily_adjust_factor",
            Action::ErrorInReplyType {
                code: "10004013".into(),
                message: "超出日期支持范围".into(),
            },
        )
        .with_field("2024-03-04")
        .times(4),
        Fault::new("query_zz500_stocks", Action::Kick),
        Fault::new("query_trade_dates", error("10005001", "系统级别错误"))
            .with_field("2024-01-31")
            .times(4),
    ]
}

fn server() -> FakeServer {
    let server = FakeServer::start();
    for fault in faults() {
        server.fault(fault);
    }
    server
}

fn rust_run() -> (Vec<Outcome>, Vec<Received>) {
    let server = server();
    let config = Config {
        truce: Duration::ZERO, // Python logs in again however often another login takes the session over
        ..server.config()
    };
    let mut session = Session::open(config).unwrap();
    let outcomes = scenario()
        .iter()
        .map(|query| Outcome::of(session.query(query)))
        .collect();
    session.logout().unwrap();
    (outcomes, server.requests())
}

/// The requests as (connection, bytes), logout's timestamp and CRC blanked.
fn normalized(requests: &[Received]) -> Vec<(usize, Vec<u8>)> {
    requests
        .iter()
        .map(|r| {
            let bytes = if r.msg_type == msg_type::LOGOUT_REQUEST {
                b"logout".to_vec()
            } else {
                r.bytes.clone()
            };
            (r.connection, bytes)
        })
        .collect()
}

/// FNV-1a, 64 bits: enough to notice a change.
fn digest(parts: &[&[u8]]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for byte in part.iter().chain(&[0x1e]) {
            hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{hash:016x}")
}

/// The record: one line for the requests, one per query.
fn summary(outcomes: &[Outcome], requests: &[Received]) -> String {
    let mut lines = vec![
        "# The Python client's answers to the parity scenario of tests/python_parity.rs (tools/baostock_parity.py"
            .into(),
        "# against the fake server). Rewrite: WQ_SOURCE_PYTHON=<python> WQ_SOURCE_BLESS=1 cargo test -p wq-source \\"
            .into(),
        "#   --test python_parity".into(),
    ];
    let sent = normalized(requests);
    let flat: Vec<Vec<u8>> = sent
        .iter()
        .map(|(c, b)| [c.to_string().into_bytes(), b.clone()].concat())
        .collect();
    let refs: Vec<&[u8]> = flat.iter().map(Vec::as_slice).collect();
    lines.push(format!("requests {} {}", sent.len(), digest(&refs)));
    for (n, (query, outcome)) in scenario().iter().zip(outcomes).enumerate() {
        let what = match outcome {
            Outcome::Rows(table) => {
                let fields = table.fields.join("\x1f");
                let rows: Vec<String> = table.rows.iter().map(|r| r.join("\x1f")).collect();
                let mut parts: Vec<&[u8]> = vec![fields.as_bytes()];
                parts.extend(rows.iter().map(|r| r.as_bytes()));
                format!("rows {} fields {} {}", table.len(), table.fields.len(), digest(&parts))
            }
            Outcome::Failed { code, text } => format!("error {code} {}", digest(&[text.as_bytes()])),
        };
        lines.push(format!("{} {}: {what}", n + 1, query.label()));
    }
    lines.join("\n") + "\n"
}

fn record_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("python_parity.txt")
}

#[test]
fn python_on_record() {
    let (outcomes, requests) = rust_run();
    assert_eq!(outcomes.len(), scenario().len());
    let record = fs::read_to_string(record_path()).expect("tests/fixtures/python_parity.txt; see python_live");
    let ours = summary(&outcomes, &requests);
    assert_eq!(ours.replace("\r\n", "\n"), record.replace("\r\n", "\n"));
}

#[test]
fn python_live() {
    let Ok(python) = std::env::var("WQ_SOURCE_PYTHON") else {
        eprintln!("python_live skipped: WQ_SOURCE_PYTHON is not set");
        return;
    };
    let server = server();
    let theirs = python_run(&python, &server, &scenario());
    let their_requests = server.requests();
    let (ours, our_requests) = rust_run();
    for (n, (a, b)) in theirs.iter().zip(&ours).enumerate() {
        assert_eq!(a, b, "query {} ({}) differs", n + 1, scenario()[n].label());
    }
    assert_eq!(theirs.len(), ours.len());
    let (a, b) = (normalized(&their_requests), normalized(&our_requests));
    for (n, (x, y)) in a.iter().zip(&b).enumerate() {
        assert_eq!(
            x,
            y,
            "request {n} differs:\npython {:?}\nrust   {:?}",
            String::from_utf8_lossy(&x.1),
            String::from_utf8_lossy(&y.1)
        );
    }
    assert_eq!(a.len(), b.len());
    let record = summary(&theirs, &their_requests);
    if std::env::var("WQ_SOURCE_BLESS").is_ok_and(|v| v == "1") {
        fs::create_dir_all(record_path().parent().unwrap()).unwrap();
        fs::write(record_path(), &record).unwrap();
    }
    assert_eq!(
        fs::read_to_string(record_path()).unwrap_or_default(),
        record,
        "the record is out of date"
    );
}
