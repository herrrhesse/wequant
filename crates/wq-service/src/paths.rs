//! Paths put together from their parts as text. PathBuf's push and collect take a part "c:x" for a path on drive C,
//! which on Windows replaces all before it: D:\data\c:x would become c:x, in another folder.

use std::ffi::OsString;
use std::path::{Component, MAIN_SEPARATOR_STR, Path, PathBuf};

/// The path of these parts, each as it is; "." where the first is a name that alone would be read as one on a drive.
pub fn joined<'a>(parts: impl IntoIterator<Item = Component<'a>>) -> PathBuf {
    let mut text = OsString::new();
    let mut after_name = false;
    for part in parts {
        let name = is_name(part);
        if text.is_empty() && name && on_drive(part) {
            text.push("."); // ".\c:x" is no "c:x"
            after_name = true;
        }
        if name && after_name {
            text.push(MAIN_SEPARATOR_STR);
        }
        text.push(part);
        after_name = name;
    }
    text.into()
}

/// path without ".", and ".." resolved by name (".." at the root stays at the root).
pub fn lexical(path: &Path) -> PathBuf {
    let mut parts = Vec::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop_if(|last| is_name(*last));
            }
            other => parts.push(other),
        }
    }
    joined(parts)
}

fn is_name(part: Component) -> bool {
    matches!(part, Component::Normal(_) | Component::ParentDir)
}

/// Whether part alone would be read as a path on a drive.
fn on_drive(part: Component) -> bool {
    let first = Path::new(part.as_os_str()).components().next();
    matches!(first, Some(Component::Prefix(_)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dots_are_resolved_by_name() {
        for (given, found) in [
            ("/a/./b/../c/", "/a/c"),
            ("/../a", "/a"),
            ("/", "/"),
            ("a/../../b", "b"),
        ] {
            assert_eq!(lexical(Path::new(given)), Path::new(found), "{given}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_part_like_a_drive_replaces_nothing_before_it() {
        for (given, found) in [
            (r"D:\data\c:x", r"D:\data\c:x"),
            (r"D:\data\.\c:x\..\d:y", r"D:\data\d:y"),
            (r"D:\..\c:x", r"D:\c:x"),
            (r"\\?\D:\data\x", r"\\?\D:\data\x"),
            (r"\\server\share\data", r"\\server\share\data"),
        ] {
            assert_eq!(lexical(Path::new(given)).to_str(), Some(found), "{given}");
        }
    }
}
