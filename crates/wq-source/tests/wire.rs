//! What the client asks and reads over a whole session with the fake server, held to a record of it
//! (tests/fixtures/wire.txt: row counts and digests, no rows). The requests must stay as they are, byte for byte
//! (logout's timestamp aside): BaoStock's server answers these. WQ_SOURCE_BLESS=1 writes the record anew.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::Outcome;
use wq_source::fake::{Action, FakeServer, Fault, Received};
use wq_source::protocol::msg_type;
use wq_source::query::{HISTORY_FIELDS, INDEX_FIELDS};
use wq_source::{Config, Query, Session};

/// Every query WeQuant sends, every paging case, empty answers, and server-side failures the client recovers from or
/// gives up on. Transport faults (stalls, closed connections, broken zlib) are fake_server.rs' matter.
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
        truce: Duration::ZERO, // it logs in again however often another login takes the session over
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
        "# The session of tests/wire.rs. Rewrite: WQ_SOURCE_BLESS=1 cargo test -p wq-source --test wire".to_string(),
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
        .join("wire.txt")
}

#[test]
fn the_client_asks_and_reads_as_on_record() {
    let (outcomes, requests) = rust_run();
    assert_eq!(outcomes.len(), scenario().len());
    let ours = summary(&outcomes, &requests);
    if std::env::var_os("WQ_SOURCE_BLESS").is_some() {
        fs::write(record_path(), &ours).unwrap();
    }
    let record = fs::read_to_string(record_path()).unwrap();
    assert_eq!(ours, record.replace("\r\n", "\n"));
}
