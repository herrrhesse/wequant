//! wq_service::call_body from the command line, for tools/diff/service_types.py; `wq op` (crates/wq-cli) prints the
//! same, but has no job queue: `call <operation> [--home DIR]` reads the request body on stdin and prints the answer's
//! JSON on stdout, exiting with its exit code.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use wq_service::jobs::Queue;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(name), home) = (
        args.first(),
        args.iter().position(|a| a == "--home").and_then(|i| args.get(i + 1)),
    ) else {
        eprintln!("usage: call <operation> [--home DIR] < body");
        return ExitCode::from(2);
    };
    let mut body = Vec::new();
    std::io::stdin().read_to_end(&mut body).expect("stdin reads");
    let home = home.map(PathBuf::from);
    let context = wq_service::Context {
        jobs: home.as_deref().map(|home| Queue::beside(&home.join("settings.json"))),
        home,
        ..wq_service::Context::default()
    };
    let (json, exit) = wq_service::call_body(&context, name, &body);
    std::io::stdout().write_all(json.as_bytes()).expect("stdout writes");
    ExitCode::from(exit.code())
}
