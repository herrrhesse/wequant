//! What a folder holds, as the App sees it when the user picks a data root (folder_check, data_use_home): nothing,
//! the App's data, the Python version's, data it cannot open, or other files. Reading a folder never writes to it.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use serde_json::Value;
use wq_data::build::{Before, unfinished};
use wq_store::relocate::copy_of;
use wq_store::version::{MANIFEST_FORMAT, VERSION_FORMAT};

use crate::files::{BadName, bad_on_windows};
use crate::models::FolderKind;
use crate::paths::{joined, lexical};

/// The default data root, in the user's home folder: not in Documents, which OneDrive often syncs.
pub const DEFAULT_HOME: &str = "WeQuant";

/// What the App says of the Python version's data (python_data_root).
pub const PYTHON_DATA: &str =
    "这是 Python 版 WeQuant 的数据文件夹，桌面版读不了。请选一个空文件夹重新建库，或者选桌面版用过的数据文件夹";

/// What a folder holds.
#[derive(Clone, Debug, PartialEq)]
pub enum Holds {
    Missing,
    Empty,
    AppData,
    PythonData,
    Incomplete(Incomplete),
    /// A first build cut short, which the next one goes on with.
    UnfinishedBuild(Before),
    /// A copy of the data root named that was cut short, which the next copy of that one goes on with.
    UnfinishedCopy(PathBuf),
    Other,
}

/// Why the App's data in a folder cannot be opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Incomplete {
    /// Written before its format changed.
    Older,
    /// Written by a newer App.
    Newer,
    /// Files the current version lists are not there.
    Missing { files: usize, version: u64 },
    /// The manifest or the current version's file cannot be read.
    Unreadable,
    /// Versions, but no manifest.json that says which one is current.
    NoManifest,
    /// Versions, and a manifest.json that does not read.
    DamagedManifest,
    /// Data files, but neither, nor what a first build cut short leaves beside them.
    NoRecords,
}

impl Holds {
    pub fn kind(&self) -> FolderKind {
        match self {
            Holds::Missing => FolderKind::Missing,
            Holds::Empty => FolderKind::Empty,
            Holds::AppData => FolderKind::AppData,
            Holds::PythonData => FolderKind::PythonData,
            Holds::Incomplete(_) => FolderKind::Incomplete,
            Holds::UnfinishedBuild(_) => FolderKind::UnfinishedBuild,
            Holds::UnfinishedCopy(_) => FolderKind::UnusedCopy,
            Holds::Other => FolderKind::Other,
        }
    }

    /// Why data_use_home refuses such a folder, in Chinese; None for one it takes, also with empty_ok only.
    pub fn why(&self) -> Option<String> {
        let why = match self {
            Holds::Missing | Holds::Empty | Holds::AppData | Holds::UnfinishedBuild(_) => return None,
            Holds::PythonData => PYTHON_DATA.to_string(),
            Holds::Incomplete(Incomplete::Older) => {
                "这里的数据格式旧了，桌面版读不了：请重新导出，或者选一个空文件夹重新建库".to_string()
            }
            Holds::Incomplete(Incomplete::Newer) => {
                "这里的数据是更新的桌面版写的，这个版本打不开：请先更新桌面版".to_string()
            }
            Holds::Incomplete(Incomplete::Missing { files, version }) => format!(
                "这里的数据缺了 {files} 个文件（版本 {version}），打不开：请先从备份恢复缺的文件；确定不要这些数据，就选一个空文件夹重新建库"
            ),
            Holds::Incomplete(Incomplete::Unreadable) => {
                "这里的数据版本记录读不出来，打不开：请先从备份恢复数据；确定不要这些数据，就选一个空文件夹重新建库".to_string()
            }
            Holds::Incomplete(Incomplete::NoManifest) => {
                "这里有数据，但是 manifest.json 不见了，打不开：请先从备份恢复 manifest.json；确定不要这些数据，就选一个空文件夹重新建库".to_string()
            }
            Holds::Incomplete(Incomplete::DamagedManifest) => {
                "这里有数据，但是 manifest.json 坏了，打不开：请先从备份恢复 manifest.json；确定不要这些数据，就选一个空文件夹重新建库".to_string()
            }
            Holds::Incomplete(Incomplete::NoRecords) => {
                "这里有数据文件，但没有版本记录，打不开：有备份的话，请先恢复 manifest.json 和 versions 文件夹；没有就选一个空文件夹重新建库".to_string()
            }
            Holds::UnfinishedCopy(from) => {
                let from = from.display();
                format!(
                    "上次换位置没有做完，这里的数据不全，还不能用；原来的数据在 {from}。把 {from} 的数据再换到这里一次，就会接着做；不要了，可以自己删掉这个文件夹"
                )
            }
            Holds::Other => "这个文件夹里有别的文件，没有 WeQuant 数据：请选一个空文件夹，或者新建一个".to_string(),
        };
        Some(why)
    }
}

