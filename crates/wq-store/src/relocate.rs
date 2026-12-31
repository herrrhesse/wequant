//! Moving or copying a data directory to another place (docs/app-format.md, 换位置). A copy is marked until it is used,
//! and manifest.json comes last, once every file of it was read back and is the same; only then is the data used from
//! there, and only after that does a move delete the old files. Cut short anywhere, one of the two places is whole and
//! the one in use, and a copy to the same folder goes on.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs::{self, File, FileTimes, Metadata, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::clean::{DATA_DIRS, TMP, id_of, is_blank, is_temporary, relative};
use crate::error::{At, Error, Result, format_error};
use crate::lock::{READERS, WRITE_LOCK, WriteLock};
use crate::read::{MANIFEST, VERSIONS, parse_format};
use crate::record::RUNS;
use crate::write::{sync_dir, write_atomic};

mod old_place;

pub use old_place::{Left, Why, bring_along, end_move, left_behind};
use old_place::{remove_bare, take_away};

/// In a folder that a copy goes into, until the data is used from there: what has it can be copied over.
pub const MARK: &str = "relocating.json";
const MARK_FORMAT: u32 = 1;
/// What is saved without the write lock, at any time: it is copied last, while nothing is saved.
const SAVED: [&str; 5] = ["strategies", "pools", "overrides", "settings.json", RUNS];
/// Of [`SAVED`], what may be gigabytes: it is copied with the data, and while nothing is saved only what came since.
const LARGE: [&str; 1] = [RUNS];
/// Beside [`DATA_DIRS`] and [`SAVED`], what WeQuant writes.
const WRITTEN: [&str; 6] = [
    VERSIONS,
    "checks",
    "raw",
    "build.json",
    "trading_days.json",
    "absent_rows.json",
];
/// What a data directory has that is written with the lock, the most telling first: what is saved without it can be at
/// a place that the data has left.
const TELLING: [&str; 7] = [MANIFEST, VERSIONS, "build.json", "axis", "grid", "meta", "issues"];
/// Bytes copied or compared between two looks at the host.
const CHUNK: usize = 1 << 20;

/// Whoever moves the data: it shows how far the copy is, holds saves back and knows which place is in use.
pub trait Host {
    /// Called before files are copied, with the bytes that are not there yet; false stops as [`Host::going_on`] does.
    fn has_room(&mut self, bytes: u64) -> bool;

    /// Called after every piece of a file; false stops the copy.
    fn going_on(&mut self, step: Step) -> bool;

    /// Asked where it stopped or failed: whether what was copied stays, marked, for the next copy to go on with; else
    /// it goes.
    fn keeps_copy(&mut self) -> bool;

    /// Hold saves back, note where the data goes, do last, and use the new place from then on where it answers true,
    /// with saves held back until [`Host::let_in`]; else forget the note. Both are on the disk before the next step:
    /// last gives the folder its new name, and after an answer of true a move deletes the old files. An error says that
    /// the old place is still the one in use. What is cut short in between is told by [`whereabouts`].
    fn switch(&mut self, last: &mut dyn FnMut() -> Result<bool>) -> Result<bool>;

    /// Nothing is written over at the new place any more: saves go on there.
    fn let_in(&mut self);
}

/// Bytes so far, of [`size`]'s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Copied(u64),
    Compared(u64),
}

/// Why data cannot be put in a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Obstacle {
    /// The two are the same folder, or one is inside the other.
    Inside,
    /// It holds files, and is no unfinished copy of this data.
    NotEmpty,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relocated {
    pub files: usize,
    pub bytes: u64,
    /// The folder has another place now, and nothing was copied.
    pub renamed: bool,
    /// Of a move: the files still at the old place.
    pub left_behind: Vec<Left>,
}

/// A file as a folder lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Found {
    bytes: u64,
    modified: Option<SystemTime>,
}

struct Taken {
    found: Found,
    sha256: [u8; 32],
}

#[derive(Serialize, Deserialize)]
struct Mark {
    format: u32,
    from: PathBuf,
}

