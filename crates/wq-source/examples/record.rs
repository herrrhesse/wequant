//! Records BaoStock's real replies for the replay test (tests/replay.rs).
//!
//! It is refused (src/guard.rs): only the released desktop app may connect to BaoStock. BaoStock allows one session per
//! account at a time, so a login ends any other session, a running data update included. A recording needs the user's
//! permission, a time when nothing else uses BaoStock, and then the permit taken here.
//!
//! ```text
//! cargo run -p wq-source --example record -- <directory outside any git checkout> <trading day YYYY-MM-DD> --yes
//! ```
//!
//! About 30 requests over 2 connections (`wq_source::record::record`): one session for the queries WeQuant sends,
//! with their pages, then two probes on a fresh connection. Each answer is written as a `.bsr` file (the raw cache
//! format). The day should be a published trading day: its whole-market snapshot, adjustment events and index
//! members are recorded. Then:
//!
//! ```text
//! WQ_BAOSTOCK_REPLAY_DIR=<directory> cargo test -p wq-source --test replay
//! ```

use std::path::{Path, PathBuf};

use wq_source::Config;
use wq_source::record::{plan, record};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [dir, day, yes] = args.as_slice() else {
        fail("usage: record <directory outside any git checkout> <trading day YYYY-MM-DD> --yes");
    };
    if yes != "--yes" {
        fail("pass --yes: recording logs in to BaoStock and ends any other session of the account");
    }
    if !wq_source::query::is_date(day) {
        fail("the day must be YYYY-MM-DD");
    }
    let dir = outside_checkouts(Path::new(dir));
    let config = Config::default();
    println!(
        "recording {} queries and 2 probes from {}",
        plan(day).len(),
        config.address().unwrap()
    );
    match record(&config, &dir, day) {
        Ok(done) => {
            for line in &done.lines {
                println!("{line}");
            }
            println!(
                "{} requests in {:.1} s; written to {}",
                done.requests,
                done.seconds,
                dir.display()
            );
        }
        Err(error) => fail(&format!("recording stopped: {error}")),
    }
}

/// The directory, created; refused if it lies inside a git checkout (real market data stays out of the repository,
/// decision D20).
fn outside_checkouts(dir: &Path) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap_or_else(|e| fail(&format!("{}: {e}", dir.display())));
    let dir = dir.canonicalize().unwrap();
    if let Some(checkout) = dir.ancestors().find(|a| a.join(".git").exists()) {
        fail(&format!(
            "{} is inside the git checkout {}; recordings hold real market data",
            dir.display(),
            checkout.display()
        ));
    }
    dir
}

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(2)
}