/// Why a path names no folder.
#[derive(Debug)]
pub enum NoFolder {
    /// Windows takes no folder of this name, a part of the path.
    Name(String, BadName),
    System(io::Error),
}

impl NoFolder {
    /// Why and what to do, in Chinese; None for the system's own error.
    pub fn hint(&self) -> Option<String> {
        match self {
            NoFolder::Name(name, BadName::Character) => Some(format!(
                "“{name}” 不能用作文件夹名：含有系统不许用的字符。请换一个文件夹"
            )),
            NoFolder::Name(name, BadName::Device) => {
                Some(format!("“{name}” 是系统保留的名字，不能用作文件夹名。请换一个文件夹"))
            }
            NoFolder::System(_) => None,
        }
    }
}

impl fmt::Display for NoFolder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NoFolder::Name(name, BadName::Character) => {
                write!(f, "{name:?} cannot name a folder: it has a character Windows forbids")
            }
            NoFolder::Name(name, BadName::Device) => write!(f, "{name:?} cannot name a folder: Windows keeps it"),
            NoFolder::System(error) => write!(f, "{error}"),
        }
    }
}

/// path as every data root is written (Python's paths.absolute): ~ expanded, absolute, "." and ".." resolved by name,
/// no separator at the end. Symbolic links stay as they are, and Windows paths get no \\?\ (canonicalize adds it).
pub fn normalized(path: &Path) -> Result<PathBuf, NoFolder> {
    if cfg!(windows) {
        check_names(path)?; // before absolute, which may make D:\NUL the device \\.\NUL
    }
    let whole = std::path::absolute(expanded(path)).map_err(NoFolder::System)?;
    Ok(lexical(&whole))
}

/// Refuses a part Windows takes as no name, which it would read as another place (c:x is a stream x of the file c) or
/// find missing until it is made. A dot or a blank at a name's end is no reason, unlike in an export's file name: the
/// folder is the one without it, as Python's abspath writes it.
fn check_names(path: &Path) -> Result<(), NoFolder> {
    for part in path.components() {
        let Component::Normal(name) = part else { continue };
        let name = name.to_string_lossy();
        if let Some(why) = bad_on_windows(name.trim_end_matches(['.', ' '])) {
            return Err(NoFolder::Name(name.into_owned(), why));
        }
    }
    Ok(())
}

/// path with a leading ~ (alone, or followed by a separator) as the user's home folder.
fn expanded(path: &Path) -> PathBuf {
    match (path.strip_prefix("~"), std::env::home_dir()) {
        (Ok(rest), Some(home)) => joined(home.components().chain(rest.components())),
        _ => path.to_path_buf(),
    }
}

/// The protected folder that folder is or is inside of: compared part by part (io.x2 is not inside io.x), without
/// case on Windows, whose paths ignore it.
pub fn protected<'a>(folder: &Path, protected: &'a [PathBuf]) -> Option<&'a Path> {
    protected
        .iter()
        .find(|outer| within(folder, outer, cfg!(windows)))
        .map(PathBuf::as_path)
}

fn within(inner: &Path, outer: &Path, fold_case: bool) -> bool {
    parts(inner, fold_case).starts_with(&parts(outer, fold_case))
}

/// Whether both name one folder, as [`protected`] compares them: D:\Data is d:\data, as a user may choose it later.
pub(crate) fn same(one: &str, other: &str) -> bool {
    let [one, other] = [one, other].map(|path| parts(Path::new(path), cfg!(windows)));
    one == other
}

fn parts(path: &Path, fold_case: bool) -> Vec<String> {
    lexical(path)
        .components()
        .map(|c| {
            let part = c.as_os_str().to_string_lossy();
            if fold_case {
                part.to_lowercase()
            } else {
                part.into_owned()
            }
        })
        .collect()
}

