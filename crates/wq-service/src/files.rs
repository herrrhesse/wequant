//! Writing one file of the user's whole (wequant/data/files.py atomic_write): a temporary file beside it, fsynced, then
//! renamed over it, so a write that fails or a power cut leaves the file as it was. Not in <home>/tmp, where the
//! store writes: a data update empties that folder under a lock of its own.

use std::ffi::OsStr;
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

/// How a temporary file's name begins.
const TEMPORARY: &str = ".wequant-";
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
    /// A file that is written once is there already.
    Taken,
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
            Why::Taken => write!(f, "{path} is there already; it was not replaced"),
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

pub fn not_written(path: &Path, why: Why) -> NotWritten {
    NotWritten {
        path: path.to_path_buf(),
        why,
    }
}

/// Rename source to target, a new name.
pub fn rename(source: &Path, target: &Path) -> Result<(), NotWritten> {
    replace(source, target).map_err(|why| not_written(source, why))
}

/// Why Windows takes no file or folder of a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadName {
    /// It has a character of UNSAFE or a control character.
    Character,
    Device,
}

/// Why Windows does not take name; not that a dot or a blank ends it, which it cuts off.
pub fn bad_on_windows(name: &str) -> Option<BadName> {
    if name.chars().any(is_unsafe) {
        return Some(BadName::Character);
    }
    is_device(name).then_some(BadName::Device)
}

fn is_unsafe(c: char) -> bool {
    c < ' ' || UNSAFE.contains(c)
}

/// Whether name is a device's, with an extension or without.
fn is_device(name: &str) -> bool {
    let device = name.split('.').next().unwrap_or_default().to_uppercase();
    let port = device.strip_prefix("COM").or_else(|| device.strip_prefix("LPT"));
    port.is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'9'])) || DEVICES.contains(&device.as_str())
}

/// stem as a file name every system takes: unsafe characters as _, no dot or blank at the end, no device's name.
pub fn safe_name(stem: &str) -> String {
    let safe = |c: char| if is_unsafe(c) { '_' } else { c };
    let found: String = stem.chars().map(safe).collect();
    let found = match found.trim_end_matches(['.', ' ']) {
        "" => "策略",
        kept => kept,
    };
    match is_device(found) {
        true => format!("_{found}"),
        false => found.to_string(),
    }
}

/// Write bytes at path, its folder made when missing.
pub fn write(path: &Path, bytes: &[u8]) -> Result<(), NotWritten> {
    match path.is_dir() {
        true => Err(not_written(path, Why::IsFolder)),
        false => prepare(path, bytes)?.put(),
    }
}

/// The file at path, tried again while another program has it open.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    for pause in PAUSES {
        match fs::read(path) {
            Err(error) if is_in_use(&error) => sleep(Duration::from_millis(pause)),
            done => return done,
        }
    }
    fs::read(path)
}

/// Delete the file at path, tried again while another program has it open; one that is gone already is deleted.
pub fn remove(path: &Path) -> Result<(), NotWritten> {
    for pause in PAUSES {
        match fs::remove_file(path) {
            Err(error) if is_in_use(&error) => sleep(Duration::from_millis(pause)),
            done => return removed(path, done),
        }
    }
    removed(path, fs::remove_file(path))
}

fn removed(path: &Path, done: io::Result<()>) -> Result<(), NotWritten> {
    match done {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(not_written(path, failure(error))),
        _ => Ok(()),
    }
}

/// Refuse a folder of the data root home that is a link out of it (wequant/data/files.py check_inside): OutsideRoot's
/// message.
pub fn check_inside(home: &Path, folder: &Path) -> Result<(), String> {
    let (Ok(found), Ok(root)) = (fs::canonicalize(folder), fs::canonicalize(home)) else {
        return Ok(()); // no folder yet: it is made in the data root
    };
    match found.starts_with(root) {
        true => Ok(()),
        false => Err(format!(
            "{} resolves outside the data root {}; refusing to write or delete there",
            folder.display(),
            home.display()
        )),
    }
}

/// Whether error says that nothing is there, or nothing in it as it is no folder.
pub fn is_absent(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
}

/// Why the system does not let something be read, in the App's words where it has them.
pub fn reason(error: &io::Error) -> String {
    match error.kind() {
        _ if is_in_use(error) => "正被别的程序打开".to_string(),
        ErrorKind::PermissionDenied => "没有权限".to_string(),
        _ => error.to_string(),
    }
}