/// Put the data directory from in to, a new or empty folder or an unfinished copy of it: moving, by its name alone
/// where the system can. An error or a stop leaves from as it was, and nothing of the copy, unless the host keeps it,
/// but what could not be deleted, still marked.
pub fn relocate(from: &Path, to: &Path, moving: bool, host: &mut dyn Host) -> Result<Relocated> {
    check(from, to)?;
    let mut lock = Some(WriteLock::acquire(from, Duration::ZERO)?);
    let (files, bytes) = size(from)?;
    let mut done = Relocated {
        files,
        bytes,
        renamed: false,
        left_behind: Vec::new(),
    };
    if moving && fs::symlink_metadata(from).at(from)?.is_symlink() {
        return Err(Error::Linked { path: from.into() });
    }
    if moving && copy_of(to)?.is_none() {
        let there = to.exists();
        let switched = host.switch(&mut || rename(from, to, &mut lock));
        if switched.is_err() && whereabouts(from, to) == to {
            bring_along(from, to); // the old name is free again
            let _ = fs::rename(to, from); // else whereabouts finds it
        }
        if there && !to.exists() {
            let _ = fs::create_dir(to); // the user's empty folder
        }
        done.renamed = switched?;
        if done.renamed {
            done.left_behind = bring_along(from, to);
            host.let_in();
            return Ok(done);
        }
    }
    let mut copy = Copy::begin(from, to)?;
    let copied = copy.most(host);
    if let Err(error) = copied.and_then(|()| host.switch(&mut || copy.rest().map(|()| true))) {
        if !host.keeps_copy() {
            let _ = copy.undo(); // what stays is marked
        }
        return Err(error);
    }
    let _ = copy.catch_up(); // what was not caught up is still at the old place
    let _ = in_use(to); // only now: the mark keeps other programs from saving there. Else the caller does it later
    host.let_in();
    if moving {
        done.left_behind = copy.clear(lock);
    }
    Ok(done)
}

/// Which of the two is in use, where a switch noted them and was cut short: to once the folder has its name, also where
/// another program has saved something at the old place since. Not an unfinished copy, though from is gone: its disk
/// may be back later.
pub fn whereabouts<'a>(from: &'a Path, to: &'a Path) -> &'a Path {
    let filled = matches!((is_blank(to), copy_of(to)), (Ok(false), Ok(None)));
    let gone = |root: &Path, name: &str| is_gone(&root.join(name));
    let telling = TELLING.iter().find(|name| !(gone(from, name) && gone(to, name)));
    let left = is_gone(from) || telling.is_some_and(|name| gone(from, name));
    if filled && left { to } else { from }
}

fn check(from: &Path, to: &Path) -> Result<()> {
    match obstacle(from, to)? {
        None => Ok(()),
        Some(why) => Err(Error::Invalid(format!(
            "{} cannot take the data: {why:?}",
            to.display()
        ))),
    }
}

/// Why the data of from cannot be put in to; None where it can.
pub fn obstacle(from: &Path, to: &Path) -> Result<Option<Obstacle>> {
    let (source, target) = (resolved(from)?, resolved(to)?);
    if source.starts_with(&target) || target.starts_with(&source) {
        return Ok(Some(Obstacle::Inside));
    }
    let free = match is_blank(to) {
        Ok(true) => true,
        Ok(false) => match copy_of(to)? {
            Some(whose) => resolved(&whose)? == source,
            None => false,
        },
        Err(error) if error.kind() == ErrorKind::NotFound => true,
        Err(error) if error.kind() == ErrorKind::NotADirectory => false,
        Err(error) => return Err(error).at(to),
    };
    Ok((!free).then_some(Obstacle::NotEmpty))
}

/// Before root is chosen, or anything is saved there without the write lock: what was copied there counts as used, and
/// is never copied over from now on. Error::Locked while a copy goes on there.
pub fn begin_use(root: &Path) -> Result<()> {
    match is_gone(&root.join(MARK)) {
        true => Ok(()),
        false => WriteLock::acquire(root, Duration::ZERO).map(|_| ()),
    }
}

