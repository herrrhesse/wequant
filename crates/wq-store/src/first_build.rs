//! build.json (docs/app-format.md, 首次建库): what the first build of a data directory was asked for, there from before
//! its first download until its version is committed. A build cut short is told by it from data that lost its records,
//! and goes on with its first and last day, by which the downloads are named.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::clean::{in_place, version_ids};
use crate::encode::sha256_hex;
use crate::error::{At, Error, Result, format_error};
use crate::lock::WriteLock;
use crate::read::{MANIFEST, parse_format, read_version, version_path};
use crate::scope::Scope;
use crate::version::{Manifest, VersionDoc};
use crate::write::{Made, make_current, write_atomic};
use crate::{date, has_data_files};

pub const BUILD: &str = "build.json";
pub const BUILD_FORMAT: u32 = 1;
/// The reason.code of a first build's version.
const FIRST_BUILD: &str = "first_build";

/// Days as [`date`] counts them; not only trading days.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildPlan {
    pub first: i32,
    pub last: i32,
    /// The years asked for, up to the day it was started.
    pub years: u32,
    pub scope: Scope,
    /// What the user called the scope's list of stocks.
    pub pool_name: Option<String>,
    pub started_at: String,
}

#[derive(Serialize, Deserialize)]
struct Document {
    format: u32,
    first: String,
    last: String,
    years: u32,
    scope: Picked,
    pool_name: Option<String>,
    started_at: String,
}

#[derive(Serialize, Deserialize)]
struct Picked {
    all: bool,
    indexes: Vec<String>,
    stocks: Vec<String>,
}

/// How far the first build of a data directory without manifest.json got.
#[derive(Clone, Debug, PartialEq)]
pub enum Unfinished {
    /// Not as far as a version. None: its build.json is gone or damaged, and only the downloads say that there was one.
    Downloading(Option<BuildPlan>),
    /// Version 1 is written, and manifest.json, which makes it current, is not.
    Written(Box<VersionDoc>),
}

impl BuildPlan {
    /// root's; None without the file.
    pub fn read(root: &Path) -> Result<Option<BuildPlan>> {
        let path = root.join(BUILD);
        let text = match fs::read(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).at(&path),
        };
        let doc: Document = parse_format(&path, &text, "record of a first build", BUILD_FORMAT)?;
        let day =
            |text: &str| date::parse_iso(text).ok_or_else(|| format_error(&path, format!("{text:?} is not a date")));
        let scope = Scope::new(doc.scope.all, &doc.scope.indexes, &doc.scope.stocks);
        Ok(Some(BuildPlan {
            first: day(&doc.first)?,
            last: day(&doc.last)?,
            years: doc.years,
            scope: scope.map_err(|why| format_error(&path, why))?,
            pool_name: doc.pool_name,
            started_at: doc.started_at,
        }))
    }

    /// Make this what root's first build goes by. A version 1 it left that is not whole goes: the build makes it anew,
    /// from the downloads. Refused as [`unfinished`] refuses, and where root has a manifest.json.
    pub fn write(&self, root: &Path) -> Result<()> {
        let _lock = WriteLock::acquire(root, Duration::ZERO)?;
        in_place(root)?;
        if root.join(MANIFEST).exists() {
            return Err(Error::Invalid(format!("{} has data", root.display())));
        }
        let doc = Document {
            format: BUILD_FORMAT,
            first: date::iso(self.first),
            last: date::iso(self.last),
            years: self.years,
            scope: Picked {
                all: self.scope.all,
                indexes: self.scope.indexes.clone(),
                stocks: self.scope.stocks.clone(),
            },
            pool_name: self.pool_name.clone(),
            started_at: self.started_at.clone(),
        };
        let mut text = serde_json::to_vec_pretty(&doc).map_err(|e| Error::Invalid(e.to_string()))?;
        text.push(b'\n');
        write_atomic(root, &root.join(BUILD), &text)?;
        if version_ids(root)? == [1] {
            let path = version_path(root, 1);
            fs::remove_file(&path).at(&path)?;
        }
        Ok(())
    }
}