/// Why it cannot be told what a folder holds.
#[derive(Debug)]
pub enum Untold {
    /// The system's error for the folder; NotADirectory for a file.
    Folder(io::Error),
    /// One of the files that tell does not read now.
    File(PathBuf, io::Error),
}

impl From<io::Error> for Untold {
    fn from(error: io::Error) -> Untold {
        Untold::Folder(error)
    }
}

/// What folder holds.
pub fn holds(folder: &Path) -> Result<Holds, Untold> {
    match fs::metadata(folder) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Holds::Missing),
        Err(e) => return Err(e.into()),
        Ok(found) if !found.is_dir() => return Err(io::Error::from(io::ErrorKind::NotADirectory).into()),
        Ok(_) => {}
    }
    if wq_store::is_blank(folder)? {
        return Ok(Holds::Empty);
    }
    let manifest = folder.join("manifest.json");
    if manifest.is_file() {
        return Ok(of_manifest(folder, &fs::read(&manifest)?));
    }
    match copy_of(folder) {
        Ok(Some(from)) => return Ok(Holds::UnfinishedCopy(from)),
        Err(wq_store::Error::Io { path, source }) => return Err(Untold::File(path, source)),
        Ok(None) | Err(_) => {} // a damaged mark: what else is there tells
    }
    if python_versions(folder) {
        return Ok(Holds::PythonData);
    }
    match unfinished(folder) {
        Ok(Some(found)) => return Ok(Holds::UnfinishedBuild(Before::of(folder, &found))),
        Ok(None) => {}
        Err(wq_store::Error::Io { path, source }) => return Err(Untold::File(path, source)),
        Err(wq_store::Error::OtherFormat { found, reads, .. }) => {
            let why = stale(found, reads).unwrap_or(Incomplete::Unreadable);
            return Ok(Holds::Incomplete(why));
        }
        Err(_) => return Ok(Holds::Incomplete(Incomplete::Unreadable)),
    }
    if wq_store::has_versions(folder) {
        return Ok(Holds::Incomplete(Incomplete::NoManifest));
    }
    if wq_store::has_data_files(folder) {
        return Ok(Holds::Incomplete(Incomplete::NoRecords));
    }
    Ok(Holds::Other)
}

/// The Python version's manifest always lists its tables; the App's names its format instead.
fn of_manifest(folder: &Path, text: &[u8]) -> Holds {
    let Ok(Value::Object(head)) = serde_json::from_slice(text) else {
        return damaged_manifest(folder);
    };
    if head.contains_key("tables") {
        return Holds::PythonData;
    }
    match head.get("format").and_then(Value::as_u64) {
        Some(format) => app_data(folder, format),
        None => damaged_manifest(folder),
    }
}

/// What a manifest.json that is damaged leaves: with version files, data that they may give back.
fn damaged_manifest(folder: &Path) -> Holds {
    Holds::Incomplete(match wq_store::has_versions(folder) {
        true => Incomplete::DamagedManifest,
        false => Incomplete::Unreadable,
    })
}

/// The Python version's kept versions without a current manifest (relocate.is_data_root).
fn python_versions(folder: &Path) -> bool {
    fs::read_dir(folder.join("manifests")).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with("manifest.v") && name.ends_with(".json")
        })
    })
}

/// The App's data with a manifest of that format: complete when the current version opens and all its files are
/// there.
fn app_data(folder: &Path, format: u64) -> Holds {
    if let Some(stale) = stale(format, MANIFEST_FORMAT) {
        return Holds::Incomplete(stale);
    }
    let Ok(Some(manifest)) = wq_store::read_manifest(folder) else {
        return damaged_manifest(folder);
    };
    let version_file = folder.join("versions").join(format!("{}.json", manifest.current));
    let format = fs::read(&version_file)
        .ok()
        .and_then(|text| serde_json::from_slice::<Value>(&text).ok())
        .and_then(|doc| doc.get("format").and_then(Value::as_u64));
    if let Some(stale) = format.and_then(|format| stale(format, VERSION_FORMAT)) {
        return Holds::Incomplete(stale);
    }
    let Ok(version) = wq_store::read_version(folder, manifest.current) else {
        return Holds::Incomplete(Incomplete::Unreadable);
    };
    let files = version
        .all_files()
        .iter()
        .filter(|(path, ..)| !folder.join(path).is_file())
        .count();
    if files > 0 {
        return Holds::Incomplete(Incomplete::Missing {
            files,
            version: manifest.current,
        });
    }
    Holds::AppData
}

