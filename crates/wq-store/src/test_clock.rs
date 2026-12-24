//! A clock the end-to-end tests set, with the feature `test-clock`: only the development command wq has it (--clock),
//! so that a version is watched for its seven days in a moment. The released App is built without.
//!
//! The time is the one in a file, going on from when the file was written; a test moves it by writing the file anew.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::UNIX_EPOCH;

use crate::date::parse_timestamp;

static FILE: OnceLock<PathBuf> = OnceLock::new();

/// How far the file's time was ahead of the system's when it last read.
static AHEAD: AtomicI64 = AtomicI64::new(0);

/// From now on [`crate::date::now_seconds`] is the time in file. An error says what the file has instead of one, or
/// that this program follows a file already.
pub fn follow(file: &Path) -> Result<(), String> {
    let ahead = ahead(file).ok_or_else(|| format!("{}: no time as 2026-01-05T11:00:00+00:00", file.display()))?;
    FILE.set(file.to_path_buf())
        .map_err(|_| "a clock is followed already".to_string())?;
    AHEAD.store(ahead, Ordering::Relaxed);
    Ok(())
}

/// How far the time is ahead of the system's; a file that is being written right now changes nothing yet.
pub(crate) fn ahead_now() -> i64 {
    if let Some(ahead) = FILE.get().and_then(|file| ahead(file)) {
        AHEAD.store(ahead, Ordering::Relaxed);
    }
    AHEAD.load(Ordering::Relaxed)
}

fn ahead(file: &Path) -> Option<i64> {
    let time = parse_timestamp(fs::read_to_string(file).ok()?.trim())?;
    let written = fs::metadata(file).ok()?.modified().ok()?;
    Some(time - written.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64)
}
