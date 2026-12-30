//! The user's own daily bars, from CSV files into an empty data directory as its first version.
//!
//! The files are read as streams and more than once, so that ten years of the whole market fit in 2 GB: for the
//! encoding, for what they hold and break ([`check`]: which days, which stocks), then for the bars, each straight into
//! its place. What the files lack is counted, never guessed.

mod check;
mod files;
mod fill;
mod row;
mod text;

use std::fmt;
use std::io;
use std::path::PathBuf;

pub use check::{Check, Example, Lacks, Problem, Rule, Unfit, check};
pub use files::{File, Kind};
pub use fill::{Imported, import};

use crate::merge::MergeError;
use crate::update;

/// How often a pass over a file says how far it is, and hears whether it is to stop.
const ROWS_A_REPORT: usize = 1 << 14;

/// Files that cannot be used at all.
#[derive(Debug)]
pub enum Refused {
    /// Nothing is there.
    Missing(PathBuf),
    Parquet(PathBuf),
    /// From this line on it is neither UTF-8 nor GBK.
    Encoding {
        path: PathBuf,
        line: usize,
    },
    Io {
        path: PathBuf,
        error: io::Error,
    },
    /// It is another file than the one checked.
    Changed(PathBuf),
}

#[derive(Debug)]
pub enum Failure {
    Stopped,
    Refused(Refused),
    /// The files do not do as they are ([`Check::unfit`]).
    Unfit(Unfit),
    /// The version could not be made or written.
    Version(update::Failure),
}

impl From<Refused> for Failure {
    fn from(refused: Refused) -> Failure {
        Failure::Refused(refused)
    }
}

impl From<update::Failure> for Failure {
    fn from(failure: update::Failure) -> Failure {
        match failure {
            update::Failure::Stopped => Failure::Stopped,
            failure => Failure::Version(failure),
        }
    }
}

impl From<MergeError> for Failure {
    fn from(error: MergeError) -> Failure {
        update::Failure::from(error).into()
    }
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::Missing(path) => write!(f, "nothing at {}", path.display()),
            Refused::Parquet(path) => write!(f, "{} is a Parquet file", path.display()),
            Refused::Encoding { path, line } => write!(f, "{} line {line}: not UTF-8 nor GBK", path.display()),
            Refused::Io { path, error } => write!(f, "cannot read {}: {error}", path.display()),
            Refused::Changed(path) => write!(f, "{} changed while it was read", path.display()),
        }
    }
}
