//! wq, the development command of the Rust rewrite: `wq op <name>` reads an operation's request as JSON on stdin and
//! writes its result as JSON on stdout, or the ErrorBody of its failure. `wq ops`
//! lists the operations with whether each is ported, for the frontend's end-to-end tests, `wq serve-stdin` answers
//! requests as long as stdin is open, with the background jobs the App runs, `wq source-check` says whether this build
//! can reach BaoStock, and `wq fake-baostock <dir>` stands in for it. `wq demo <dir>` makes a data directory of made-up
//! stocks to try WeQuant on. `wq validate <dir>` checks an App data directory, `wq rederive <dir>` recomputes its
//! derived fields as a new version.

mod demo;
mod op;
mod serve;

use std::io::{Read, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::error::ErrorKind;
use clap::{Args, CommandFactory, Parser, Subcommand};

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
        #[command(flatten)]
        app: App,
    },
    /// Answer operations until stdin ends, as the App's window does, with background jobs: a line {"id", "name",
    /// "body"} each, answered by a line {"id", "exit", "body"} in the order they finish. The jobs' records are beside
    /// the settings file; without one there are no jobs.
    ServeStdin {
        #[command(flatten)]
        app: App,
    },
    /// Say whether this program could connect to BaoStock's servers, connecting to none: {"real_server": false}.
    SourceCheck,
    /// Stand in for BaoStock until stdin ends, for the end-to-end tests: print the address to give --baostock, then
    /// answer with a made-up market: one that goes on after an App data directory's last day, for its updates, or
    /// without a directory one with a past, for a first build.
    FakeBaostock {
        /// The App data directory the market goes on from.
        dir: Option<PathBuf>,
        /// How many days it trades on after the directory's last one, right after it; none after those.
        #[arg(long, default_value_t = 2, requires = "dir")]
        days: usize,
        /// Without a directory: how many stocks there are. Every weekday is a trading day.
        #[arg(long, default_value_t = 40, conflicts_with = "dir")]
        #[arg(value_parser = clap::value_parser!(u16).range(3..=6000))]
        stocks: u16,
        /// Without a directory: the last day it has rows of (YYYY-MM-DD); a build needs one of the last five trading
        /// days. The same market without --until has the days after it, for an update.
        #[arg(long, conflicts_with = "dir", value_parser = day)]
        until: Option<i32>,
        /// Without a directory: prices rise and fall for weeks, each stock's in its own time, so that a strategy's
        /// picks change.
        #[arg(long, conflicts_with = "dir")]
        lively: bool,
        /// Every login is answered with this error code of BaoStock's, e.g. 10001011: the address is blocked.
        #[arg(long)]
        refuse: Option<String>,
        /// With --refuse: every request from this one on (counted from 1, logins too) in place of every login.
        #[arg(long, requires = "refuse")]
        from: Option<usize>,
        /// One request in so many goes wrong, the same ones each time: broken off, half answered, not answered, garbled,
        /// without rows.
        #[arg(long, value_parser = clap::value_parser!(u64).range(2..))]
        unruly: Option<u64>,
    },
    /// Make an App data directory of the demo market, sixty made-up stocks over the three years to 2025, with two
    /// strategies saved: print {"version", "first", "last", "days", "stocks"}. The same data every time.
    Demo {
        /// The directory, which must not be there yet.
        dir: PathBuf,
        /// The stocks it has data of.
        #[arg(long, value_enum, default_value_t = demo::Scope::All)]
        scope: demo::Scope,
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

/// What the App knows of itself and passes to its operations.
#[derive(Args)]
struct App {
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
    /// A server on this computer to ask instead of BaoStock's (127.0.0.1:port; wq fake-baostock).
    #[arg(long, value_parser = on_this_computer)]
    baostock: Option<SocketAddr>,
    /// A file with the time it is (2026-01-05T11:00:00+00:00), going on from when the file was written: a test writes
    /// it anew to move the time, whether wq is running or not. Without one, the time is the computer's.
    #[arg(long)]
    clock: Option<PathBuf>,
}

impl App {
    fn context(self) -> wq_service::Context {
        if let Some(file) = &self.clock {
            follow(file).unwrap_or_else(|why| Cli::command().error(ErrorKind::ValueValidation, why).exit());
        }
        wq_service::Context {
            baostock: self.baostock.map(|address| address.to_string()),
            ..op::context(self.home, self.settings, self.protected)
        }
    }
}

/// Has the whole program take its time from the file, the downloads' included.
fn follow(clock: &Path) -> Result<(), String> {
    wq_store::test_clock::follow(clock)?;
    wq_source::follow(wq_store::date::now_seconds);
    Ok(())
}

fn main() -> ExitCode {
    wq_service::memory::keep_little();
    match Cli::parse().command {
        Command::Op { name, app } => op_main(&name, app.context()),
        Command::ServeStdin { app } => match serve::serve(std::io::stdin().lock(), std::io::stdout(), app.context()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("wq serve-stdin: {error}");
                ExitCode::from(wq_service::Exit::Usage.code())
            }
        },
        Command::SourceCheck => {
            println!(
                "{}",
                serde_json::json!({ "real_server": wq_source::reaches_baostock() })
            );
            ExitCode::SUCCESS
        }
        Command::FakeBaostock {
            dir,
            days,
            stocks,
            until,
            lively,
            refuse,
            from,
            unruly,
        } => match fake_baostock(
            dir.as_deref(),
            days,
            (stocks.into(), until, lively),
            (refuse, from, unruly),
        ) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("wq fake-baostock: {error}");
                ExitCode::from(1)
            }
        },
        Command::Demo { dir, scope } => match demo::make(&dir, scope) {
            Ok(made) => {
                println!("{made}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("wq demo: {error}");
                ExitCode::from(1)
            }
        },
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

fn fake_baostock(
    dir: Option<&Path>,
    days: usize,
    (stocks, until, lively): (usize, Option<i32>, bool),
    (refuse, from, unruly): (Option<String>, Option<usize>, Option<u64>),
) -> wq_store::Result<()> {
    use wq_data::fake;
    use wq_source::fake::{Action, FakeServer, Fault, Unruly};
    let last = || until.unwrap_or_else(|| wq_store::date::parse_iso("2099-12-31").expect("a day"));
    let answers = match dir {
        Some(dir) => fake::after(&wq_store::Store::open(dir)?, days)?,
        None if lively => fake::lively_until(stocks, last()),
        None => fake::made_up_until(stocks, last()),
    };
    let server = FakeServer::answering(answers);
    if let Some(code) = refuse {
        let message = "refused".into();
        let refused = Action::Error { code, message };
        server.fault(match from {
            Some(n) => Fault::all_from(n, refused),
            None => Fault::new("login", refused).times(usize::MAX),
        });
    }
    if let Some(one_in) = unruly {
        server.be_unruly(Unruly { seed: 1, one_in });
    }
    println!("{}", server.address());
    let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
    Ok(())
}

fn day(text: &str) -> Result<i32, String> {
    wq_store::date::parse_iso(text).ok_or_else(|| "not a day (YYYY-MM-DD)".into())
}

fn on_this_computer(text: &str) -> Result<SocketAddr, String> {
    let address: SocketAddr = text.parse().map_err(|_| "not an address and a port".to_string())?;
    match address.ip().is_loopback() {
        true => Ok(address),
        false => Err("not an address of this computer".into()),
    }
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
