//! Cleaning up: removing what no kept or still-read version needs. The whole list is settled before the first file
//! goes, so whatever stops a clean-up leaves every file; and only files in the data directory's own folders, never
//! behind a link, and of a name WeQuant gives are on it.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::check::{CHECKS, check_path};
use crate::error::{At, Error, Result};
use crate::lock::{READERS, WriteLock, reader_path, try_unread};
use crate::read::{MANIFEST, VERSIONS, read_manifest, read_version, version_path};
use crate::version::Manifest;

pub(crate) const TMP: &str = "tmp";
/// The folders data files live in.
pub(crate) const DATA_DIRS: [&str; 4] = ["axis", "grid", "meta", "issues"];

/// What garbage collection removed and what it had to leave.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Collected {
    pub versions: Vec<u64>,
    pub files: Vec<String>,
    /// Versions no longer kept that a reader still holds; their files stay until it lets go.
    pub held: Vec<u64>,
    /// Files the system would not delete (Windows: still mapped).
    pub busy: Vec<String>,
}

/// Remove, under the write lock, what no kept or still-read version needs.
pub fn gc(root: impl AsRef<Path>) -> Result<Collected> {
    let root = root.as_ref();
    let _lock = WriteLock::acquire(root, Duration::ZERO)?;
    let manifest = read_manifest(root)?;
    collect(root, manifest.as_ref())
}

/// Garbage collection; the caller holds the write lock. Versions no role of the manifest keeps (current, previous,
/// the marked ones) are dropped once no reader holds them, with their check records; data files no remaining version
/// references, and leftover temporary files, go.
pub(crate) fn collect(root: &Path, manifest: Option<&Manifest>) -> Result<Collected> {
    in_place(root)?;
    Ok(Leftovers::find(root, manifest)?.remove(root))
}

/// Error::Linked when manifest.json or a folder WeQuant writes to is a link (on Windows a junction too): such a data
/// directory can be read, never written or cleaned up, as Python's (Store._guard). The directory itself may be one.
/// Every writer asks this once it holds the write lock.
pub(crate) fn in_place(root: &Path) -> Result<()> {
    for name in [MANIFEST, VERSIONS, CHECKS, READERS, TMP].into_iter().chain(DATA_DIRS) {
        let path = root.join(name);
        match fs::symlink_metadata(&path) {
            Ok(found) if found.is_symlink() => return Err(Error::Linked { path }),
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error).at(&path),
            _ => {}
        }
    }
    Ok(())
}

/// The error for a data directory without manifest.json: NoManifest when it holds versions, else NoVersion.
pub(crate) fn uncommitted(root: &Path) -> Error {
    match version_ids(root) {
        Ok(ids) if !ids.is_empty() => Error::NoManifest { root: root.into() },
        _ => Error::NoVersion {
            root: root.into(),
            message: "nothing committed".into(),
        },
    }
}

/// A version no role keeps and no reader holds.
struct Dropped {
    id: u64,
    files: Vec<String>,
}

/// Everything a clean-up removes.
struct Leftovers {
    versions: Vec<Dropped>,
    /// Data files no version that stays references.
    data: Vec<String>,
    temporary: Vec<PathBuf>,
    /// Reader files of versions dropped now or gone before, each locked: no reader holds them.
    readers: Vec<(u64, File)>,
    checks: Vec<u64>,
    held: Vec<u64>,
}

impl Leftovers {
    fn find(root: &Path, manifest: Option<&Manifest>) -> Result<Leftovers> {
        let on_disk = version_ids(root)?;
        let kept = match manifest {
            Some(manifest) => manifest.kept(),
            None if on_disk.is_empty() => BTreeSet::new(),
            None => return Err(Error::NoManifest { root: root.into() }),
        };
        // A version that stays but does not read stops the clean-up: without its file list nothing is safe to delete.
        let mut referenced = BTreeSet::new();
        for &id in &kept {
            referenced.extend(files_of(root, id)?);
        }
        let (mut versions, mut readers, mut held) = (Vec::new(), Vec::new(), Vec::new());
        for id in on_disk.iter().copied().filter(|id| !kept.contains(id)) {
            if let Some(lock) = try_unread(root, id)? {
                readers.push((id, lock));
                let files = files_of(root, id).unwrap_or_default();
                versions.push(Dropped { id, files });
            } else {
                referenced.extend(files_of(root, id)?);
                held.push(id);
            }
        }
        for id in ids(&root.join(READERS), ".lock")? {
            if !kept.contains(&id)
                && !on_disk.contains(&id)
                && let Some(lock) = try_unread(root, id)?
            {
                readers.push((id, lock));
            }
        }
        let checks = ids(&root.join(CHECKS), ".json")?;
        Ok(Leftovers {
            versions,
            data: data_files(root)?
                .into_iter()
                .filter(|f| !referenced.contains(f))
                .collect(),
            temporary: temporary_files(root)?,
            readers,
            checks: checks
                .into_iter()
                .filter(|id| !kept.contains(id) && !held.contains(id))
                .collect(),
            held,
        })
    }

