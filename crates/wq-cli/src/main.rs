//! wq, the development command of the Rust rewrite: `wq op <name>` reads an operation's request as JSON on stdin and
//! writes its result as JSON on stdout, or the ErrorBody of its failure, as `wequant <command> --json` does. The
//! differential tests (tools/diff) run both and compare. `wq validate <dir>` checks an App data directory.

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
    /// Check an App data directory (docs/app-format.md), its current and previous versions: print every problem and
    /// a summary; exit 0 without errors, 1 with errors.
    Validate {
        /// The App data directory.
        dir: PathBuf,
        /// Skip hashing every file (checks the structure and the values only).
        #[arg(long)]
        no_hashes: bool,
        /// Skip checking every grid cell's value and the fields against each other.
        #[arg(long)]
        no_values: bool,
    },
}

fn main() -> ExitCode {
    match Cli::parse().command {
        Command::Op { name, home } => op_main(&name, home),
        Command::Validate {
            dir,
            no_hashes,
            no_values,
        } => {
            let options = wq_store::Options {
                hashes: !no_hashes,
                values: !no_values,
            };
            let report = wq_store::validate_with(&dir, options);
            println!("{report}");
            ExitCode::from(if report.ok() { 0 } else { 1 })
        }
    }
}

fn op_main(name: &str, home: Option<PathBuf>) -> ExitCode {
    let mut request = String::new();
    if let Err(error) = std::io::stdin().read_to_string(&mut request) {
        eprintln!("wq: cannot read stdin: {error}");
        return ExitCode::from(failure::USAGE);
    }
    let (body, exit) = match op::run(name, &request, home) {
        Ok(result) => (result, 0),
        Err(failure) => (failure.body(), failure.exit),
    };
    println!("{body}");
    ExitCode::from(exit)
}
