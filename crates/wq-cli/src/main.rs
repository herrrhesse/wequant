//! wq, the development command of the Rust rewrite: `wq op <name>` reads an operation's request as JSON on stdin and
//! writes its result as JSON on stdout, or the ErrorBody of its failure, as `wequant <command> --json` does. The
//! differential tests (tools/diff) run both and compare. `wq validate <dir>` checks an App data directory, `wq rederive
//! <dir>` recomputes its derived fields as a new version.

mod op;

use std::io::Read;
use std::path::{Path, PathBuf};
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
        /// Data root (default: $WEQUANT_HOME, else ~/WeQuant, the App's default).
        #[arg(long)]
        home: Option<PathBuf>,
    },
    /// Check an App data directory (docs/app-format.md), every version its roles keep (current, previous, candidate,
    /// reliable): print every problem and a summary; exit 0 without errors, 1 with errors.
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
    /// Recompute the current version's derived fields (day statuses, listing days, delisting periods, price limits,
    /// delisting kinds) from its own data, the rules and the overrides file as it is now, as a new version (reason
    /// rederive): print its id, its parent's and how many codes' delisting changed.
    Rederive {
        /// The App data directory.
        dir: PathBuf,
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
        Command::Rederive { dir } => match rederive(&dir) {
            Ok(done) => {
                println!("{done}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("wq rederive: {error}");
                ExitCode::from(1)
            }
        },
    }
}

/// {"version", "parent", "delistings_changed"} of the rederive committed.
fn rederive(dir: &Path) -> wq_data::merge::Result<serde_json::Value> {
    let store = wq_store::Store::open(dir)?;
    let plan = wq_data::merge::rederive(&store)?;
    let (parent, changed) = (plan.base(), plan.delistings_changed(&store)?);
    drop(store);
    let version = wq_data::merge::commit(dir, plan, None)?;
    Ok(serde_json::json!({ "version": version, "parent": parent, "delistings_changed": changed }))
}

fn op_main(name: &str, home: Option<PathBuf>) -> ExitCode {
    let mut request = Vec::new();
    if let Err(error) = std::io::stdin().read_to_end(&mut request) {
        eprintln!("wq: cannot read stdin: {error}");
        return ExitCode::from(wq_service::Exit::Usage.code());
    }
    let answer = op::run(name, &request, &op::context(home));
    let exit = op::exit_of(&answer);
    println!("{}", answer.unwrap_or_else(|failure| failure));
    ExitCode::from(exit)
}
