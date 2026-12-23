//! Cleaning up: removing what no kept or still-read version needs. The whole list is settled before the first file
//! goes, so whatever stops a clean-up leaves every file; and only files in the data directory's own folders, never
//! behind a link, and of a name WeQuant gives are on it.

use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::check::{CHECKS, check_path};
use crate::error::{At, Error, Result};
use crate::lock::{READERS, Unread, WRITE_LOCK, WriteLock, is_being_written, reader_path, unread};
use crate::read::{MANIFEST, VERSIONS, read_manifest, read_version, version_path};
use crate::version::Manifest;

pub(crate) const TMP: &str = "tmp";
/// The folders data files live in.
pub(crate) const DATA_DIRS: [&str; 4] = ["axis", "grid", "meta", "issues"];

/// What garbage collection removed and what it had to leave.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Collected {
    pub versions: Vec<u64>,
    /// Data files.
    pub files: Vec<String>,
    /// Half-written files, and check records and reader files of versions gone.
    pub others: Vec<String>,
    /// Versions no longer kept that a reader still holds; their files stay until it lets go.
    pub held: Vec<u64>,
    /// Files the system would not delete (Windows: still mapped).
    pub busy: Vec<String>,
}

impl Collected {
    /// How many files went.
    pub fn count(&self) -> usize {
        self.versions.len() + self.files.len() + self.others.len()
    }
}

/// The bytes on disk of a data directory's data files, and what a clean-up would remove.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    /// Of the current version.
    pub current: u64,
    /// Of the other versions kept, and of those a reader still holds, beside the current one's.
    pub others: u64,
    /// The files [`removable`] lists, each with its bytes, also where it refuses as a data file is missing; none behind
    /// a link or without a version.
    pub free: Vec<(String, u64)>,
}

/// The files [`gc`] would remove now, relative to root, from the same list; refused where gc is. It writes nothing and
/// takes no lock: what a writer at work has not committed yet is on it.
pub fn removable(root: impl AsRef<Path>) -> Result<Vec<String>> {
    let root = root.as_ref();
    looked_again(|| match sound(root) {
        // a first build at work: its version comes last
        Err(Error::NoRecords { .. }) if is_being_written(root) => Err(Error::Locked {
            path: root.join(WRITE_LOCK),
        }),
        found => Ok(found?.1.files(root)),
    })
}

/// How much root's data takes and what a clean-up would free. It writes nothing and takes no lock.
pub fn usage(root: impl AsRef<Path>) -> Result<Usage> {
    looked_again(|| usage_now(root.as_ref()))
}

/// What look finds, asked again where a commit's clean-up removed a version in between.
pub(crate) fn looked_again<T>(look: impl Fn() -> Result<T>) -> Result<T> {
    for _ in 0..5 {
        match look() {
            Err(Error::Io { source, .. }) if source.kind() == ErrorKind::NotFound => {}
            found => return found,
        }
    }
    look()
}

fn usage_now(root: &Path) -> Result<Usage> {
    let manifest = read_manifest(root)?;
    let found = Leftovers::find(root, manifest.as_ref(), false)?;
    let free = match in_place(root).and_then(|()| found.recorded(root, manifest.as_ref())) {
        Ok(()) => found.files(root),
        Err(Error::Linked { .. } | Error::NoRecords { .. }) => Vec::new(),
        Err(error) => return Err(error),
    };
    let current = match &manifest {
        Some(manifest) => files_of(root, manifest.current)?.into_iter().collect(),
        None => BTreeSet::new(),
    };
    let bytes = |rel: &String| fs::metadata(root.join(rel)).map_or(0, |file| file.len());
    Ok(Usage {
        current: current.iter().map(bytes).sum(),
        others: found.referenced.difference(&current).map(bytes).sum(),
        free: free.into_iter().map(|rel| (rel.clone(), bytes(&rel))).collect(),
    })
}

/// Remove, under the write lock, what no kept or still-read version needs; nothing where the data needs a repair.
pub fn gc(root: impl AsRef<Path>) -> Result<Collected> {
    let root = root.as_ref();
    let _lock = WriteLock::acquire(root, Duration::ZERO)?;
    let (manifest, _) = sound(root)?;
    collect(root, manifest.as_ref())
}

/// The manifest and what a clean-up would remove, of data that needs no repair: whoever repairs it may need just those
/// files. A commit cleans up without asking, or a damaged old version would stop every update, and what an interrupted
/// first build left the next one.
fn sound(root: &Path) -> Result<(Option<Manifest>, Leftovers)> {
    in_place(root)?;
    let manifest = read_manifest(root)?;
    let found = Leftovers::find(root, manifest.as_ref(), false)?;
    found.recorded(root, manifest.as_ref())?;
    whole(root, manifest.as_ref())?;
    Ok((manifest, found))
}

/// ErrorKind::NotFound where a data file of a version that stays is gone, or no file.
fn whole(root: &Path, manifest: Option<&Manifest>) -> Result<()> {
    for id in manifest.map(Manifest::kept).unwrap_or_default() {
        for rel in files_of(root, id)? {
            let path = root.join(rel);
            if !fs::metadata(&path).at(&path)?.is_file() {
                return Err(ErrorKind::NotFound.into()).at(&path);
            }
        }
    }
    Ok(())
}

/// Garbage collection; the caller holds the write lock. Versions no role of the manifest keeps (current, previous,
/// the marked ones) are dropped once no reader holds them, with their check records; data files no remaining version
/// references, and leftover temporary files, go.
pub(crate) fn collect(root: &Path, manifest: Option<&Manifest>) -> Result<Collected> {
    in_place(root)?;
    Ok(Leftovers::find(root, manifest, true)?.remove(root))
}

