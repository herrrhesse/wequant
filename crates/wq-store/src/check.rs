//! Check records: checks/<id>.json, what the validator found on version id, when and how thoroughly. Version files
//! are immutable, so the result of checking one sits beside it; the record goes when its version goes. A version
//! becomes the candidate only with a record of a full check without an error ([`crate::roles::candidacy`]).

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::clean::{in_place, uncommitted};
use crate::date;
use crate::error::{At, Error, Result};
use crate::lock::{WriteLock, read_lock};
use crate::read::{parse_format, read_manifest};
use crate::validate::{Options, validate_until};

/// The format of a check record.
pub const CHECK_FORMAT: u32 = 1;

pub(crate) const CHECKS: &str = "checks";

/// How many of a check's errors its record repeats.
const FIRST_ERRORS: usize = 20;

/// What checking one version found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckRecord {
    pub format: u32,
    pub version: u64,
    /// When the check finished, UTC.
    pub checked_at: String,
    /// Whether every file was hashed and every cell's value checked: only such a check counts for the reliable
    /// version.
    pub hashes: bool,
    pub values: bool,
    pub errors: u64,
    pub warnings: u64,
    /// The first errors, as "path: message".
    pub first_errors: Vec<String>,
    /// What checked: wq-store and its version.
    pub checker: String,
}

impl CheckRecord {
    /// A full check (hashes and values) of this version that found no error.
    pub fn passed(&self) -> bool {
        self.hashes && self.values && self.errors == 0
    }
}

pub(crate) fn check_path(root: &Path, id: u64) -> PathBuf {
    root.join(CHECKS).join(format!("{id}.json"))
}

/// Version id's check record, if one was written.
pub fn read_check(root: impl AsRef<Path>, id: u64) -> Result<Option<CheckRecord>> {
    let path = check_path(root.as_ref(), id);
    let text = match std::fs::read(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).at(&path),
    };
    let record: CheckRecord = parse_format(&path, &text, "check record", CHECK_FORMAT)?;
    if record.version != id {
        return Err(crate::error::format_error(
            &path,
            format!("the check record of version {} is filed under {id}", record.version),
        ));
    }
    Ok(Some(record))
}

/// Check version id of root (its own files and values, as `wq validate` checks each version) and record the result in
/// checks/<id>.json, replacing an earlier record. The version must be kept; a reader lock holds it while it is
/// checked, and the record is written under the write lock: [`Error::Locked`] while a writer works, so try again.
pub fn record_check(root: impl AsRef<Path>, id: u64, options: Options) -> Result<CheckRecord> {
    record_check_until(root, id, options, || false)
}

/// [`record_check`], stopped asked before each file and each field: Error::Stopped once it says so, and nothing is
/// recorded.
pub fn record_check_until(
    root: impl AsRef<Path>,
    id: u64,
    options: Options,
    stopped: impl Fn() -> bool,
) -> Result<CheckRecord> {
    let root = root.as_ref();
    kept(root, id)?;
    let _reader = read_lock(root, id)?;
    let report = validate_until(root, id, options, &stopped).ok_or(Error::Stopped)?;
    let errors: Vec<String> = report.errors().map(|p| format!("{}: {}", p.path, p.message)).collect();
    let record = CheckRecord {
        format: CHECK_FORMAT,
        version: id,
        checked_at: date::utc_now(),
        hashes: options.hashes,
        values: options.values,
        errors: errors.len() as u64,
        warnings: (report.problems.len() - errors.len()) as u64,
        first_errors: errors.into_iter().take(FIRST_ERRORS).collect(),
        checker: concat!("wq-store ", env!("CARGO_PKG_VERSION")).into(),
    };
    let _lock = WriteLock::acquire(root, Duration::ZERO)?;
    in_place(root)?;
    kept(root, id)?;
    let mut text = serde_json::to_vec_pretty(&record).map_err(|e| Error::Invalid(e.to_string()))?;
    text.push(b'\n');
    crate::write::write_atomic(root, &check_path(root, id), &text)?;
    Ok(record)
}

fn kept(root: &Path, id: u64) -> Result<()> {
    let manifest = read_manifest(root)?.ok_or_else(|| uncommitted(root))?;
    if manifest.kept().contains(&id) {
        Ok(())
    } else {
        Err(Error::NoVersion {
            root: root.into(),
            message: format!("version {id} is not kept"),
        })
    }
}
