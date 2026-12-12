//! Replays recordings of BaoStock's real replies, made by `cargo run -p wq-source --example record`, when
//! WQ_BAOSTOCK_REPLAY_DIR points at their directory; skipped otherwise. The recordings hold real market data, so they
//! stay outside the repository (decision D20).
//!
//! `a_recording_of_the_fake_server_replays` runs the same checks on a recording of the fake server, so the record and
//! replay path is exercised everywhere.
//!
//! For every recording: its replies must parse into a table with the fields the query should have (or into the error
//! the recording noted); the Rust client must read the same table through a server that replays them; and with
//! WQ_SOURCE_PYTHON set, the Python client must read the same as the Rust one.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{Outcome, python_run};
use wq_source::fake::FakeServer;
use wq_source::record::{plan, record};
use wq_source::{Error, Query, RawEntry, Session};

/// The `.bsr` files under `dir`, in name order.
fn recordings(dir: &Path) -> Vec<(PathBuf, RawEntry)> {
    let mut files = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for item in fs::read_dir(&d).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "bsr") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
        .into_iter()
        .map(|path| {
            let entry =
                RawEntry::from_bytes(&fs::read(&path).unwrap()).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            (path, entry)
        })
        .collect()
}

/// The fields a query's answer should have.
fn expected_fields(query: &Query) -> Vec<String> {
    let names = match query {
        Query::TradeDates { .. } => "calendar_date,is_trading_day",
        Query::StockBasic { .. } => "code,code_name,ipoDate,outDate,type,status",
        Query::AllStock { .. } => "code,tradeStatus,code_name",
        Query::HistoryKDataPlus { fields, .. } => fields,
        Query::DailyHistoryKAStock { .. } => {
            "date,code,open,high,low,close,preclose,volume,amount,adjustflag,turn,tradestatus,pctChg,peTTM,pbMRQ,psTTM,\
pcfNcfTTM,isST"
        }
        Query::AdjustFactor { .. } | Query::DailyAdjustFactor { .. } => {
            "code,dividOperateDate,foreAdjustFactor,backAdjustFactor,adjustFactor"
        }
        Query::Hs300Stocks { .. } | Query::Zz500Stocks { .. } => "updateDate,code,code_name",
    };
    names.split(',').map(str::to_string).collect()
}

#[test]
fn recorded_replies() {
    let Ok(dir) = std::env::var("WQ_BAOSTOCK_REPLAY_DIR") else {
        eprintln!("recorded_replies skipped: WQ_BAOSTOCK_REPLAY_DIR is not set");
        return;
    };
    check(Path::new(&dir));
}

/// The whole path once without BaoStock: record the fake server, then check the recording as a real one.
#[test]
fn a_recording_of_the_fake_server_replays() {
    let dir = std::env::temp_dir().join(format!("wq-source-recording-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let server = FakeServer::start();
    let done = record(&server.config(), &dir, "2024-03-01").unwrap();
    assert_eq!(done.files.len(), plan("2024-03-01").len() + 2);
    assert!(
        done.lines.iter().all(|line| line.contains("rows in")),
        "{:?}",
        done.lines
    );
    // Every reply, then login and logout, then the probes' query, login, query and logout.
    let replies: u64 = done
        .lines
        .iter()
        .map(|line| {
            line.rsplit(" in ")
                .next()
                .unwrap()
                .split(' ')
                .next()
                .unwrap()
                .parse::<u64>()
                .unwrap()
        })
        .sum();
    assert_eq!(done.requests, replies + 2 + 4);
    assert_eq!(check(&dir), plan("2024-03-01").len());
    let _ = fs::remove_dir_all(&dir);
}

/// Checks every recording under `dir`; how many were replayed.
fn check(dir: &Path) -> usize {
    let all = recordings(dir);
    assert!(!all.is_empty(), "no .bsr files under {}", dir.display());

    // Each recording read on its own.
    let mut served = Vec::new();
    for (path, entry) in &all {
        let query = entry.query().unwrap();
        let parsed = entry.table();
        let name = path.display();
        if entry.outcome == "ok" {
            let table = parsed.unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(table.fields, expected_fields(&query), "{name}");
            assert!(
                table.rows.iter().all(|row| row.len() == table.fields.len()),
                "{name}: ragged rows"
            );
            served.push(entry.clone());
        } else if let Some(probe) = entry.outcome.strip_prefix("probe: ") {
            // A reply to a request the client never makes on its own: it must still be a well-formed reply.
            assert!(!matches!(parsed, Err(Error::Protocol(_))), "{name}: {parsed:?}");
            match parsed {
                Ok(table) => eprintln!("{name}: {probe} -> {} rows", table.len()),
                Err(error) => eprintln!("{name}: {probe} -> {error}"),
            }
        } else {
            let error = parsed.expect_err(&format!("{name}: recorded as {} but reads as rows", entry.outcome));
            assert_eq!(error.to_string(), entry.outcome, "{name}");
            served.push(entry.clone());
        }
    }

    // The same replies through the Rust client, and through the Python one.
    let queries: Vec<Query> = served.iter().map(|e| e.query().unwrap()).collect();
    let expected: Vec<Outcome> = served.iter().map(|e| Outcome::of(e.table())).collect();
    let server = FakeServer::replay(served);
    let mut session = Session::open(server.config()).unwrap();
    for (query, want) in queries.iter().zip(&expected) {
        assert_eq!(&Outcome::of(session.query(query)), want, "{}", query.label());
    }
    drop(session);
    if let Ok(python) = std::env::var("WQ_SOURCE_PYTHON") {
        let theirs = python_run(&python, &server, &queries);
        for ((query, want), got) in queries.iter().zip(&expected).zip(&theirs) {
            assert_eq!(got, want, "python: {}", query.label());
        }
    }
    queries.len()
}