/// Take away the mark of a copy, for who knows that none goes on there: it has the write lock, or has just copied it.
pub fn in_use(root: &Path) -> Result<()> {
    let mark = root.join(MARK);
    if is_gone(&mark) {
        return Ok(());
    }
    remove(&mark)?;
    let _ = sync_dir(root); // some network drives cannot
    Ok(())
}

/// The data directory that root is a copy of, not finished, or whole with manifest.json and never used; None for any
/// other folder.
pub fn copy_of(root: &Path) -> Result<Option<PathBuf>> {
    let path = root.join(MARK);
    match fs::read(&path) {
        Ok(text) => {
            let mark: Mark = parse_format(&path, &text, "mark of an unfinished copy", MARK_FORMAT)?;
            Ok(Some(mark.from))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).at(&path),
    }
}

/// How many files of root a copy takes, and their bytes; Error::Linked where one is a link, or a folder is.
pub fn size(root: &Path) -> Result<(usize, u64)> {
    let found = contents(root)?;
    Ok((found.len(), found.values().map(|file| file.bytes).sum()))
}

/// Give the folder from the name to; false where the system does not: they are on two disks, or a file is open, which
/// Windows does not allow. This lock is one, so there it is let go of.
fn rename(from: &Path, to: &Path, lock: &mut Option<WriteLock>) -> Result<bool> {
    if !cleared(to)? {
        return Ok(false);
    }
    let above = made_folders(to.parent().unwrap_or(to)).at(to)?;
    if cfg!(windows) {
        *lock = None;
    }
    cut_here();
    let given = crate::write::rename(from, to);
    // some network drives report a failure of what they did
    if given.is_err() && !(is_gone(from) && to.exists()) {
        remove_folders(&above);
        if cfg!(windows) {
            *lock = Some(WriteLock::acquire(from, Duration::ZERO)?);
        }
        return Ok(false);
    }
    cut_here();
    for parent in [from.parent(), to.parent()].into_iter().flatten() {
        let _ = sync_dir(parent); // some network drives cannot
    }
    Ok(true)
}

/// Remove the empty folder to, with what a writer left there before its first file; false where it stays.
fn cleared(to: &Path) -> Result<bool> {
    if !to.exists() {
        return Ok(true);
    }
    drop(WriteLock::take(to, Duration::ZERO)?);
    if !is_blank(to).at(to)? {
        return Ok(false);
    }
    for (path, _) in listed(to)? {
        cut_here();
        let _ = fs::remove_file(to.join(path));
    }
    remove_empty(to);
    Ok(!to.exists())
}

struct Copy {
    from: PathBuf,
    to: PathBuf,
    lock: WriteLock,
    /// The folders made for it, outermost first.
    made: Vec<PathBuf>,
    /// What is copied and compared, by its path in both.
    taken: BTreeMap<PathBuf, Taken>,
}

impl Copy {
    fn begin(from: &Path, to: &Path) -> Result<Copy> {
        let made = made_folders(to).at(to)?;
        let lock = WriteLock::take(to, Duration::ZERO)?;
        check(from, to)?; // now that no other WeQuant can take the folder
        let copy = Copy {
            from: from.into(),
            to: to.into(),
            lock,
            made,
            taken: BTreeMap::new(),
        };
        copy.mark()?;
        remove(&to.join(MANIFEST))?; // an earlier copy's: it is not whole while files change
        Ok(copy)
    }

    fn mark(&self) -> Result<()> {
        let mark = Mark {
            format: MARK_FORMAT,
            from: self.from.clone(),
        };
        let text = serde_json::to_vec(&mark).map_err(|error| Error::Invalid(error.to_string()))?;
        write_atomic(&self.to, &self.to.join(MARK), &text)?;
        cut_here();
        Ok(())
    }

