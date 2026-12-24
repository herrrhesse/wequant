//! The old place once the data is used at the new one. Another program may still have it open and save there: what it
//! saved last is never deleted unseen.

use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use super::{
    Found, SAVED, contents, cut_here, digest, is_gone, is_half_written, is_in, is_passing, listed, remove_empty,
};
use crate::error::{At, Result};
use crate::lock::{WRITE_LOCK, WriteLock};
use crate::read::MANIFEST;
use crate::write::{name_atomic, write_temporary};

/// Ends the name of an old file that is about to be deleted. No other half-written file is called so: this one may hold
/// what was saved last.
const ASIDE: &str = ".wequant-moved";

/// A file that a move left at the old place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Left {
    pub path: PathBuf,
    pub why: Why,
}

/// How a file at the old place compares with the new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    /// The new place has the same: the system did not let the old one be deleted, or the power was cut.
    Same,
    /// The new place does not have it.
    NotCopied,
    /// One of the two was changed since it was copied.
    Changed,
    /// It was never saved: a program ended, or goes on, in the middle of writing it.
    HalfWritten,
}

/// Once the folder has its new name: what another program saved at the old place since goes to the new one, unless that
/// has another file that may be newer. What stays at the old place.
pub fn bring_along(from: &Path, to: &Path) -> Vec<Left> {
    names_back(from);
    for (path, found) in contents(from).unwrap_or_default() {
        let name = own_name(&path).unwrap_or(&path);
        if is_in(name, &SAVED) {
            let _ = bring(&from.join(&path), &to.join(name), &found, to); // else it stays, and is told
        }
    }
    end_move(from, to)
}

fn bring(old: &Path, new: &Path, found: &Found, to: &Path) -> Result<()> {
    let bytes = fs::read(old).at(old)?;
    let sha256 = Sha256::digest(&bytes).into();
    if !digest(new).is_ok_and(|there| there == sha256) {
        let tmp = write_temporary(to, &bytes)?;
        if let Some(time) = found.modified {
            let file = OpenOptions::new().write(true).open(&tmp);
            let _ = file.and_then(|file| file.set_modified(time)); // some file systems keep none
        }
        cut_here();
        // Another program may save here at any time: nothing comes between this look and the new name.
        if !is_gone(new) && !found.is_newer_than(new) {
            let _ = fs::remove_file(&tmp);
            return Ok(());
        }
        name_atomic(&tmp, new)?;
        cut_here();
    }
    take_away(old, sha256);
    Ok(())
}

/// Delete an old file that is saved without the lock, unless it is no longer as it was copied. It gets another name
/// first, so that what is saved from then on is a new file.
pub(super) fn take_away(old: &Path, sha256: [u8; 32]) {
    let mut aside = old.as_os_str().to_owned();
    aside.push(ASIDE);
    let aside = PathBuf::from(aside);
    if !is_gone(&aside) || crate::write::rename(old, &aside).is_err() {
        return; // Windows: open somewhere, so it stays
    }
    cut_here();
    match digest(&aside).is_ok_and(|now| now == sha256) {
        true => drop(fs::remove_file(&aside)),
        false => name_back(&aside, old),
    }
}

/// Unless something newer has the name by now. Where the disk knows no links the file keeps the other one: it is all
/// there is of what was saved.
fn name_back(aside: &Path, old: &Path) {
    let linked = link(aside, old);
    cut_here();
    if linked.map_or_else(|error| error.kind() == ErrorKind::AlreadyExists, |()| true) {
        let _ = fs::remove_file(aside);
    }
}

/// Of the files that were about to be deleted when the power went.
fn names_back(root: &Path) {
    for (path, _) in listed(root).unwrap_or_default() {
        if let Some(name) = own_name(&path).filter(|name| is_in(name, &SAVED)) {
            name_back(&root.join(&path), &root.join(name));
        }
    }
}

/// The name that a file had before it was about to be deleted; None for every other file.
fn own_name(path: &Path) -> Option<&Path> {
    path.to_str()?.strip_suffix(ASIDE).map(Path::new)
}

fn link(file: &Path, name: &Path) -> std::io::Result<()> {
    #[cfg(test)]
    if crate::tests::NO_LINKS.get() {
        return Err(std::io::Error::other("a disk without links"));
    }
    fs::hard_link(file, name)
}

/// The old place of a move that is over, or was cut short, unless somebody writes there: what was never saved goes, and
/// the folder where no file is left. Those that are.
pub fn end_move(from: &Path, to: &Path) -> Vec<Left> {
    names_back(from);
    if !is_gone(from)
        && let Ok(lock) = WriteLock::take(from, Duration::ZERO)
    {
        remove_bare(from, Some(lock));
    }
    left_behind(from, to)
}

/// Remove root's locks and half-written files, its empty folders, and root when nothing is left.
pub(super) fn remove_bare(root: &Path, lock: Option<WriteLock>) {
    let files = listed(root).unwrap_or_default().into_iter();
    for (path, _) in files.filter(|(path, _)| is_passing(path) && path != Path::new(WRITE_LOCK)) {
        let _ = fs::remove_file(root.join(path)); // Windows: open somewhere, so it stays, and is told
        cut_here();
    }
    drop(lock);
    let _ = fs::remove_file(root.join(WRITE_LOCK));
    remove_empty(root);
    cut_here();
}

/// What is still at the old place of data that was moved, and used at the new one since.
pub fn left_behind(from: &Path, to: &Path) -> Vec<Left> {
    let left = listed(from).unwrap_or_default().into_iter();
    let left = left.filter(|(path, _)| !is_passing(path) || is_half_written(path));
    left.map(|(path, _)| Left {
        why: why_left(from, to, &path),
        path: from.join(path),
    })
    .collect()
}

/// A copied file has the old one's time; manifest.json has not, nor what was saved during the switch: they are read.
/// One that was about to be deleted is compared by its own name.
fn why_left(from: &Path, to: &Path, path: &Path) -> Why {
    if is_half_written(path) {
        return Why::HalfWritten;
    }
    let name = own_name(path).unwrap_or(path);
    let (old, new) = (from.join(path), to.join(name));
    if is_gone(&new) {
        return Why::NotCopied;
    }
    let same = if is_in(name, &SAVED) || name == Path::new(MANIFEST) {
        digest(&old).is_ok_and(|old| digest(&new).is_ok_and(|new| new == old))
    } else {
        let about = |path| fs::metadata(path).map(|about| Found::of(&about)).ok();
        about(&old).zip(about(&new)).is_some_and(|(old, new)| old.is_like(&new))
    };
    if same { Why::Same } else { Why::Changed }
}
