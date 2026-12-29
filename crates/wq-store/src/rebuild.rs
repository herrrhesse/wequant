//! manifest.json made anew from the version files (docs/app-format.md, 重建 manifest.json), where it is gone or damaged.
//! What only it knew is lost: the marks the user set. Nothing is deleted, and a damaged one is copied beside it first.

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::time::Duration;

use crate::change::make_use;
use crate::clean::{in_place, version_ids};
use crate::date;
use crate::error::{At, Error, Result};
use crate::lock::WriteLock;
use crate::read::{MANIFEST, read_manifest, read_version, version_path};
use crate::roles::{Rule, Verdict, set, settle};
use crate::validate::{Level, Problem, hash_file, trouble_unlisted};
use crate::version::{CANDIDATE, Manifest, MarkedBy, VersionDoc};
use crate::write::{write_atomic, write_manifest};

/// What the version files of a data directory give.
#[derive(Debug)]
pub struct Rebuilt {
    /// Every version file's, newest first.
    pub found: Vec<Found>,
    /// None where no version is whole: nothing is written then.
    pub manifest: Option<Manifest>,
    /// The name of the copy of the damaged manifest.json; None where there was none.
    pub copy: Option<String>,
}

#[derive(Debug)]
pub struct Found {
    pub id: u64,
    /// None where its file does not read.
    pub doc: Option<VersionDoc>,
    /// The first thing found that keeps a reader from using it; None: every file is there, as it was written.
    pub problem: Option<Problem>,
}

/// Make manifest.json from the version files at now (seconds): the newest whole version is the current one, and the
/// others get the roles they would have by the rules of [`crate::roles`]. agreed is asked with what was found, no
/// writer at work, and nothing is written unless it says so.
///
/// An error, with nothing changed, where manifest.json reads, where it or a version is a newer WeQuant's, and where a
/// file does not read now but may be whole.
pub fn rebuild_manifest(root: impl AsRef<Path>, now: i64, agreed: impl FnOnce(&Rebuilt) -> bool) -> Result<Rebuilt> {
    let root = root.as_ref();
    if crate::relocate::copy_of(root)?.is_some() {
        return Err(Error::Invalid(format!(
            "{} is a copy that was not finished",
            root.display()
        )));
    }
    let _lock = WriteLock::acquire(root, Duration::ZERO)?;
    in_place(root)?;
    let damaged = damaged_manifest(root)?;
    let found = versions(root)?;
    let manifest = replay(root, &found, now)?;
    let stamp = date::timestamp(now).replace([':', '-'], "");
    let copy = damaged.as_ref().map(|_| format!("{MANIFEST}.damaged-{}", &stamp[..15]));
    let rebuilt = Rebuilt { found, manifest, copy };
    if let (true, Some(manifest)) = (agreed(&rebuilt), &rebuilt.manifest) {
        if let (Some(text), Some(name)) = (damaged, &rebuilt.copy) {
            write_atomic(root, &root.join(name), &text)?;
        }
        write_manifest(root, manifest)?;
    }
    Ok(rebuilt)
}

/// The bytes of a manifest.json that is damaged; None where there is none.
fn damaged_manifest(root: &Path) -> Result<Option<Vec<u8>>> {
    match read_manifest(root) {
        Ok(None) => Ok(None),
        Ok(Some(_)) => Err(Error::Invalid(format!(
            "{} has a manifest.json that reads",
            root.display()
        ))),
        Err(error) if error.is_damage() => {
            let path = root.join(MANIFEST);
            fs::read(&path).at(&path).map(Some)
        }
        Err(error) => Err(error),
    }
}

fn versions(root: &Path) -> Result<Vec<Found>> {
    let mut sums = HashMap::new();
    let ids = version_ids(root)?;
    ids.into_iter().rev().map(|id| found(root, id, &mut sums)).collect()
}

