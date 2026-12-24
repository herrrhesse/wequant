//! The write lock (.lock) and the reader locks (readers/<id>.lock), as std file locks: flock on Linux, LockFileEx on
//! Windows.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::error::{At, Error, Result};
use crate::relocate;

pub(crate) const WRITE_LOCK: &str = ".lock";
pub(crate) const READERS: &str = "readers";

/// The single writer's lock, held while it lives.
#[derive(Debug)]
pub struct WriteLock {
    _file: File,
}

impl WriteLock {
    /// Take the lock of root to write there, waiting up to timeout; Error::Locked when another writer keeps it. What
    /// was copied there counts as used from now on: no copy goes over it (crate::relocate).
    pub fn acquire(root: &Path, timeout: Duration) -> Result<WriteLock> {
        let lock = WriteLock::take(root, timeout)?;
        relocate::in_use(root)?;
        Ok(lock)
    }

    /// As [`WriteLock::acquire`], but only to keep writers out.
    pub(crate) fn take(root: &Path, timeout: Duration) -> Result<WriteLock> {
        let path = root.join(WRITE_LOCK);
        let file = open_rw(&path)?;
        let deadline = Instant::now() + timeout;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(WriteLock { _file: file }),
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(TryLockError::WouldBlock) => return Err(Error::Locked { path }),
                Err(TryLockError::Error(e)) => return Err(e).at(&path),
            }
        }
    }
}

/// Whether a writer is at work in root; nothing is made to find out.
pub(crate) fn is_being_written(root: &Path) -> bool {
    let lock = File::open(root.join(WRITE_LOCK));
    lock.is_ok_and(|file| matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)))
}

/// A reader's shared lock on one version: garbage collection leaves the version's files while any is held.
#[derive(Debug)]
pub(crate) struct ReaderLock {
    _file: File,
}

pub(crate) fn reader_path(root: &Path, id: u64) -> PathBuf {
    root.join(READERS).join(format!("{id}.lock"))
}

/// Hold version id for reading. None when the directory cannot take lock files (read-only media): the reader then
/// reads without protection from a concurrent cleanup.
pub(crate) fn read_lock(root: &Path, id: u64) -> Result<Option<ReaderLock>> {
    let path = reader_path(root, id);
    if let Some(parent) = path.parent()
        && std::fs::create_dir_all(parent).is_err()
    {
        return Ok(None);
    }
    let file = match open_rw(&path) {
        Ok(file) => file,
        Err(Error::Io { source, .. })
            if matches!(
                source.kind(),
                std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem
            ) =>
        {
            return Ok(None);
        }
        Err(e) => return Err(e),
    };
    file.lock_shared().at(&path)?;
    Ok(Some(ReaderLock { _file: file }))
}

/// A version no reader holds.
pub(crate) struct Unread {
    pub id: u64,
    /// Its reader file was there.
    pub had_file: bool,
    _lock: Option<File>,
}

/// Version id while no reader holds it; None while one does. To delete it, its reader file is made when missing and
/// stays locked while the answer lives, so that a new reader waits; only to look, nothing is made or stays locked.
pub(crate) fn unread(root: &Path, id: u64, to_delete: bool) -> Result<Option<Unread>> {
    let path = reader_path(root, id);
    let had_file = path.exists();
    let file = match (to_delete, had_file) {
        (false, false) => None,
        (false, true) => Some(File::open(&path).at(&path)?),
        (true, _) => {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).at(parent)?;
            }
            Some(open_rw(&path)?)
        }
    };
    match file.as_ref().map(File::try_lock) {
        None | Some(Ok(())) => Ok(Some(Unread {
            id,
            had_file,
            _lock: file.filter(|_| to_delete),
        })),
        Some(Err(TryLockError::WouldBlock)) => Ok(None),
        Some(Err(TryLockError::Error(e))) => Err(e).at(&path),
    }
}

fn open_rw(path: &Path) -> Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .at(path)
}