fn stale(found: u64, reads: u32) -> Option<Incomplete> {
    match found.cmp(&u64::from(reads)) {
        std::cmp::Ordering::Less => Some(Incomplete::Older),
        std::cmp::Ordering::Greater => Some(Incomplete::Newer),
        std::cmp::Ordering::Equal => None,
    }
}

/// The bytes of every file under folder; symbolic links are not followed, nor counted.
pub fn data_bytes(folder: &Path) -> io::Result<u64> {
    let mut total = 0;
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            total += data_bytes(&entry.path())?;
        } else if kind.is_file() {
            total += entry.metadata()?.len();
        }
    }
    Ok(total)
}

/// Whether folder holds a folder (false for one that is missing or cannot be read).
pub fn has_dirs(folder: &Path) -> bool {
    fs::read_dir(folder).is_ok_and(|entries| entries.flatten().any(|entry| entry.path().is_dir()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_compared_part_by_part() {
        let outer = Path::new("/home/a/.config/io.x");
        assert!(within(Path::new("/home/a/.config/io.x"), outer, false));
        assert!(within(Path::new("/home/a/.config/io.x/data"), outer, false));
        assert!(!within(Path::new("/home/a/.config/io.x2"), outer, false));
        assert!(!within(Path::new("/home/a/.config"), outer, false));
    }

    #[test]
    fn one_folder_is_known_however_it_is_written() {
        for written in ["/home/a/data/", "/home/a/./data", "/home/b/../a/data/."] {
            assert!(same(written, "/home/a/data"), "{written}");
        }
        for other in ["/home/a/data2", "/home/a", "/home/a/data/raw"] {
            assert!(!same(other, "/home/a/data"), "{other}");
        }
        for (one, other) in [("/home/a/Data", "/home/a/data"), (r"D:\a/data", r"d:\a\data")] {
            assert_eq!(same(one, other), cfg!(windows), "{one}");
        }
    }

    #[test]
    fn case_is_ignored_where_paths_ignore_it() {
        let outer = Path::new("/Home/A/.config/IO.X");
        assert!(within(Path::new("/home/a/.config/io.x/data"), outer, true));
        assert!(!within(Path::new("/home/a/.config/io.x/data"), outer, false));
        assert!(!within(Path::new("/home/a/.config/io.x2"), outer, true));
    }

    /// c:x is no path on drive C there, which would lead out of the folder it is in.
    #[cfg(windows)]
    #[test]
    fn a_part_like_a_drive_is_inside_the_folder_before_it() {
        assert!(within(Path::new(r"D:\own\c:x"), Path::new(r"D:\own"), true));
        assert!(within(Path::new(r"D:\own\c:x\..\data"), Path::new(r"D:\own"), true));
    }

    #[test]
    fn a_name_windows_does_not_take_is_found_among_a_path_s_parts() {
        for (path, name, why) in [
            ("data/c:x", "c:x", BadName::Character),
            (
                "own::$INDEX_ALLOCATION/data",
                "own::$INDEX_ALLOCATION",
                BadName::Character,
            ),
            ("~/a?", "a?", BadName::Character),
            ("NUL", "NUL", BadName::Device),
            ("com1.old/data", "com1.old", BadName::Device),
            ("data/nul .", "nul .", BadName::Device),
        ] {
            let Err(NoFolder::Name(found, reason)) = check_names(Path::new(path)) else {
                panic!("{path} is taken");
            };
            assert_eq!((found.as_str(), reason), (name, why), "{path}");
        }
        for path in ["data.", "data ", "./../data", "nullable", "com10", "数据 (2)"] {
            check_names(Path::new(path)).unwrap();
        }
    }

    /// Only names are looked at, not what comes before them; an end of dots or blanks goes, as in Python's abspath.
    #[cfg(windows)]
    #[test]
    fn a_path_windows_takes_is_kept() {
        for (given, found) in [
            (r"\\?\D:\data", r"\\?\D:\data"),
            (r"\\server\share\data", r"\\server\share\data"),
            (r"D:\data.", r"D:\data"),
            (r"D:\data ", r"D:\data"),
            (r"D:/data\.\", r"D:\data"),
        ] {
            assert_eq!(normalized(Path::new(given)).unwrap().to_str(), Some(found), "{given}");
        }
    }
}