    /// Everything but manifest.json and what may be saved meanwhile.
    fn most(&mut self, host: &mut dyn Host) -> Result<()> {
        let mut found = contents(&self.from)?;
        let missing = found.iter().filter(|(path, file)| !self.has(path, file));
        if !host.has_room(missing.map(|(_, file)| file.bytes).sum()) {
            return Err(Error::Stopped);
        }
        let late = |path: &Path| path == Path::new(MANIFEST) || is_in(path, &SAVED) && !is_in(path, &LARGE);
        found.retain(|path, _| !late(path));
        let mut so_far = 0;
        self.take(&found, &mut |bytes| {
            so_far += bytes;
            host.going_on(Step::Copied(so_far))
        })?;
        so_far = 0;
        self.compare(found.keys(), &mut |bytes| {
            so_far += bytes;
            host.going_on(Step::Compared(so_far))
        })
    }

    /// What was saved, what has changed since, and manifest.json: the copy is whole. The caller holds saves back.
    fn rest(&mut self) -> Result<()> {
        let found = contents(&self.from)?;
        let same = |path: &PathBuf, file: &Found| self.taken.get(path).is_some_and(|taken| taken.found == *file);
        let late = found.iter().filter(|(path, file)| !same(path, file));
        let mut late: BTreeMap<PathBuf, Found> = late.map(|(path, file)| (path.clone(), file.clone())).collect();
        let manifest = late.remove(Path::new(MANIFEST));
        self.take(&late, &mut |_| true)?;
        self.compare(late.keys(), &mut |_| true)?;
        self.drop_strays(&found)?;
        let above = self.made.iter().filter_map(|folder| folder.parent());
        for folder in folders(&self.to)?.iter().map(PathBuf::as_path).chain(above) {
            let _ = sync_dir(folder); // some network drives cannot
        }
        if let Some(file) = manifest {
            let path = self.from.join(MANIFEST);
            let bytes = fs::read(&path).at(&path)?;
            let sha256 = Sha256::digest(&bytes).into();
            write_atomic(&self.to, &self.to.join(MANIFEST), &bytes)?;
            cut_here();
            self.taken.insert(MANIFEST.into(), Taken { found: file, sha256 });
            self.compare([&PathBuf::from(MANIFEST)].into_iter(), &mut |_| true)?;
        }
        cut_here();
        Ok(())
    }

    /// What another program saved at the old place while the new one was taken into use, unless this one has another
    /// file. Nobody saves here meanwhile, while the copy has its mark.
    fn catch_up(&mut self) -> Result<()> {
        for (path, found) in saved(&self.from)? {
            let (from, to) = (self.from.join(&path), self.to.join(&path));
            let taken = self.taken.get(&path);
            if taken.is_some_and(|taken| taken.found == found) {
                continue;
            }
            let as_copied = match taken {
                Some(taken) => digest(&to).is_ok_and(|here| here == taken.sha256),
                None => is_gone(&to),
            };
            if as_copied {
                cut_here();
                let bytes = fs::read(&from).at(&from)?;
                write_atomic(&self.to, &to, &bytes)?; // whole at once: this place is in use
                let sha256 = Sha256::digest(&bytes).into();
                self.taken.insert(path, Taken { found, sha256 });
            }
        }
        Ok(())
    }

    /// Whether an earlier copy may have the file whole: one as long is there.
    fn has(&self, path: &Path, found: &Found) -> bool {
        fs::metadata(self.to.join(path)).is_ok_and(|there| there.len() == found.bytes)
    }

    /// Copy the files, but those that an earlier copy has whole; one that is gone by now is none to copy.
    fn take(&mut self, files: &BTreeMap<PathBuf, Found>, going_on: &mut dyn FnMut(u64) -> bool) -> Result<()> {
        for (path, found) in files {
            let (from, to) = (self.from.join(path), self.to.join(path));
            let had = self.has(path, found).then(|| digest(&to).ok()).flatten();
            let sha256 = match had.filter(|had| digest(&from).is_ok_and(|ours| ours == *had)) {
                Some(same) if going_on(found.bytes) => same,
                Some(_) => return Err(Error::Stopped),
                None => match copy_file(&from, &to, going_on) {
                    Err(_) if is_gone(&from) => continue,
                    copied => copied?,
                },
            };
            let found = found.clone();
            self.taken.insert(path.clone(), Taken { found, sha256 });
        }
        Ok(())
    }

