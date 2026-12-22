//! wq, the development command of the Rust rewrite: `wq op <name>` reads an operation's request as JSON on stdin and
//! writes its result as JSON on stdout, or the ErrorBody of its failure, as `wequant <command> --json` does. The
//! differential tests (tools/diff) run both and compare. `wq ops` lists the operations with whether each is ported,
//! for the frontend's end-to-end tests. `wq validate <dir>` checks an App data directory, `wq rederive
//! <dir>` recomputes its derived fields as a new version.

mod op;

use std::io::{Read, Write};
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
    /// Run one operation: its request as a JSON object on stdin, its result (or ErrorBody) as JSON on stdout: the
    /// bytes `POST /api/<name>` sends, with no newline added.
    Op {
        /// The operation's name, as in the schema snapshot (e.g. data_status).
        name: String,
        /// Data root (default: $WEQUANT_HOME, else ~/WeQuant, the App's default).
        #[arg(long)]
        home: Option<PathBuf>,
        /// The App's settings file, where setup_save and data_use_home remember the setup and the data root; without
        /// one they fail, and setup_status finds nothing saved.
        #[arg(long)]
        settings: Option<PathBuf>,
        /// A folder of the App's own (program, settings, cache, log), refused as a data root with what is inside it;
        /// may be given more than once.
        #[arg(long, value_parser = absolute)]
        protected: Vec<PathBuf>,
    },
    /// List every operation of the contract, the App's own included, by name: a JSON array of {"name", "ported"} on
    /// stdout, ported when the Rust version computes it.
    Ops,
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
        Command::Op {
            name,
            home,
            settings,
            protected,
        } => op_main(&name, op::context(home, settings, protected)),
        Command::Ops => {
            let rows = wq_service::operations::listed()
                .into_iter()
                .map(|(name, ported)| serde_json::json!({ "name": name, "ported": ported }));
            println!("{}", serde_json::Value::from_iter(rows));
            ExitCode::SUCCESS
        }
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

/// A folder as the operations compare folders: absolute, ~ expanded, . and .. resolved.
fn absolute(text: &str) -> Result<PathBuf, String> {
    wq_service::folders::normalized(Path::new(text)).map_err(|error| error.to_string())
}

fn op_main(name: &str, context: wq_service::Context) -> ExitCode {
    let mut request = Vec::new();
    if let Err(error) = std::io::stdin().read_to_end(&mut request) {
        eprintln!("wq: cannot read stdin: {error}");
        return ExitCode::from(wq_service::Exit::Usage.code());
    }
    // The answer's text as wq-service wrote it, nothing added: the bytes the Python version's HTTP layer sends.
    let (text, exit) = op::run(name, &request, &context);
    let mut stdout = std::io::stdout().lock();
    if let Err(error) = stdout.write_all(text.as_bytes()).and_then(|()| stdout.flush()) {
        eprintln!("wq: cannot write the answer: {error}");
        return ExitCode::from(wq_service::Exit::Internal.code());
    }
    ExitCode::from(exit.code())
}