/// Windows: another program has the file open and shares it with none (ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION).
fn is_in_use(error: &io::Error) -> bool {
    cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33))
}

/// A file's new content, whole and fsynced in a temporary file beside it: most of what can fail has not. Dropped before
/// it is put, it leaves nothing.
pub struct Prepared {
    path: PathBuf,
    temporary: PathBuf,
}

/// Prepare bytes for path, its folder made when missing.
pub fn prepare(path: &Path, bytes: &[u8]) -> Result<Prepared, NotWritten> {
    let failed = |why| not_written(path, why);
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(failed(Why::BadName));
    };
    // Windows would write x:y into a stream of x, and NUL nowhere
    if cfg!(windows) && name.to_str().is_none_or(|name| safe_name(name) != name) {
        return Err(failed(Why::BadName));
    }
    make_folder(folder).map_err(|error| failed(folder_failure(error)))?;
    let prepared = Prepared {
        path: path.to_path_buf(),
        temporary: folder.join(format!("{TEMPORARY}{}.tmp", unique())), // short: name may be as long as they get
    };
    write_new(&prepared.temporary, bytes).map_err(|error| failed(failure(error)))?;
    Ok(prepared)
}

impl Prepared {
    /// The file at its path, over the one that is there. It is written once it has its name: that the folder is not
    /// fsynced (some network drives cannot) takes nothing back.
    pub fn put(self) -> Result<(), NotWritten> {
        #[cfg(test)]
        if tests::REFUSED.get().is_some_and(|name| self.path.ends_with(name)) {
            return Err(not_written(&self.path, Why::NoAccess));
        }
        replace(&self.temporary, &self.path).map_err(|why| not_written(&self.path, why))?;
        let _ = self.path.parent().map(sync_folder);
        Ok(())
    }

    /// The file at its path, where one lies that does not read: it is kept beside it as <stem>.damaged-<n>.<extension>,
    /// the first name that is free, for a person to look into, and gets its name back when this fails.
    pub fn put_beside_damaged(self) -> Result<(), NotWritten> {
        let path = self.path.clone();
        let aside = set_aside(&path)?;
        let put = self.put();
        if put.is_err() {
            let _ = rename(&aside, &path);
        }
        put
    }

    /// The file at its path where none is: one that is there stays as it is.
    pub fn put_new(self) -> Result<(), NotWritten> {
        match is_free(&self.path) {
            true => self.put(),
            false => Err(not_written(&self.path, Why::Taken)),
        }
    }
}

impl Drop for Prepared {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.temporary); // once put, there is none
    }
}

/// Rename the damaged file at path to the first free <stem>.damaged-<n>.<extension>: the name it has then.
fn set_aside(path: &Path) -> Result<PathBuf, NotWritten> {
    let part = |part: Option<&OsStr>| part.unwrap_or_default().to_string_lossy().into_owned();
    let (stem, extension) = (part(path.file_stem()), part(path.extension()));
    let mut names = (1..).map(|n| path.with_file_name(format!("{stem}.damaged-{n}.{extension}")));
    let free = names.find_map(|name| match fs::symlink_metadata(&name) {
        Ok(_) => None, // taken, by a link that leads nowhere too
        Err(error) if error.kind() == ErrorKind::NotFound => Some(Ok(name)),
        Err(error) => Some(Err(not_written(path, failure(error)))),
    });
    let free = free.expect("one of them is free")?;
    rename(path, &free)?;
    Ok(free)
}

/// Whether nothing is at path; false where the system does not say.
pub fn is_free(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err_and(|error| error.kind() == ErrorKind::NotFound)
}

/// Make folder and those above it that are missing.
pub fn make_folder(folder: &Path) -> io::Result<()> {
    match folder.as_os_str().is_empty() {
        true => Ok(()), // a bare file name's: the working folder
        false => fs::create_dir_all(folder),
    }
}

