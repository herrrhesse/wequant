//! The file an export writes (wequant/service/transfer.py target): a strategy file or an archived run.

use std::path::{Component, Path, PathBuf};

use crate::error::not_written;
use crate::files;
use crate::models::Exported;
use crate::operations::Answer;
use crate::paths::joined;

/// Under the data root: the files exports write where no path is given.
const EXPORTS: &str = "exports";

/// Write bytes at the path given, else as name in home's exports.
pub(super) fn exported(
    home: &Path,
    given: Option<&str>,
    name: impl FnOnce() -> String,
    bytes: &[u8],
) -> Answer<Exported> {
    let path = match given {
        None | Some("") => home.join(EXPORTS).join(name()),
        Some(given) => as_given(given),
    };
    files::write(&path, bytes).map_err(|error| not_written(&error, vec!["path".into()]))?;
    Ok(Exported {
        path: path.display().to_string(),
        bytes: bytes.len() as i64,
    })
}

/// A path as Python's Path keeps it: without "." parts and doubled separators.
fn as_given(path: &str) -> PathBuf {
    let parts = Path::new(path).components().filter(|part| *part != Component::CurDir);
    let kept = joined(parts);
    match kept.as_os_str().is_empty() {
        true => ".".into(),
        false => kept,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each path with str(PurePosixPath(path)), or on Windows str(PureWindowsPath(path)).
    #[cfg(not(windows))]
    const PATHS: &[(&str, &str)] = &[
        ("/a//./b/../x.json", "/a/b/../x.json"),
        ("./x.json", "x.json"),
        ("c:x.json", "c:x.json"),
        ("a/c:x.json/", "a/c:x.json"),
        ("../x.json", "../x.json"),
        ("/", "/"),
        ("./", "."),
    ];
    #[cfg(windows)]
    const PATHS: &[(&str, &str)] = &[
        (r"C:\a\c:x.json", r"C:\a\c:x.json"),
        (r"C:/a//./b\..\x.json", r"C:\a\b\..\x.json"),
        (r".\c:x.json", r".\c:x.json"),
        (r"a\c:x.json", r"a\c:x.json"),
        (r"c:x.json", r"c:x.json"),
        (r"C:.\x.json", r"C:x.json"),
        (r"\x.json", r"\x.json"),
        (r"\\server\share\x.json", r"\\server\share\x.json"),
        (r".\", "."),
    ];

    #[test]
    fn a_path_is_kept_as_pythons_path_keeps_it() {
        for (given, kept) in PATHS {
            assert_eq!(as_given(given).to_str(), Some(*kept), "{given}"); // Path's == would not tell a//b from a/b
        }
    }
}
