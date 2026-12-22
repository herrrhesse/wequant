//! wq_service::call_body from the command line, for tools/diff/service_types.py; `wq op` (crates/wq-cli) prints the same:
//! `call <operation> [--home DIR]` reads the request body on stdin and prints the answer's JSON on stdout, exiting
//! with its exit code.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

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
    let context = wq_service::Context {
        home: home.map(PathBuf::from),
        ..wq_service::Context::default()
    };
    let (json, exit) = wq_service::call_body(&context, name, &body);
    std::io::stdout().write_all(json.as_bytes()).expect("stdout writes");
    ExitCode::from(exit.code())
}
