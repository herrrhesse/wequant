//! Writing one file of the user's whole (wequant/data/files.py atomic_write): a temporary file beside it, fsynced, then
//! renamed over it, so a write that fails or a power cut leaves the file as it was. Not in <home>/tmp, where the
//! store writes: a data update empties that folder under a lock of its own.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::sleep;
use std::time::Duration;

/// The pauses in milliseconds between tries of a rename the system refuses: Windows refuses to replace a file another
/// program has open.
const PAUSES: [u64; 6] = [50, 100, 200, 400, 800, 1600];

/// Characters some system refuses in a file name, beside the control characters.
const UNSAFE: &str = r#"<>:"/\|?*"#;
/// Names Windows keeps for devices; COM and LPT with a digit from 1 to 9 too.
const DEVICES: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];

/// A file that could not be written; what was at path is unchanged.
#[derive(Debug)]
pub struct NotWritten {
    pub path: PathBuf,
    pub why: Why,
}

#[derive(Debug)]
pub enum Why {
    /// path is a folder.
    IsFolder,
    /// Its folder is missing and cannot be made.
    NoFolder,
    /// The system takes no file of this name.
    BadName,
    NoAccess,
    NoSpace,
    /// Another program has the file open.
    InUse,
    Other(io::Error),
}

impl fmt::Display for NotWritten {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.path.display();
        match &self.why {
            Why::IsFolder => write!(f, "{path} is a folder"),
            Why::NoFolder => write!(f, "the folder of {path} does not exist and cannot be made"),
            Why::BadName => write!(f, "{path} is no file name this system takes"),
            Why::NoAccess => write!(f, "no permission to write {path}"),
            Why::NoSpace => write!(f, "no space left to write {path}"),
            Why::InUse => write!(
                f,
                "{path} is in use by another program; nothing was changed, try again once it is closed"
            ),
            Why::Other(error) => write!(f, "cannot write {path}: {error}"),
        }
    }
}

fn not_written(path: &Path, why: Why) -> NotWritten {
    NotWritten {
        path: path.to_path_buf(),
        why,
    }
}

/// Rename source to target, a new name.
pub fn rename(source: &Path, target: &Path) -> Result<(), NotWritten> {
    replace(source, target).map_err(|why| not_written(source, why))
}

/// stem as a file name every system takes: unsafe characters as _, no dot or blank at the end, no device's name.
pub fn safe_name(stem: &str) -> String {
    let safe = |c: char| if c < ' ' || UNSAFE.contains(c) { '_' } else { c };
    let found: String = stem.chars().map(safe).collect();
    let found = match found.trim_end_matches(['.', ' ']) {
        "" => "策略",
        kept => kept,
    };
    let device = found.split('.').next().unwrap_or_default().to_uppercase();
    let port = device.strip_prefix("COM").or_else(|| device.strip_prefix("LPT"));
    let numbered = port.is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'9']));
    match numbered || DEVICES.contains(&device.as_str()) {
        true => format!("_{found}"),
        false => found.to_string(),
    }
}

/// Write bytes at path, its folder made when missing.
pub fn write(path: &Path, bytes: &[u8]) -> Result<(), NotWritten> {
    let failed = |why| not_written(path, why);
    if path.is_dir() {
        return Err(failed(Why::IsFolder));
    }
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(failed(Why::BadName));
    };
    // Windows would write x:y into a stream of x, and NUL nowhere
    if cfg!(windows) && name.to_str().is_none_or(|name| safe_name(name) != name) {
        return Err(failed(Why::BadName));
    }
    make_folder(folder).map_err(|error| failed(folder_failure(error)))?;
    let temporary = folder.join(format!(".wequant-{}.tmp", unique())); // short: name may be as long as they get
    let written = write_new(&temporary, bytes)
        .map_err(failure)
        .and_then(|()| replace(&temporary, path));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
        .and_then(|()| sync_folder(folder).map_err(failure))
        .map_err(failed)
}

/// Make folder and those above it that are missing.
pub fn make_folder(folder: &Path) -> io::Result<()> {
    match folder.as_os_str().is_empty() {
        true => Ok(()), // a bare file name's: the working folder
        false => fs::create_dir_all(folder),
    }
}

/// Different for every write of this process and any other that runs.
fn unique() -> String {
    static WRITES: AtomicU64 = AtomicU64::new(0);
    format!("{}.{}", std::process::id(), WRITES.fetch_add(1, Ordering::Relaxed))
}

fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Rename source over target, tried again while the system refuses.
fn replace(source: &Path, target: &Path) -> Result<(), Why> {
    for pause in PAUSES {
        match fs::rename(source, target) {
            Err(error) if error.kind() == ErrorKind::PermissionDenied => sleep(Duration::from_millis(pause)),
            done => return done.map_err(failure),
        }
    }
    fs::rename(source, target).map_err(|error| match failure(error) {
        Why::NoAccess => Why::InUse,
        why => why,
    })
}

/// fsync a folder, so that a rename in it outlives a power cut; Windows opens no folder this way and needs none.
fn sync_folder(folder: &Path) -> io::Result<()> {
    if cfg!(windows) {
        return Ok(());
    }
    let folder = if folder.as_os_str().is_empty() {
        Path::new(".")
    } else {
        folder
    };
    File::open(folder)?.sync_all()
}

/// Why a folder was not made: a file in its way or a missing disk, else as for a file.
pub fn folder_failure(error: io::Error) -> Why {
    match error.kind() {
        ErrorKind::AlreadyExists | ErrorKind::NotADirectory | ErrorKind::NotFound => Why::NoFolder,
        _ => failure(error),
    }
}

pub fn failure(error: io::Error) -> Why {
    match error.kind() {
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => Why::NoAccess,
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Why::NoSpace,
        ErrorKind::InvalidFilename | ErrorKind::InvalidInput => Why::BadName,
        ErrorKind::IsADirectory => Why::IsFolder,
        ErrorKind::NotADirectory | ErrorKind::NotFound => Why::NoFolder,
        _ => Why::Other(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "a.json" has the empty path as its folder, which the system opens no file by.
    #[test]
    fn a_name_without_a_folder_is_in_the_working_folder() {
        make_folder(Path::new("")).unwrap();
        sync_folder(Path::new("")).unwrap();
    }
}
