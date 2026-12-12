//! wq, the development command of the Rust rewrite: `wq op <name>` reads an operation's request as JSON on stdin and
//! writes its result as JSON on stdout, or the ErrorBody of its failure, as `wequant <command> --json` does. The
//! differential tests (tools/diff) run both and compare.

mod failure;
mod op;

use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "wq",
    version,
    about = "WeQuant's Rust version, for development: one operation per call."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run one operation: its request as a JSON object on stdin, its result (or ErrorBody) as JSON on stdout.
    Op {
        /// The operation's name, as in the schema snapshot (e.g. data_status).
        name: String,
        /// Data root (default: $WEQUANT_HOME, else ~/.wequant).
        #[arg(long)]
        home: Option<PathBuf>,
    },
}

fn main() -> ExitCode {
    let Command::Op { name, home } = Cli::parse().command;
    let mut request = String::new();
    if let Err(error) = std::io::stdin().read_to_string(&mut request) {
        eprintln!("wq: cannot read stdin: {error}");
        return ExitCode::from(failure::USAGE);
    }
    let (body, exit) = match op::run(&name, &request, home) {
        Ok(result) => (result, 0),
        Err(failure) => (failure.body(), failure.exit),
    };
    println!("{body}");
    ExitCode::from(exit)
}
