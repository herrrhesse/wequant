//! The lock file of a saved strategy, the one the Python version takes (wequant/data/store.py exclusive): flock on
//! Linux, on Windows one byte past the text, so that the holder it names stays readable to others.

use std::fs::{File, OpenOptions};
use std::io::{self, Seek, Write};
use std::path::Path;

use wq_store::pytext::quoted;

use crate::json::JsonValue;
use crate::pyfmt::repr;

/// Why the lock was not taken.
#[derive(Debug)]
pub enum NotLocked {
    /// Another program has it: the message, which names the holder.
    Held(String),
    Io(io::Error),
}

/// An exclusive lock, held while it lives.
#[derive(Debug)]
pub struct Lock {
    file: File,
}

impl Lock {
    /// Take the lock at path, made when missing, without waiting; it then names this process, and now as its start.
    pub fn take(path: &Path, now: &str) -> Result<Lock, NotLocked> {
        let mut options = OpenOptions::new();
        let options = options.read(true).write(true).create(true).truncate(false);
        let file = options.open(path).map_err(NotLocked::Io)?;
        if !system::try_lock(&file).map_err(NotLocked::Io)? {
            return Err(NotLocked::Held(held(path)));
        }
        let mut lock = Lock { file };
        lock.write(&holder(now)).map_err(NotLocked::Io)?;
        Ok(lock)
    }

    fn write(&mut self, text: &str) -> io::Result<()> {
        self.file.set_len(0)?;
        self.file.rewind()?;
        self.file.write_all(text.as_bytes())?;
        self.file.sync_all()
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // nothing to do about either: the system frees the lock with the file, and a text left says who had it last
        let _ = self.write("");
        let _ = system::unlock(&self.file);
    }
}

/// This process as Python writes a holder; host is empty where the system does not say.
fn holder(now: &str) -> String {
    let host = system::host_name().unwrap_or_default();
    let (pid, host, now) = (std::process::id(), quoted(&host), quoted(now));
    format!(r#"{{"pid": {pid}, "host": {host}, "started": {now}}}"#)
}

/// StoreLocked's message: the holder the file names, as Python writes a dict.
fn held(path: &Path) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let named = JsonValue::parse(&text)
        .ok()
        .filter(|found| matches!(found, JsonValue::Object(_)));
    let holder = named.map_or_else(|| "an unknown writer".to_string(), |holder| repr(&holder));
    format!("{} is held by {holder}", path.display())
}

#[cfg(unix)]
mod system {
    use std::fs::{File, TryLockError};
    use std::io;

    /// Whether the lock was free and is now taken.
    pub fn try_lock(file: &File) -> io::Result<bool> {
        match file.try_lock() {
            Ok(()) => Ok(true),
            Err(TryLockError::WouldBlock) => Ok(false),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    pub fn unlock(file: &File) -> io::Result<()> {
        file.unlock()
    }

    /// socket.gethostname(), where Linux gives it as a file.
    pub fn host_name() -> Option<String> {
        let name = std::fs::read_to_string("/proc/sys/kernel/hostname").ok()?;
        Some(name.trim_end().to_string())
    }
}

#[cfg(windows)]
mod system {
    use std::fs::File;
    use std::io;
    use std::os::windows::io::AsRawHandle;

    use windows_sys::Win32::Storage::FileSystem::{LockFile, UnlockFile};

    /// The byte Python locks (store.py _LOCK_BYTE): past the holder's text.
    const LOCK_BYTE: u32 = 1 << 20;
    const ERROR_LOCK_VIOLATION: i32 = 33;

    /// Whether the lock was free and is now taken.
    #[allow(unsafe_code)]
    pub fn try_lock(file: &File) -> io::Result<bool> {
        // SAFETY: the handle is file's, open for the whole call; the other arguments are numbers.
        let done = unsafe { LockFile(file.as_raw_handle(), LOCK_BYTE, 0, 1, 0) };
        if done != 0 {
            return Ok(true);
        }
        match io::Error::last_os_error() {
            error if error.raw_os_error() == Some(ERROR_LOCK_VIOLATION) => Ok(false),
            error => Err(error),
        }
    }

    #[allow(unsafe_code)]
    pub fn unlock(file: &File) -> io::Result<()> {
        // SAFETY: as in try_lock.
        match unsafe { UnlockFile(file.as_raw_handle(), LOCK_BYTE, 0, 1, 0) } {
            0 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        }
    }

    /// The machine's name; in capitals and at most 15 characters, where Python's may be longer.
    pub fn host_name() -> Option<String> {
        std::env::var("COMPUTERNAME").ok()
    }
}
