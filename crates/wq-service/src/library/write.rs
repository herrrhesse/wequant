//! Saving and archiving strategies (library.py's save and archive), each under the id's .lock, one file whole at a
//! time: the code, the version, then meta.json, which makes the version known.
//!
//! What does not read is kept as it is (app_only::DIFFERENT_ANSWERS): its number is not used again, and a damaged
//! meta.json is set aside before a rebuilt one takes its place.

use std::fs;
use std::path::{Path, PathBuf};

use wq_core::strategy::{STRATEGY_VERSION, SpecError, Strategy};

use super::{Entry, FORMAT, Folder, Library, Meta, NotRead, Version, check_id, read_code, read_meta, version_files};
use crate::files::{self, NotWritten};
use crate::lock::{Lock, NotLocked};
use crate::pyjson::{self, PyValue};

/// Why a strategy was not saved or archived; nothing was changed.
#[derive(Debug)]
pub enum NotSaved {
    /// It is refused as reading it is, or for its mode (mode_mismatch).
    Refused(NotRead),
    /// Another program is saving it: StoreLocked's message.
    Locked(String),
    Failed(NotWritten),
}

impl From<NotRead> for NotSaved {
    fn from(why: NotRead) -> Self {
        NotSaved::Refused(why)
    }
}

impl From<NotWritten> for NotSaved {
    fn from(why: NotWritten) -> Self {
        NotSaved::Failed(why)
    }
}

/// A version to save.
pub struct Content<'a> {
    pub strategy: &'a Strategy,
    /// The text it was written as, kept byte for byte; None when it comes from the form.
    pub code: Option<&'a str>,
    /// Kept with a new version only.
    pub note: Option<&'a str>,
}

impl Library {
    /// A new strategy's id, its folder made: no other program's, whose files a failed import must never delete.
    pub fn new_id(&self, token: fn() -> String) -> Result<String, NotSaved> {
        let failed = |path: &Path, why| NotWritten {
            path: path.to_path_buf(),
            why,
        };
        files::make_folder(&self.root).map_err(|error| failed(&self.root, files::folder_failure(error)))?;
        loop {
            let id = format!("s-{}", token());
            let folder = self.root.join(&id);
            match fs::create_dir(&folder) {
                Ok(()) => return Ok(id),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(failed(&folder, files::failure(error)).into()),
            }
        }
    }

    /// content as id's next version; none (false) when it equals the current one, a formula's text included. A version
    /// whose code alone differs is a new one. name None keeps the name (the id for a new strategy).
    pub fn save(&self, id: &str, name: Option<&str>, content: &Content, now: &str) -> Result<(Entry, bool), NotSaved> {
        check_id(id)?;
        self.folder(id)?; // a newer format is refused before a lock file is made
        let _lock = self.lock(id, now)?;
        let folder = self.folder(id)?.unwrap_or_default();
        self.check_mode(id, &folder, content.code.is_some())?;
        let created = !self.is_current(id, &folder, content);
        let mut entry = opened(id, folder, now);
        if let Some(name) = name.filter(|name| !name.is_empty()) {
            entry.name = name.to_string();
        }
        if !created {
            self.write_index(&entry)?;
            return Ok((entry, false));
        }
        let n = self.next_number(id, content.code.is_none())?;
        entry.versions.push(Version {
            n,
            strategy_hash: content.strategy.hash(),
            saved_at: now.to_string(),
            strategy_version: Some(STRATEGY_VERSION),
            note: content.note.map(str::to_string),
        });
        let saved = self
            .write_version(id, n, content)
            .and_then(|()| self.write_index(&entry));
        if saved.is_err() {
            // meta.json never listed them, and their number was free
            let _ = fs::remove_file(self.file(id, n));
            let _ = fs::remove_file(self.code_file(id, n));
        }
        saved?;
        Ok((entry, true))
    }

    /// id with its archived flag set, or cleared (restore); its files are kept.
    pub fn archive(&self, id: &str, restore: bool, now: &str) -> Result<Entry, NotSaved> {
        self.readable(id)?; // before a lock file is made for nothing
        let _lock = self.lock(id, now)?;
        let mut entry = self.readable(id)?;
        entry.archived = !restore;
        self.write_index(&entry)?;
        Ok(entry)
    }

    /// Delete a strategy new_id made whose saving failed.
    pub fn discard(&self, id: &str) {
        let _ = fs::remove_dir_all(self.root.join(id));
    }

    /// The saved strategy id, refused when no version of it reads.
    fn readable(&self, id: &str) -> Result<Entry, NotRead> {
        let entry = self.entry(id)?;
        self.all_lost(&entry).map_or(Ok(entry), Err)
    }

    fn lock(&self, id: &str, now: &str) -> Result<Lock, NotSaved> {
        let path = self.root.join(id).join(".lock");
        let failed = |why| NotWritten {
            path: path.clone(),
            why,
        };
        files::make_folder(&self.root.join(id)).map_err(|error| failed(files::folder_failure(error)))?;
        Lock::take(&path, now).map_err(|error| match error {
            NotLocked::Held(message) => NotSaved::Locked(message),
            NotLocked::Io(error) => failed(files::failure(error)).into(),
        })
    }

