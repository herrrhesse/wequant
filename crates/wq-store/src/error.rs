//! The errors of reading, writing and checking a data directory.

use std::fmt;
use std::path::{Path, PathBuf};

/// What went wrong, and where.
#[derive(Debug)]
pub enum Error {
    /// The operating system refused a file operation on path.
    Io { path: PathBuf, source: std::io::Error },
    /// A file is not what the format says it must be.
    Format { path: PathBuf, message: String },
    /// A file of another format number than this reader's: older, or written by a newer WeQuant.
    OtherFormat {
        path: PathBuf,
        what: &'static str,
        found: u64,
        reads: u32,
    },
    /// Another writer holds the write lock.
    Locked { path: PathBuf },
    /// The directory has no committed version (or not the one asked for).
    NoVersion { root: PathBuf, message: String },
    /// The directory holds versions, but not the manifest.json that says which to keep.
    NoManifest { root: PathBuf },
    /// The directory holds data files, but neither manifest.json nor a version that needs them.
    NoRecords { root: PathBuf },
    /// manifest.json or a folder of the directory is a link: it can be read, not written or cleaned up.
    Linked { path: PathBuf },
    /// The caller wants a write to stop (Writer::until).
    Stopped,
    /// A change of the versions' roles ([`crate::change`]) that is not made; nothing changed.
    Refused { root: PathBuf, why: Refusal },
    /// The caller asked for something the format does not allow: an unknown field, a wrong type, a shrinking axis.
    Invalid(String),
}

/// Why a change of a version's role is not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The versions, or their roles, are not those the user saw.
    VersionsChanged,
    /// The version is not kept.
    NotKept,
    /// It is the current version already, or the current version cannot be marked bad.
    InUse,
    /// The user has marked it so already.
    Already,
    /// It is not the reliable version.
    NotReliable,
    /// It is the reliable version, but the rules chose it: there is no mark of the user's to clear.
    ChosenAutomatically,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// The file or folder that is wrong, where it is one.
    pub fn path(&self) -> Option<&Path> {
        match self {
            Error::Io { path, .. }
            | Error::Format { path, .. }
            | Error::OtherFormat { path, .. }
            | Error::Locked { path }
            | Error::Linked { path } => Some(path),
            Error::NoVersion { .. }
            | Error::NoManifest { .. }
            | Error::NoRecords { .. }
            | Error::Refused { .. }
            | Error::Stopped
            | Error::Invalid(_) => None,
        }
    }

    /// Whether the file is gone or damaged for certain. Any other may read again: without permission, open in another
    /// program, on a disk that fails now and then, or of another WeQuant's format.
    pub(crate) fn is_damage(&self) -> bool {
        match self {
            Error::Io { source, .. } => source.kind() == std::io::ErrorKind::NotFound,
            Error::Format { .. } => true,
            _ => false,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Error::Format { path, message } => write!(f, "{}: {message}", path.display()),
            Error::OtherFormat {
                path,
                what,
                found,
                reads,
            } => {
                let why = if *found < u64::from(*reads) {
                    "written before the format changed: export or update it again"
                } else {
                    "written by a newer WeQuant: update this one"
                };
                write!(
                    f,
                    "{}: {what} of format {found}, this reader reads format {reads} ({why})",
                    path.display()
                )
            }
            Error::Locked { path } => write!(f, "{} is held by another writer", path.display()),
            Error::NoVersion { root, message } => write!(f, "{}: {message}", root.display()),
            Error::NoManifest { root } => {
                write!(
                    f,
                    "{}: it holds versions but no manifest.json to say which to keep",
                    root.display()
                )
            }
            Error::NoRecords { root } => {
                write!(
                    f,
                    "{}: it holds data files but neither manifest.json nor a version to say which are needed",
                    root.display()
                )
            }
            Error::Linked { path } => {
                write!(
                    f,
                    "{} is a link: the data can be read, not written or cleaned up",
                    path.display()
                )
            }
            Error::Stopped => f.write_str("the write was stopped"),
            Error::Refused { root, why } => {
                let why = match why {
                    Refusal::VersionsChanged => "the versions are not those the user saw",
                    Refusal::NotKept => "the version is not kept",
                    Refusal::InUse => "the version is in use",
                    Refusal::Already => "the version is marked so already",
                    Refusal::NotReliable => "the version is not the reliable one",
                    Refusal::ChosenAutomatically => "the reliable version was chosen automatically",
                };
                write!(f, "{}: nothing changed: {why}", root.display())
            }
            Error::Invalid(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

pub(crate) fn format_error(path: &Path, message: impl Into<String>) -> Error {
    Error::Format {
        path: path.to_path_buf(),
        message: message.into(),
    }
}

/// Attach the path to an io::Error.
pub(crate) trait At<T> {
    fn at(self, path: &Path) -> Result<T>;
}

impl<T> At<T> for std::io::Result<T> {
    fn at(self, path: &Path) -> Result<T> {
        self.map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })
    }
}