/// How far the first build of root got; None where there was none, or where its versions or data files are not known to
/// be one's. downloads: whether root holds answers of BaoStock's. An error for a build.json of a newer WeQuant's, and
/// for one that cannot be read now but may be whole. Reads only.
pub fn unfinished(root: &Path, downloads: bool) -> Result<Option<Unfinished>> {
    if root.join(MANIFEST).exists() {
        return Ok(None);
    }
    let plan = match BuildPlan::read(root) {
        Err(error) if may_be_whole(&error) => return Err(error),
        found => found,
    };
    let left = match version_ids(root)?[..] {
        [] => Left::Nothing,
        [1] => first_version(root),
        _ => return Ok(None),
    };
    Ok(match (left, plan) {
        (Left::Version(doc), _) => Some(Unfinished::Written(doc)),
        (Left::Unknown, _) => None,
        (_, Ok(Some(plan))) => Some(Unfinished::Downloading(Some(plan))),
        (_, Err(_)) if downloads => Some(Unfinished::Downloading(None)),
        (Left::Nothing, Ok(None)) if downloads && !has_data_files(root) => Some(Unfinished::Downloading(None)),
        _ => None,
    })
}

/// Whether a build.json that did not read is a newer WeQuant's, or may read another time.
fn may_be_whole(error: &Error) -> bool {
    match error {
        Error::OtherFormat { found, reads, .. } => *found > u64::from(*reads),
        error => !error.is_damage(),
    }
}

/// What a data directory without manifest.json has of version 1.
enum Left {
    Nothing,
    /// A first build's, with every file it needs.
    Version(Box<VersionDoc>),
    /// Not whole for certain.
    Damaged,
    /// Another's, or one that does not read now.
    Unknown,
}

fn first_version(root: &Path) -> Left {
    let whole = |doc: &VersionDoc| {
        let there = |(path, _, bytes): (&str, &str, u64)| fs::metadata(root.join(path)).map(|file| file.len() == bytes);
        doc.all_files()
            .into_iter()
            .map(there)
            .collect::<std::io::Result<Vec<_>>>()
    };
    match read_version(root, 1) {
        Ok(doc) if doc.reason.code != FIRST_BUILD => Left::Unknown,
        Ok(doc) => match whole(&doc) {
            Ok(there) if there.iter().all(|&there| there) => Left::Version(Box::new(doc)),
            Err(error) if error.kind() != ErrorKind::NotFound => Left::Unknown,
            _ => Left::Damaged,
        },
        Err(error) if error.is_damage() => Left::Damaged,
        Err(_) => Left::Unknown,
    }
}

/// Make the version 1 a first build wrote current, once its files' contents are found to be what it says: false where
/// one is not. Nothing is deleted but build.json. stopped is asked before each file: Error::Stopped once it says so.
pub fn finish_first(root: &Path, stopped: impl Fn() -> bool) -> Result<bool> {
    let _lock = WriteLock::acquire(root, Duration::ZERO)?;
    in_place(root)?;
    let Some(Unfinished::Written(doc)) = unfinished(root, false)? else {
        return Ok(false);
    };
    for (path, sha256, _) in doc.all_files() {
        if stopped() {
            return Err(Error::Stopped);
        }
        let path = root.join(path);
        if sha256_hex(&fs::read(&path).at(&path)?) != sha256 {
            return Ok(false);
        }
    }
    make_current(root, Manifest::new(doc.id, None), &doc, &mut Made::default())?;
    Ok(true)
}

/// build.json taken away for the moment a version becomes current.
pub(crate) struct Parked(Option<Vec<u8>>);

impl Parked {
    /// Nothing is parked where the file is not there, or stays: whoever finds it beside a manifest.json goes by that,
    /// and the next commit takes it away.
    pub fn take(root: &Path) -> Parked {
        let path = root.join(BUILD);
        let text = fs::read(&path).ok();
        Parked(text.filter(|_| fs::remove_file(&path).is_ok()))
    }

    /// The version did not become current. A disk that does not take the file now leaves the downloads to tell.
    pub fn put_back(self, root: &Path) {
        if let Some(text) = self.0 {
            let _ = write_atomic(root, &root.join(BUILD), &text);
        }
    }
}