/// Whether name is that of a file prepared here.
pub fn is_temporary(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    name.starts_with(TEMPORARY) && name.ends_with(".tmp")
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
            Err(error) if error.kind() == ErrorKind::PermissionDenied || is_in_use(&error) => {
                sleep(Duration::from_millis(pause));
            }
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
    #[cfg(test)]
    if tests::NO_SYNC.get() {
        return Err(io::Error::other("a folder that cannot be synced"));
    }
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
        _ if is_in_use(&error) => Why::InUse,
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => Why::NoAccess,
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Why::NoSpace,
        ErrorKind::InvalidFilename | ErrorKind::InvalidInput => Why::BadName,
        ErrorKind::IsADirectory => Why::IsFolder,
        ErrorKind::NotADirectory | ErrorKind::NotFound => Why::NoFolder,
        _ => Why::Other(error),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::Cell;
    use std::ops::Deref;

    use super::*;

    thread_local! {
        /// Makes every sync_folder of the thread fail, as some network drives do.
        pub(crate) static NO_SYNC: Cell<bool> = const { Cell::new(false) };
        /// Makes every new content for a file of this name fail to be put.
        pub(crate) static REFUSED: Cell<Option<&'static str>> = const { Cell::new(None) };
    }

    /// A folder of a test's own, deleted with this; a test that fails leaves it, to be looked at.
    #[must_use]
    pub(crate) struct Folder(PathBuf);

    impl Deref for Folder {
        type Target = Path;

        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            if !std::thread::panicking() {
                let _ = fs::remove_dir_all(&self.0); // a job that still ends may write in it
            }
        }
    }

    /// An empty one. A name may be taken: a failed test's folder stays, and the system gives a process number again.
    pub(crate) fn folder(name: &str) -> Folder {
        loop {
            let folder = std::env::temp_dir().join(format!("wq-service-{name}-{}", unique()));
            match fs::create_dir(&folder) {
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                made => {
                    made.unwrap();
                    return Folder(folder);
                }
            }
        }
    }

    /// The names in folder, in order.
    fn names(folder: &Path) -> Vec<String> {
        let items = fs::read_dir(folder).unwrap();
        let mut names: Vec<String> = items.map(|i| i.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_file_written_once_is_never_replaced() {
        let folder = folder("write-once");
        let path = folder.join("1.json");
        prepare(&path, b"first").unwrap().put_new().unwrap();
        let again = prepare(&path, b"second").unwrap().put_new().unwrap_err();
        assert!(matches!(again.why, Why::Taken), "{again}");
        assert_eq!(fs::read(&path).unwrap(), b"first");
        assert_eq!(names(&folder), ["1.json"], "no temporary file is left");
    }

    #[test]
    fn what_is_prepared_and_not_put_leaves_nothing() {
        let folder = folder("prepared");
        let path = folder.join("1.json");
        write(&path, b"old").unwrap();
        drop(prepare(&path, b"new").unwrap());
        assert_eq!(
            (fs::read(&path).unwrap().as_slice(), names(&folder).len()),
            (&b"old"[..], 1)
        );
    }

    /// Renaming over a link would remove it; a name the system refuses to look up ends the search.
    #[cfg(unix)]
    #[test]
    fn a_damaged_file_takes_no_name_a_link_has_or_the_system_refuses() {
        let folder = folder("aside");
        let path = folder.join("settings.json");
        fs::write(&path, b"{").unwrap();
        std::os::unix::fs::symlink("nowhere", folder.join("settings.damaged-1.json")).unwrap();
        prepare(&path, b"new").unwrap().put_beside_damaged().unwrap();
        assert_eq!(
            names(&folder),
            ["settings.damaged-1.json", "settings.damaged-2.json", "settings.json"]
        );
        assert_eq!(
            fs::read_link(folder.join("settings.damaged-1.json")).unwrap(),
            Path::new("nowhere")
        );
        assert_eq!(fs::read(folder.join("settings.damaged-2.json")).unwrap(), b"{");
        assert_eq!(fs::read(&path).unwrap(), b"new");

        let long = folder.join(format!("{}.json", "x".repeat(245))); // with .damaged-1 more than the 255 bytes of a name
        fs::write(&long, b"{").unwrap();
        assert!(prepare(&long, b"new").unwrap().put_beside_damaged().is_err());
        assert_eq!(
            (fs::read(&long).unwrap().as_slice(), names(&folder).len()),
            (&b"{"[..], 4)
        );
    }

    /// "a.json" has the empty path as its folder, which the system opens no file by.
    #[test]
    fn a_name_without_a_folder_is_in_the_working_folder() {
        make_folder(Path::new("")).unwrap();
        sync_folder(Path::new("")).unwrap();
    }
}
