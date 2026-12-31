//! Recording a server's replies for the replay test: the queries WeQuant sends, one try each, every reply kept as
//! received (errors too), plus two probes the client never makes on its own. `examples/record.rs` runs it against
//! BaoStock; the tests run it against the fake server.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::cache::{RawEntry, write_atomic};
use crate::client::Session;
use crate::config::Config;
use crate::connection::Connection;
use crate::error::Result;
use crate::protocol::{SPLIT, encode_request, msg_type};
use crate::query::{HISTORY_FIELDS, INDEX_FIELDS, Query};

/// What a recording asks, for a published trading day `day` (`YYYY-MM-DD`): every query WeQuant sends, the paged
/// ones with more than one page, and a code that does not exist.
pub fn plan(day: &str) -> Vec<Query> {
    let years_before = |n: i32| {
        let year: i32 = day.get(..4).and_then(|y| y.parse().ok()).unwrap_or(2026);
        format!("{}{}", year - n, day.get(4..).unwrap_or("-01-01"))
    };
    vec![
        Query::trade_dates("2015-01-01", day),
        Query::stock_basic(),
        Query::all_stock(day),
        Query::daily_bars("sh.600000", HISTORY_FIELDS, &years_before(3), day),
        Query::daily_bars("sh.600000", HISTORY_FIELDS, "2010-01-01", day),
        Query::daily_bars("sh.000300", INDEX_FIELDS, &years_before(1), day),
        Query::daily_snapshot(day),
        Query::adjust_factor("sh.600000", "1990-12-19", day),
        Query::daily_adjust_factor(day),
        Query::hs300_stocks(day),
        Query::zz500_stocks(day),
        Query::adjust_factor("sh.999999", "1990-12-19", day),
    ]
}

/// What a recording did.
#[derive(Debug, Clone, Default)]
pub struct Recorded {
    /// Requests sent, logins and logouts included.
    pub requests: u64,
    pub files: Vec<PathBuf>,
    /// One line per query: its label and what came back.
    pub lines: Vec<String>,
    pub seconds: f64,
}

/// Records [`plan`]`(day)` into `dir` (one `.bsr` file per query, named by its position), then the probes: on a fresh
/// connection, a query before any login (`90_probe_no_login.bsr`), then after a login a query with a wrong CRC32
/// (`91_probe_bad_crc.bsr`). The session logs in once; nothing is retried.
pub fn record(config: &Config, dir: &Path, day: &str) -> Result<Recorded> {
    let started = Instant::now();
    let config = Config {
        waits: Vec::new(),
        ..config.clone()
    };
    let mut done = Recorded::default();
    let mut session = Session::open(config.clone())?;
    for (n, query) in plan(day).iter().enumerate() {
        let attempt = session.attempt(query);
        let (outcome, line) = match &attempt.result {
            Ok(table) => (
                "ok".to_string(),
                format!("{} rows in {} replies", table.len(), attempt.frames.len()),
            ),
            Err(error) => (error.to_string(), error.to_string()),
        };
        done.lines.push(format!("{} {}: {line}", n + 1, query.label()));
        let name = format!("{:02}_{}", n + 1, query.method());
        done.files.push(save(dir, &name, query, attempt.frames, &outcome)?);
    }
    done.requests = session.stats().requests + 1;
    session.logout()?;

    let probe = Query::trade_dates(day, day);
    let join = |parts: &[&str]| parts.join(&SPLIT.to_string());
    let request = encode_request(msg_type::TRADE_DATES_REQUEST, &probe.body(&config.user_id, 1));
    let timeout = config.timeout.max(Duration::from_secs(1));
    let mut raw = Connection::open(&config.address()?, timeout, &config.pause)?;
    let reply = raw.exchange(&request)?;
    done.files
        .push(save(dir, "90_probe_no_login", &probe, vec![reply], "probe: no login")?);
    let login = join(&["login", &config.user_id, &config.password, "0"]);
    raw.exchange(&encode_request(msg_type::LOGIN_REQUEST, &login))?;
    let mut wrong = request;
    let digit = wrong.len() - 2;
    wrong[digit] = if wrong[digit] == b'1' { b'2' } else { b'1' };
    let reply = raw.exchange(&wrong)?;
    done.files
        .push(save(dir, "91_probe_bad_crc", &probe, vec![reply], "probe: bad crc")?);
    let logout = join(&["logout", &config.user_id, "20000101000000"]);
    let _ = raw.exchange(&encode_request(msg_type::LOGOUT_REQUEST, &logout));
    done.requests += 4;
    done.seconds = started.elapsed().as_secs_f64();
    Ok(done)
}

fn save(dir: &Path, name: &str, query: &Query, frames: Vec<Vec<u8>>, outcome: &str) -> Result<PathBuf> {
    let path = dir.join(format!("{name}.bsr"));
    write_atomic(dir, &path, &RawEntry::new(query, frames, outcome).to_bytes())?;
    Ok(path)
}