    /// Read each copied file back once it is on the disk.
    fn compare<'a>(
        &self,
        paths: impl Iterator<Item = &'a PathBuf>,
        going_on: &mut dyn FnMut(u64) -> bool,
    ) -> Result<()> {
        for path in paths {
            let Some(taken) = self.taken.get(path) else { continue };
            let copy = self.to.join(path);
            let file = OpenOptions::new().read(true).write(true).open(&copy).at(&copy)?;
            file.sync_all().at(&copy)?;
            if hash(file, &copy, &mut |bytes, _| Ok(going_on(bytes)))? != taken.sha256 {
                return Err(format_error(&copy, "is not the same as the file it was copied from"));
            }
        }
        Ok(())
    }

    /// Remove from the copy what found does not have: deleted since it was copied, by this copy or by one cut short.
    fn drop_strays(&self, found: &BTreeMap<PathBuf, Found>) -> Result<()> {
        for (path, _) in listed(&self.to)? {
            if (is_written(&path) || self.taken.contains_key(&path)) && !found.contains_key(&path) {
                remove(&self.to.join(&path))?;
            }
        }
        Ok(())
    }

    /// Remove the copy, the mark last; what the user has put there stays.
    fn undo(self) -> Result<()> {
        remove(&self.to.join(MANIFEST))?;
        let copied: BTreeSet<PathBuf> = listed(&self.from)?.into_iter().map(|(path, _)| path).collect();
        for (path, _) in listed(&self.to)? {
            let last = [MARK, WRITE_LOCK].iter().any(|name| path == Path::new(name));
            let ours = is_written(&path) || is_passing(&path) || self.taken.contains_key(&path);
            if !last && (ours || copied.contains(&path)) {
                remove(&self.to.join(&path))?;
            }
        }
        remove(&self.to.join(MARK))?;
        drop(self.lock);
        let _ = fs::remove_file(self.to.join(WRITE_LOCK));
        let made = self.made;
        for folder in folders(&self.to)?.iter().rev().filter(|&folder| *folder != self.to) {
            let _ = fs::remove_dir(folder); // unless something is in it
        }
        remove_folders(&made);
        Ok(())
    }

    /// Delete the old files that are still as they were copied, manifest.json first: the folder is no data directory
    /// any more. Then what another program may still save there. What stays.
    fn clear(self, lock: Option<WriteLock>) -> Vec<Left> {
        let mut found = listed(&self.from).unwrap_or_default();
        found.sort_by_key(|(path, _)| (path != Path::new(MANIFEST), !is_in(path, &SAVED)));
        for (path, _) in found {
            cut_here();
            let old = self.from.join(&path);
            let goes = match self.taken.get(&path) {
                Some(taken) if is_in(&path, &SAVED) => {
                    take_away(&old, taken.sha256); // its time tells too little: some disks count in two seconds
                    false
                }
                Some(taken) => fs::symlink_metadata(&old).is_ok_and(|about| Found::of(&about) == taken.found),
                None => false,
            };
            if goes {
                let _ = fs::remove_file(&old); // Windows: open somewhere, so it stays
                if path == Path::new(MANIFEST) {
                    let _ = sync_dir(&self.from); // before any other
                }
            }
        }
        remove_bare(&self.from, lock);
        left_behind(&self.from, &self.to)
    }
}

impl Found {
    fn of(about: &Metadata) -> Found {
        Found {
            bytes: about.len(),
            modified: about.modified().ok(),
        }
    }