    /// mode_mismatch when id's versions are written the other way: the newest that reads tells, else the last one's
    /// files.
    fn check_mode(&self, id: &str, folder: &Folder, as_code: bool) -> Result<(), NotRead> {
        let newest = folder.versions.iter().rev().find(|v| self.reads(id, v.n));
        let every = folder.versions.iter().map(|v| v.n);
        let last = every.chain(folder.lost.iter().filter_map(|n| n.parse().ok())).max();
        let known = newest.map(|v| v.n).or(last);
        if known.is_none_or(|n| self.code_file(id, n).exists() == as_code) {
            return Ok(());
        }
        let message = match as_code {
            true => format!("{id} is a strategy saved from the form: code is saved as a new strategy"),
            false => format!("{id} is a strategy written as code: it is saved from the code window only"),
        };
        Err(NotRead::Spec(SpecError::new(
            "mode_mismatch",
            vec!["id".into()],
            message,
        )))
    }

    /// Whether the current version's files hold content. Those that do not read never do, so that saving mends the
    /// strategy.
    fn is_current(&self, id: &str, folder: &Folder, content: &Content) -> bool {
        folder.versions.last().is_some_and(|current| {
            let written = fs::read_to_string(self.file(id, current.n)).unwrap_or_default();
            let code = read_code(&self.code_file(id, current.n));
            written.replace("\r\n", "\n") == text_of(content.strategy) && code == Some(content.code.map(str::to_string))
        })
    }

    /// One more than the largest number among id's version files, whatever they hold. A form's has no code file either:
    /// one a power cut left without its version would make the form read as code.
    fn next_number(&self, id: &str, form: bool) -> Result<i64, NotRead> {
        let after = |n: i64| {
            n.checked_add(1).ok_or_else(|| {
                let message = format!("{id} has version {n}: no later number fits 64 bits");
                NotRead::Spec(SpecError::new("out_of_range", vec!["id".into()], message))
            })
        };
        let (files, _) = version_files(&self.root.join(id));
        let mut n = after(files.into_keys().next_back().unwrap_or(0))?;
        while form && self.code_file(id, n).exists() {
            n = after(n)?;
        }
        Ok(n)
    }

    fn write_version(&self, id: &str, n: i64, content: &Content) -> Result<(), NotWritten> {
        if let Some(code) = content.code {
            files::write(&self.code_file(id, n), code.as_bytes())?;
        }
        files::write(&self.file(id, n), text_of(content.strategy).as_bytes())
    }

    fn write_index(&self, entry: &Entry) -> Result<(), NotWritten> {
        let path = self.root.join(&entry.id).join("meta.json");
        if path.exists() && matches!(read_meta(&path), Meta::None) {
            set_aside(&path)?;
        }
        files::write(&path, document(entry).as_bytes())
    }
}

/// A version file's text.
fn text_of(strategy: &Strategy) -> String {
    strategy.key() + "\n"
}

/// The index of a folder to add a version to: a new strategy's where the folder gives none.
fn opened(id: &str, folder: Folder, now: &str) -> Entry {
    let first = folder.versions.first().map_or(now, |v| &v.saved_at).to_string();
    let (name, created_at, archived) = match folder.index {
        Some(index) => (index.name, index.created_at, index.archived),
        None => (id.to_string(), first, false),
    };
    Entry {
        id: id.to_string(),
        name,
        created_at,
        archived,
        versions: folder.versions,
        rebuilt: 0,
        lost: folder.lost,
    }
}

/// Rename a damaged meta.json to the first free meta.damaged-<n>.json beside it: its name and notes may still be read
/// by a person.
fn set_aside(path: &Path) -> Result<(), NotWritten> {
    let mut names = (1..).map(|n| path.with_file_name(format!("meta.damaged-{n}.json")));
    let free: PathBuf = names.find(|name| !name.exists()).expect("one of them is free");
    files::rename(path, &free)
}

/// meta.json as Python writes it (canonical.document): sorted keys, indented by 1, a final newline.
fn document(entry: &Entry) -> String {
    let text = |s: &str| PyValue::Str(s.to_string());
    let dict = |pairs: Vec<(&str, PyValue)>| {
        PyValue::Dict(pairs.into_iter().map(|(key, value)| (key.to_string(), value)).collect())
    };
    let version = |v: &Version| {
        dict(vec![
            ("n", PyValue::Int(v.n)),
            ("note", v.note.as_deref().map_or(PyValue::Null, text)),
            ("saved_at", text(&v.saved_at)),
            ("strategy_hash", text(&v.strategy_hash)),
            (
                "strategy_version",
                v.strategy_version.map_or(PyValue::Null, PyValue::Int),
            ),
        ])
    };
    let meta = dict(vec![
        ("archived", PyValue::Bool(entry.archived)),
        ("created_at", text(&entry.created_at)),
        ("format", PyValue::Int(FORMAT)),
        ("id", text(&entry.id)),
        ("name", text(&entry.name)),
        ("versions", PyValue::List(entry.versions.iter().map(version).collect())),
    ]);
    pyjson::dumps(&meta, 1) + "\n"
}
