//! wq, the development command of the Rust rewrite: `wq op <name>` reads an operation's request as JSON on stdin and
//! writes its result as JSON on stdout, or the ErrorBody of its failure, as `wequant <command> --json` does. The
//! differential tests (tools/diff) run both and compare.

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
    let mut request = Vec::new();
    if let Err(error) = std::io::stdin().read_to_end(&mut request) {
        eprintln!("wq: cannot read stdin: {error}");
        return ExitCode::from(wq_service::Exit::Usage.code());
    }
    let answer = op::run(&name, &request, home);
    let exit = op::exit_of(&answer);
    println!("{}", answer.unwrap_or_else(|failure| failure));
    ExitCode::from(exit)
}