    /// Whether it was written after the file at path for certain, both on one disk, which rounds their times alike: of
    /// two that are equal either may be the later one, and a time still to come is of a clock that was set back.
    fn is_newer_than(&self, path: &Path) -> bool {
        let there = fs::metadata(path).and_then(|about| about.modified()).ok();
        let times = self.modified.zip(there);
        times.is_some_and(|(ours, there)| ours > there && ours <= SystemTime::now())
    }

    /// Whether the two are as long and of the same time, to the two seconds that some disks count in.
    fn is_like(&self, other: &Found) -> bool {
        let apart = |a: SystemTime, b: SystemTime| a.duration_since(b).or_else(|_| b.duration_since(a));
        let near = self.modified.zip(other.modified);
        let near = near.is_some_and(|(a, b)| apart(a, b).is_ok_and(|apart| apart <= Duration::from_secs(2)));
        self.bytes == other.bytes && near
    }
}

/// The files of root that a copy takes, by their path in it.
fn contents(root: &Path) -> Result<BTreeMap<PathBuf, Found>> {
    to_copy(root, listed(root)?)
}

/// Those of [`SAVED`]: saves wait for it, so the thousands of others are not looked at.
fn saved(root: &Path) -> Result<BTreeMap<PathBuf, Found>> {
    let mut all = vec![root.to_path_buf()];
    for folder in SAVED.map(|name| root.join(name)) {
        if fs::symlink_metadata(&folder).is_ok_and(|about| about.is_dir()) {
            all.extend(folders(&folder)?);
        }
    }
    let mut files = files_in(root, &all)?;
    files.retain(|(path, _)| is_in(path, &SAVED));
    to_copy(root, files)
}

fn to_copy(root: &Path, files: Vec<(PathBuf, Metadata)>) -> Result<BTreeMap<PathBuf, Found>> {
    let mut found = BTreeMap::new();
    for (path, about) in files {
        if about.is_symlink() {
            return Err(Error::Linked { path: root.join(path) });
        }
        if !about.is_file() {
            return Err(format_error(&root.join(path), "is neither a file nor a folder"));
        }
        if !is_passing(&path) {
            found.insert(path, Found::of(&about));
        }
    }
    Ok(found)
}

/// Everything below root but its folders, in the order of its path in it, a link as what it is; a file gone meanwhile
/// is none.
fn listed(root: &Path) -> Result<Vec<(PathBuf, Metadata)>> {
    files_in(root, &folders(root)?)
}

/// As [`listed`], what is right in one of the folders.
fn files_in(root: &Path, folders: &[PathBuf]) -> Result<Vec<(PathBuf, Metadata)>> {
    let mut found: Vec<(PathBuf, Metadata)> = Vec::new();
    for folder in folders {
        for entry in fs::read_dir(folder).at(folder)? {
            let path = entry.at(folder)?.path();
            match fs::symlink_metadata(&path) {
                Ok(about) if about.is_dir() => {}
                Ok(about) => found.push((path.strip_prefix(root).unwrap_or(&path).into(), about)),
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(error).at(&path),
            }
        }
    }
    found.sort_by(|(a, _), (b, _)| a.cmp(b));
    Ok(found)
}

/// root and every folder below it, each before those in it; none behind a link.
fn folders(root: &Path) -> Result<Vec<PathBuf>> {
    let mut all = vec![root.to_path_buf()];
    let mut next = 0;
    while let Some(folder) = all.get(next).cloned() {
        for entry in fs::read_dir(&folder).at(&folder)? {
            let entry = entry.at(&folder)?;
            if entry.file_type().at(&entry.path())?.is_dir() {
                all.push(entry.path());
            }
        }
        next += 1;
    }
    Ok(all)
}

/// Whether path, in a data directory, is of what passes: a lock or a half-written file.
fn is_passing(path: &Path) -> bool {
    let text = relative(Path::new(""), path);
    match text.split('/').collect::<Vec<_>>()[..] {
        [WRITE_LOCK | ".settings.lock"] => true,
        ["strategies", _, WRITE_LOCK] => true,
        [READERS, name] => id_of(name, ".lock").is_some(),
        _ => is_half_written(path),
    }
}