    /// The version files go first: a crash after this leaves only files no version references, removed next time. One
    /// that cannot be deleted keeps its files.
    fn remove(self, root: &Path) -> Collected {
        let mut out = Collected {
            held: self.held,
            ..Collected::default()
        };
        let mut spared = BTreeSet::new();
        for version in self.versions {
            if remove(root, &version_path(root, version.id), &mut out) {
                out.versions.push(version.id);
            } else {
                spared.extend(version.files);
            }
        }
        for rel in self.data {
            if !spared.contains(&rel) && remove(root, &root.join(&rel), &mut out) {
                out.files.push(rel);
            }
        }
        for path in self.temporary {
            remove(root, &path, &mut out);
        }
        for id in self.checks {
            remove(root, &check_path(root, id), &mut out);
        }
        // While its version file is there a reader may still come, and must find the file this clean-up locks.
        for (id, _lock) in self.readers {
            if !version_path(root, id).exists() {
                remove(root, &reader_path(root, id), &mut out);
            }
        }
        out
    }
}

fn files_of(root: &Path, id: u64) -> Result<Vec<String>> {
    let doc = read_version(root, id)?;
    Ok(doc.all_files().into_iter().map(|file| file.0.to_string()).collect())
}

/// Delete one file; false (and noted as busy) when the system refuses, as Windows does for a mapped file: the next
/// clean-up tries again.
fn remove(root: &Path, path: &Path, out: &mut Collected) -> bool {
    #[cfg(test)]
    if crate::tests::died() {
        return false;
    }
    match fs::remove_file(path) {
        Ok(()) => true,
        Err(error) if error.kind() == ErrorKind::NotFound => false,
        Err(_) => {
            out.busy.push(relative(root, path));
            false
        }
    }
}

/// The ids of versions/<id>.json files.
pub(crate) fn version_ids(root: &Path) -> Result<Vec<u64>> {
    ids(&root.join(VERSIONS), ".json")
}

/// The ids of the files <id><extension> directly in folder, ascending.
fn ids(folder: &Path, extension: &str) -> Result<Vec<u64>> {
    let mut ids: Vec<u64> = names(folder)?
        .iter()
        .filter_map(|name| id_of(name, extension))
        .collect();
    ids.sort_unstable();
    Ok(ids)
}

/// The id of a file named as WeQuant names a version's: 7.json, not 07.json or +7.json.
pub(crate) fn id_of(name: &str, extension: &str) -> Option<u64> {
    let stem = name.strip_suffix(extension)?;
    stem.parse().ok().filter(|id: &u64| id.to_string() == stem)
}

/// The names of the files directly in folder that are Unicode; none when it does not exist.
fn names(folder: &Path) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in entries(folder)? {
        if !entry.file_type().at(&entry.path())?.is_dir() {
            names.extend(entry.file_name().into_string());
        }
    }
    Ok(names)
}

/// The data files of root named as WeQuant names them, relative to it.
fn data_files(root: &Path) -> Result<Vec<String>> {
    let mut found = Vec::new();
    for folder in DATA_DIRS {
        let files = files_under(&root.join(folder))?;
        found.extend(
            files
                .iter()
                .map(|path| relative(root, path))
                .filter(|rel| is_data_file(rel)),
        );
    }
    Ok(found)
}

/// Whether rel is where WeQuant puts a data file: its content's sha256 at the name's end, in the folder of its kind.
pub(crate) fn is_data_file(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    let (name, extensions): (&str, &[&str]) = match parts[..] {
        ["axis", name] | ["grid", _, name] => (name, &[".bin"]),
        ["meta", name] => (name, &[".bin", ".json"]),
        ["issues", name] => return name.strip_suffix(".jsonl").is_some_and(is_sha256),
        _ => return false,
    };
    let stem = extensions.iter().find_map(|extension| name.strip_suffix(extension));
    stem.and_then(|stem| stem.rsplit_once('.'))
        .is_some_and(|(role, digest)| !role.is_empty() && is_sha256(digest))
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64 && is_hex(text)
}

fn is_hex(text: &str) -> bool {
    text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn temporary_files(root: &Path) -> Result<Vec<PathBuf>> {
    let folder = root.join(TMP);
    let names = names(&folder)?;
    Ok(names
        .iter()
        .filter(|name| is_temporary(name))
        .map(|name| folder.join(name))
        .collect())
}

/// Whether name is a half-written file's: <process>-<number>-<time>.tmp, or <process>-py-<random>.tmp from the
/// exporter (tools/app_export).
pub(crate) fn is_temporary(name: &str) -> bool {
    let parts: Vec<&str> = name.strip_suffix(".tmp").unwrap_or_default().split('-').collect();
    let number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    match parts[..] {
        [process, "py", random] => number(process) && !random.is_empty() && is_hex(random),
        [process, count, time] => number(process) && number(count) && number(time),
        _ => false,
    }
}

/// Every file below dir, recursively, a link as the file it is; none when dir does not exist.
pub(crate) fn files_under(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for entry in entries(dir)? {
        let path = entry.path();
        if entry.file_type().at(&path)?.is_dir() {
            out.extend(files_under(&path)?);
        } else {
            out.push(path);
        }
    }
    out.sort();
    Ok(out)
}

/// What is directly in folder; nothing when it does not exist.
fn entries(folder: &Path) -> Result<Vec<fs::DirEntry>> {
    match fs::read_dir(folder) {
        Ok(entries) => entries.collect::<std::io::Result<_>>().at(folder),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error).at(folder),
    }
}

/// path relative to root with / separators: the form version files use.
pub(crate) fn relative(root: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}
