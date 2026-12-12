//! The validator from cargo, as `wq validate <data-dir>` does, with the time it took: check a data directory against
//! docs/app-format.md.
//!
//! cargo run -p wq-store --release --example validate -- <data-dir> [--no-hashes] [--no-values]
//! Prints every problem and a summary; exit code 0 without errors, 1 with errors, 2 on a usage error.

use std::process::ExitCode;
use std::time::Instant;

use wq_store::{Options, validate_with};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(root) = args.iter().find(|a| !a.starts_with("--")) else {
        eprintln!("usage: validate <data-dir> [--no-hashes] [--no-values]");
        return ExitCode::from(2);
    };
    let options = Options {
        hashes: !args.iter().any(|a| a == "--no-hashes"),
        values: !args.iter().any(|a| a == "--no-values"),
    };
    let began = Instant::now();
    let report = validate_with(root, options);
    println!("{report}");
    println!("{:.2} s", began.elapsed().as_secs_f64());
    if report.ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