/// Whether path, in a data directory, is what a program writes before it gives the file its name.
fn is_half_written(path: &Path) -> bool {
    let text = relative(Path::new(""), path);
    match text.split('/').collect::<Vec<_>>()[..] {
        [TMP, name] => is_temporary(name),
        ["raw", "baostock", TMP, name] => name.ends_with(".tmp"),
        [.., name] => name.starts_with(".wequant-") && name.ends_with(".tmp"),
        [] => false,
    }
}

/// Whether path, in a data directory, is where WeQuant writes; in an unfinished copy the copy put it there.
fn is_written(path: &Path) -> bool {
    [&DATA_DIRS[..], &SAVED, &WRITTEN]
        .iter()
        .any(|names| is_in(path, names))
}

fn is_in(path: &Path, names: &[&str]) -> bool {
    let first = path.components().next().map(|part| part.as_os_str());
    names.iter().any(|name| first == Some(OsStr::new(name)))
}

/// Whether nothing is at path for certain.
fn is_gone(path: &Path) -> bool {
    matches!(path.try_exists(), Ok(false))
}

/// path without links, as far as it exists.
fn resolved(path: &Path) -> Result<PathBuf> {
    let there = path.ancestors().find(|above| above.exists()).unwrap_or(path);
    let rest = path.strip_prefix(there).unwrap_or(Path::new(""));
    Ok(there.canonicalize().at(there)?.join(rest))
}

/// Copy one file whole, its time too; its sha256.
fn copy_file(from: &Path, to: &Path, going_on: &mut dyn FnMut(u64) -> bool) -> Result<[u8; 32]> {
    let source = File::open(from).at(from)?;
    let times = source.metadata().and_then(|about| about.modified());
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder).at(folder)?;
    }
    let mut copy = File::create(to).at(to)?;
    let sha256 = hash(source, from, &mut |bytes, piece| {
        copy.write_all(piece).at(to)?;
        cut_here();
        Ok(going_on(bytes))
    })?;
    if let Ok(modified) = times {
        let _ = copy.set_times(FileTimes::new().set_modified(modified)); // some file systems keep none
    }
    Ok(sha256)
}

fn digest(path: &Path) -> Result<[u8; 32]> {
    hash(File::open(path).at(path)?, path, &mut |_, _| Ok(true))
}

/// The sha256 of what file reads, each piece given to with, beside its length; Error::Stopped once that says so.
fn hash(mut file: File, path: &Path, with: &mut dyn FnMut(u64, &[u8]) -> Result<bool>) -> Result<[u8; 32]> {
    let mut hasher = Sha256::new();
    let mut piece = vec![0; CHUNK];
    loop {
        let read = file.read(&mut piece).at(path)?;
        if !with(read as u64, &piece[..read])? {
            return Err(Error::Stopped);
        }
        if read == 0 {
            return Ok(hasher.finalize().into());
        }
        hasher.update(&piece[..read]);
    }
}

fn remove(path: &Path) -> Result<()> {
    cut_here();
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error).at(path),
        _ => Ok(()),
    }
}

/// Make folder; those that were missing, outermost first.
fn made_folders(folder: &Path) -> std::io::Result<Vec<PathBuf>> {
    let missing = folder.ancestors().take_while(|above| !above.exists());
    let mut missing: Vec<PathBuf> = missing.map(Path::to_path_buf).collect();
    missing.reverse();
    fs::create_dir_all(folder)?;
    Ok(missing)
}

/// Remove the folders, innermost first, as far as they are empty.
fn remove_folders(folders: &[PathBuf]) {
    for folder in folders.iter().rev() {
        let _ = fs::remove_dir(folder);
    }
}

/// Remove root's empty folders, and root when nothing is left.
fn remove_empty(root: &Path) {
    remove_folders(&folders(root).unwrap_or_default());
}

/// Where a test may cut the work short, as a power cut does.
fn cut_here() {
    #[cfg(test)]
    crate::tests::relocate::cut();
}