/// sums has the sha256 of the files read before: versions share most of theirs.
fn found(root: &Path, id: u64, sums: &mut HashMap<String, String>) -> Result<Found> {
    let doc = match read_version(root, id) {
        Ok(doc) => doc,
        Err(error) if error.is_damage() || is_older(&error) => {
            let path = version_path(Path::new(""), id).display().to_string();
            let problem = Some(broken(&path, error.to_string()));
            return Ok(Found { id, doc: None, problem });
        }
        Err(error) => return Err(error),
    };
    let problem = match damaged_file(root, &doc, sums)? {
        None => trouble_unlisted(root, id),
        found => found,
    };
    Ok(Found {
        id,
        doc: Some(doc),
        problem,
    })
}

/// The first file of a version that is gone or not as it was written.
fn damaged_file(root: &Path, doc: &VersionDoc, sums: &mut HashMap<String, String>) -> Result<Option<Problem>> {
    for (rel, sha256, bytes) in doc.all_files() {
        let path = root.join(rel);
        let size = match fs::metadata(&path) {
            Ok(file) => file.len(),
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Some(broken(rel, "is not there".into()))),
            Err(error) => return Err(error).at(&path),
        };
        if size != bytes {
            return Ok(Some(broken(rel, format!("{size} bytes, the version says {bytes}"))));
        }
        if !sums.contains_key(rel) {
            sums.insert(rel.into(), hash_file(&path).at(&path)?);
        }
        if sums[rel] != sha256 {
            return Ok(Some(broken(rel, "its content is not what was written".into())));
        }
    }
    Ok(None)
}

fn broken(path: &str, message: String) -> Problem {
    Problem {
        level: Level::Error,
        path: path.into(),
        message,
    }
}

/// The manifest the whole versions would have, had each been committed when it was. A version made from an older one
/// than the newest then says that the user had gone back to it.
fn replay(root: &Path, found: &[Found], now: i64) -> Result<Option<Manifest>> {
    let whole = found.iter().rev().filter(|f| f.problem.is_none());
    // Each commit deletes what has no role. A version that is not one of the newest two, the one in use and the one
    // before it, is still here only because it was the candidate or the reliable one.
    let held_a_role = |id: u64| found.iter().skip(2).any(|f| f.id == id);
    let mut made: Option<Manifest> = None;
    for doc in whole.filter_map(|f| f.doc.as_ref()) {
        let next = match made.take() {
            None => Manifest::new(doc.id, None),
            Some(mut m) => {
                if let Some(parent) = doc.parent.filter(|p| *p < m.current && m.kept().contains(p)) {
                    make_use(root, &mut m, parent, &doc.created_at)?;
                }
                m.followed_by(doc.id)
            }
        };
        let m = made.insert(next);
        m.give(&doc.name);
        let moved = settle(root, m, date::parse_timestamp(&doc.created_at).unwrap_or(now));
        if held_a_role(doc.id)
            && moved
                .not_chosen
                .is_some_and(|verdict| lacks_only_its_parent(root, doc, &verdict))
        {
            set(m, CANDIDATE, doc.id, MarkedBy::Auto, &doc.created_at);
        }
    }
    let Some(mut m) = made else { return Ok(None) };
    // no id and no name is given again, a damaged version's included
    m.last_id = found.first().map_or(m.last_id, |newest| newest.id);
    for doc in found.iter().filter_map(|f| f.doc.as_ref()) {
        m.give(&doc.name);
    }
    // whether the user had gone back from a version that is no longer here is not known: what was downloaded before of
    // the days after the current version's is not used again
    let last = read_version(root, m.current)?.calendar.last.unwrap_or_default();
    m.went_back(m.current, last, &date::timestamp(now));
    settle(root, &mut m, now);
    Ok(Some(m))
}

/// Whether all that speaks against a version are its errors, which count as new because the version it was made from,
/// and had them too for all one knows, is gone.
fn lacks_only_its_parent(root: &Path, doc: &VersionDoc, verdict: &Verdict) -> bool {
    let mut against = verdict.reasons.iter().filter(|reason| !reason.passed);
    doc.parent.is_some_and(|parent| read_version(root, parent).is_err())
        && against.all(|reason| reason.rule == Rule::NoNewErrorIssue)
}

/// A version an older WeQuant wrote, which this one does not read, beside those it does.
fn is_older(error: &Error) -> bool {
    matches!(error, Error::OtherFormat { found, reads, .. } if *found < u64::from(*reads))
}