/// The clean-up before a commit writes: as [`collect`], but where a version that stays does not read nothing goes and
/// the commit goes on, or one damaged old version would stop every update. Before the first version no data file goes:
/// its records may be lost, and those a first build left are used again.
pub(crate) fn collect_if_listed(root: &Path, manifest: Option<&Manifest>) -> Result<()> {
    in_place(root)?;
    match Leftovers::find(root, manifest, true) {
        Ok(mut found) => {
            if manifest.is_none() {
                found.data.clear();
            }
            found.remove(root);
        }
        Err(Unsettled::Unlisted(_)) => {}
        Err(Unsettled::Other(error)) => return Err(error),
    }
    Ok(())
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

/// Whether root holds nothing, or only what a writer that ended before its first file leaves: its lock and tmp/.
pub fn is_blank(root: &Path) -> std::io::Result<bool> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let leftover = if entry.file_name() == TMP && entry.file_type()?.is_dir() {
            let files = fs::read_dir(entry.path())?.collect::<std::io::Result<Vec<_>>>()?;
            files
                .iter()
                .all(|file| file.file_name().to_str().is_some_and(is_temporary))
        } else {
            entry.file_name() == WRITE_LOCK
        };
        if !leftover {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether root holds version files, with a manifest.json or without.
pub fn has_versions(root: &Path) -> bool {
    version_ids(root).is_ok_and(|ids| !ids.is_empty())
}

/// Whether root holds data files, whether or not a version lists them.
pub fn has_data_files(root: &Path) -> bool {
    data_files(root).is_ok_and(|files| !files.is_empty())
}

/// The error for a data directory without manifest.json: NoManifest when it holds versions, else NoVersion.
pub(crate) fn uncommitted(root: &Path) -> Error {
    match has_versions(root) {
        true => Error::NoManifest { root: root.into() },
        false => Error::NoVersion {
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

/// Why what to remove cannot be told.
enum Unsettled {
    /// A version that stays does not read: without its file list nothing is safe to delete.
    Unlisted(Error),
    Other(Error),
}

impl From<Error> for Unsettled {
    fn from(error: Error) -> Unsettled {
        Unsettled::Other(error)
    }
}

impl From<Unsettled> for Error {
    fn from(why: Unsettled) -> Error {
        match why {
            Unsettled::Unlisted(error) | Unsettled::Other(error) => error,
        }
    }
}

/// Everything a clean-up removes.
struct Leftovers {
    versions: Vec<Dropped>,
    /// Data files no version that stays references.
    data: Vec<String>,
    temporary: Vec<PathBuf>,
    /// Versions dropped now or gone before, for their reader files.
    readers: Vec<Unread>,
    checks: Vec<u64>,
    held: Vec<u64>,
    /// The data files of every version that stays.
    referenced: BTreeSet<String>,
}

impl Leftovers {
    /// To delete them, each version dropped stays locked against new readers; only to look, nothing is written.
    fn find(root: &Path, manifest: Option<&Manifest>, to_delete: bool) -> std::result::Result<Leftovers, Unsettled> {
        let on_disk = version_ids(root)?;
        let kept = match manifest {
            Some(manifest) => manifest.kept(),
            None if on_disk.is_empty() => BTreeSet::new(),
            None => return Err(Error::NoManifest { root: root.into() }.into()),
        };
        let listed = |id| files_of(root, id).map_err(Unsettled::Unlisted);
        let mut referenced = BTreeSet::new();
        for &id in &kept {
            referenced.extend(listed(id)?);
        }
        let (mut versions, mut readers, mut held) = (Vec::new(), Vec::new(), Vec::new());
        for id in on_disk.iter().copied().filter(|id| !kept.contains(id)) {
            if let Some(unread) = unread(root, id, to_delete)? {
                readers.push(unread);
                let files = files_of(root, id).unwrap_or_default();
                versions.push(Dropped { id, files });
            } else {
                referenced.extend(listed(id)?);
                held.push(id);
            }
        }
        for id in ids(&root.join(READERS), ".lock")? {
            if !kept.contains(&id)
                && !on_disk.contains(&id)
                && let Some(unread) = unread(root, id, to_delete)?
            {
                readers.push(unread);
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
            referenced,
        })
    }

    /// Error::NoRecords where data files are there without a manifest, so without a version: all of them would go.
    fn recorded(&self, root: &Path, manifest: Option<&Manifest>) -> Result<()> {
        match manifest.is_none() && !self.data.is_empty() {
            true => Err(Error::NoRecords { root: root.into() }),
            false => Ok(()),
        }
    }

    /// Every file on the list, relative to root.
    fn files(&self, root: &Path) -> Vec<String> {
        let versions = self.versions.iter().map(|version| version_path(root, version.id));
        let checks = self.checks.iter().map(|&id| check_path(root, id));
        let readers = self.readers.iter().filter(|unread| unread.had_file);
        let others = checks.chain(readers.map(|unread| reader_path(root, unread.id)));
        let rel = |path: PathBuf| relative(root, &path);
        let mut files: Vec<String> = versions.map(rel).chain(self.data.iter().cloned()).collect();
        files.extend(self.temporary.iter().cloned().chain(others).map(rel));
        files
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
        let checks = self.checks.iter().map(|&id| check_path(root, id));
        for path in self.temporary.into_iter().chain(checks) {
            if remove(root, &path, &mut out) {
                out.others.push(relative(root, &path));
            }
        }
        // While its version file is there a reader may still come, and must find the file this clean-up locks.
        for unread in self.readers {
            let path = reader_path(root, unread.id);
            if !version_path(root, unread.id).exists() && remove(root, &path, &mut out) && unread.had_file {
                out.others.push(relative(root, &path));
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
