//! What no test may do, nor any process it starts: reach a server outside this computer (src/guard.rs). These run with
//! the feature real-server too (ci.yml), which alone opens nothing.

use std::process::Command;
use std::time::Duration;

use wq_source::fake::FakeServer;
use wq_source::{Config, Connection, Error, Pause, Session};

const CHILD: &str = "WQ_GUARD_CHILD";

/// Addresses that are nobody's (reserved for documentation) or no plain number of this computer.
const OUTSIDE: [&str; 7] = [
    "192.0.2.1:10030",
    "[2001:db8::1]:10030",
    "0.0.0.0:10030",
    "[::ffff:127.0.0.1]:10030",
    "localhost:10030",
    "nowhere.invalid:10030",
    "127.0.0.1.nowhere.invalid:10030",
];

fn refused(address: &str) -> Error {
    Error::Refused {
        address: address.into(),
    }
}

/// The harmless addresses first: were the guard gone, the test would stop there and never ask for BaoStock.
fn nothing_outside_is_reached() {
    for address in OUTSIDE {
        let found = Connection::open(address, Duration::from_secs(2), &Pause::default()).map(|_| ());
        assert_eq!(found, Err(refused(address)));
        let config = Config {
            server: Some(address.into()),
            timeout: Duration::from_secs(2),
            ..Config::default()
        };
        assert_eq!(Session::open(config).map(|_| ()), Err(refused(address)));
    }
    let found = Session::open(Config::default()).map(|_| ());
    assert_eq!(found, Err(refused("public-api.baostock.com:10030")));
}

#[test]
fn a_test_reaches_nothing_outside_this_computer() {
    nothing_outside_is_reached();
}

/// This test again, in a process of its own whose environment asks for the real server every way it might.
#[test]
fn a_process_a_test_starts_reaches_nothing_either() {
    if std::env::var_os(CHILD).is_some() {
        return nothing_outside_is_reached();
    }
    let me = std::env::current_exe().unwrap();
    let asking = [
        "WQ_REAL_SERVER",
        "REAL_SERVER",
        "CARGO_FEATURE_REAL_SERVER",
        "WQ_BAOSTOCK",
        "BAOSTOCK",
    ];
    let run = Command::new(me)
        .args(["--exact", "a_process_a_test_starts_reaches_nothing_either"])
        .env(CHILD, "1")
        .envs(asking.map(|name| (name, "1")))
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&run.stdout);
    assert!(run.status.success() && said.contains("1 passed"), "{said}");
}

#[test]
fn a_stand_in_on_this_computer_is_reached() {
    let server = FakeServer::start();
    assert!(Session::open(server.config()).is_ok());
    assert_eq!(server.count("login"), 1);
}
