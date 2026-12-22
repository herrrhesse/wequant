//! Saving and archiving strategies (library.py's save and archive), each under the id's .lock, one file whole at a
//! time: the code, the version, then meta.json, which makes the version known.
//!
//! What does not read is kept as it is (app_only::DIFFERENT_ANSWERS): its number is not used again, and a damaged
//! meta.json is set aside before a rebuilt one takes its place.

use std::fs;
use std::path::{Path, PathBuf};

use wq_core::strategy::{STRATEGY_VERSION, SpecError, Strategy};

use super::{Entry, FORMAT, Folder, Library, Meta, NotRead, Version, check_id, read_code, read_meta, version_files};
use crate::error::Closed;
use crate::files::{self, NotWritten, Prepared};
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
        self.to_write(id)?; // refused before a lock file is made
        let _lock = self.lock(id, now)?;
        let folder = self.to_write(id)?;
        self.check_mode(id, &folder, content.code.is_some())?;
        let created = !self.is_current(id, &folder, content);
        let mut entry = opened(id, folder, now);
        if let Some(name) = name.filter(|name| !name.is_empty()) {
            entry.name = name.to_string();
        }
        if !created {
            self.put_index(id, self.index(&entry)?)?;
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
        self.add(&entry, n, content)?;
        Ok((entry, true))
    }

    /// id with its archived flag set, or cleared (restore); its files are kept.
    pub fn archive(&self, id: &str, restore: bool, now: &str) -> Result<Entry, NotSaved> {
        self.readable(id)?; // refused before a lock file is made
        let _lock = self.lock(id, now)?;
        let mut entry = self.readable(id)?;
        entry.archived = !restore;
        self.put_index(id, self.index(&entry)?)?;
        Ok(entry)
    }

    /// Delete a strategy new_id made whose saving failed.
    pub fn discard(&self, id: &str) {
        let _ = fs::remove_dir_all(self.root.join(id));
    }

    /// The saved strategy id to archive, refused when no version of it reads or its meta.json may not be replaced.
    fn readable(&self, id: &str) -> Result<Entry, NotRead> {
        let entry = self.whole(id)?;
        self.all_lost(&entry).map_or(Ok(entry), Err)
    }

    /// The saved strategy id with all its meta.json says, refused while that cannot be read.
    pub fn whole(&self, id: &str) -> Result<Entry, NotRead> {
        check_id(id)?;
        self.known(id)?.ok_or_else(|| NotRead::unknown(id))?.entry(id)
    }

    /// What id's folder holds, to write in it, its meta.json then replaced.
    fn to_write(&self, id: &str) -> Result<Folder, NotRead> {
        if let Some(folder) = self.known(id)? {
            return Ok(folder);
        }
        match read_meta(&self.meta(id)) {
            Ok(Meta::Newer(format)) => Err(NotRead::newer(id, &format)),
            Ok(_) => Ok(Folder::default()),
            Err(error) => Err(NotRead::Closed(Closed::file(&self.meta(id), error))),
        }
    }

    /// What id's folder holds, refused while its meta.json is there and cannot be read: the names and notes in it may
    /// be whole, and what is written without them would lose them.
    fn known(&self, id: &str) -> Result<Option<Folder>, NotRead> {
        match self.folder(id)? {
            Some(Folder {
                unread: Some(error), ..
            }) => Err(NotRead::Closed(Closed::file(&self.meta(id), error))),
            folder => Ok(folder),
        }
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
        let (files, _) = version_files(&self.root.join(id))?;
        let mut n = after(files.into_keys().next_back().unwrap_or(0))?;
        while form && self.code_file(id, n).exists() {
            n = after(n)?;
        }
        Ok(n)
    }

    /// Put version n of entry, its last: its files, then the meta.json that lists it, all of them written beside their
    /// places before the first is put. When one cannot be put, those this save made are deleted: none was listed.
    fn add(&self, entry: &Entry, n: i64, content: &Content) -> Result<(), NotWritten> {
        let (code_path, path) = (self.code_file(&entry.id, n), self.file(&entry.id, n));
        let code = content.code.map(|code| files::prepare(&code_path, code.as_bytes()));
        let code = code.transpose()?;
        let version = files::prepare(&path, text_of(content.strategy).as_bytes())?;
        let index = self.index(entry)?;
        let mut made = Vec::new();
        let put = || {
            if let Some(code) = code {
                let new = files::is_free(&code_path); // else what a power cut left without its version
                code.put()?;
                made.extend(new.then_some(&code_path));
            }
            version.put_new()?;
            made.push(&path);
            self.put_index(&entry.id, index)
        };
        let put = put();
        if put.is_err() {
            for path in made {
                let _ = fs::remove_file(path);
            }
        }
        put
    }

    fn index(&self, entry: &Entry) -> Result<Prepared, NotWritten> {
        files::prepare(&self.meta(&entry.id), document(entry).as_bytes())
    }

    /// Put id's meta.json. A damaged one is set aside first, and gets its name back when that fails.
    fn put_index(&self, id: &str, index: Prepared) -> Result<(), NotWritten> {
        let path = self.meta(id);
        let found = read_meta(&path).map_err(|error| files::not_written(&path, files::failure(error)))?;
        let damaged = path.exists() && found == Meta::None;
        let aside = damaged.then(|| set_aside(&path)).transpose()?;
        let put = index.put();
        if let (Err(_), Some(aside)) = (&put, aside) {
            let _ = files::rename(&aside, &path);
        }
        put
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
        unread: None,
    }
}

/// Rename a damaged meta.json to the first free meta.damaged-<n>.json beside it: its name and notes may still be read
/// by a person. The name it has then.
fn set_aside(path: &Path) -> Result<PathBuf, NotWritten> {
    let mut names = (1..).map(|n| path.with_file_name(format!("meta.damaged-{n}.json")));
    let free: PathBuf = names.find(|name| !name.exists()).expect("one of them is free");
    files::rename(path, &free)?;
    Ok(free)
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::files::tests::{NO_SYNC, REFUSED, folder};

    const NOW: &str = "2026-01-01T00:00:00+00:00";

    /// The k-th of the strategies to save, as code.
    fn code(k: u32) -> String {
        format!("{{\"max_weight\": {}}}\n", 0.5 / f64::from(k))
    }

    fn strategy(code: &str) -> Strategy {
        Strategy::from_form(&pyjson::form(&pyjson::loads_file(code).unwrap())).unwrap()
    }

    fn save(library: &Library, id: &str, k: u32) -> Result<(Entry, bool), NotSaved> {
        let code = code(k);
        let content = Content {
            strategy: &strategy(&code),
            code: Some(&code),
            note: Some("一条备注"),
        };
        library.save(id, Some("动量"), &content, NOW)
    }

    /// What the folder of id holds but its lock.
    fn files(library: &Library, id: &str) -> BTreeMap<String, Vec<u8>> {
        let items = fs::read_dir(library.root.join(id)).unwrap().map(Result::unwrap);
        let read = items.map(|item| (item.file_name().into_string().unwrap(), fs::read(item.path()).unwrap()));
        read.filter(|(name, _)| name != ".lock").collect()
    }

    /// A rename has given each file its name before its folder is synced: failing there takes no version back.
    #[test]
    fn a_folder_that_cannot_be_synced_fails_no_save() {
        let library = Library::new(folder("no-sync"));
        NO_SYNC.set(true);
        for k in 1..=3 {
            assert!(save(&library, "s1", k).unwrap().1);
        }
        library.archive("s1", false, NOW).unwrap();
        NO_SYNC.set(false);
        let entry = library.entry("s1").unwrap();
        assert_eq!((entry.versions.len(), entry.rebuilt, entry.archived), (3, 0, true));
        assert!(library.unreadable(&entry).is_empty());
        fs::remove_dir_all(&library.root).unwrap();
    }

    /// Whichever of its files a save cannot put, the others it made go, what was there stays, and no temporary file is
    /// left. A code file a power cut left without its version stays too, with either text.
    #[test]
    fn a_save_that_stops_half_way_deletes_only_what_it_made() {
        let library = Library::new(folder("half-saved"));
        let damaged = b"{\"name\": \"\xe5\x8a\xa8".to_vec();
        for (id, extra) in [
            ("plain", None),
            ("left-code", Some(("2.code.json", b"{}".to_vec()))),
            ("damaged-meta", Some(("meta.json", damaged))),
        ] {
            save(&library, id, 1).unwrap();
            if let Some((name, bytes)) = &extra {
                fs::write(library.root.join(id).join(name), bytes).unwrap();
            }
            let before = files(&library, id);
            for refused in ["2.code.json", "2.json", "meta.json"] {
                REFUSED.set(Some(refused));
                let error = save(&library, id, 2).unwrap_err();
                REFUSED.set(None);
                assert!(
                    matches!(&error, NotSaved::Failed(why) if why.path.ends_with(refused)),
                    "{error:?}"
                );
                let mut after = files(&library, id);
                if id == "left-code" {
                    let left = after.insert("2.code.json".into(), b"{}".to_vec());
                    assert!(left.is_some(), "{refused}: what the power cut left is gone");
                }
                assert_eq!(after, before, "{id}: {refused}");
            }
            let (entry, created) = save(&library, id, 2).unwrap();
            assert_eq!((entry.current().n, created), (2, true), "{id}");
        }
        fs::remove_dir_all(&library.root).unwrap();
    }

    /// A newer WeQuant may keep its versions in files this one does not know.
    #[test]
    fn a_newer_meta_json_without_a_version_file_is_not_replaced() {
        let library = Library::new(folder("newer"));
        fs::create_dir(library.root.join("s1")).unwrap();
        fs::write(library.meta("s1"), r#"{"format": 2, "name": "动量"}"#).unwrap();
        let before = files(&library, "s1");
        let error = save(&library, "s1", 1).unwrap_err();
        assert!(matches!(error, NotSaved::Refused(NotRead::Newer(_))), "{error:?}");
        assert_eq!(files(&library, "s1"), before);
        fs::remove_dir_all(&library.root).unwrap();
    }

    /// Another program puts a version's file there while the save runs: it stays.
    #[test]
    fn a_version_file_that_is_there_is_never_replaced() {
        let library = Library::new(folder("taken"));
        let (entry, _) = save(&library, "s1", 1).unwrap();
        fs::write(library.file("s1", 2), "theirs").unwrap();
        let before = files(&library, "s1");
        let content = Content {
            strategy: &strategy("{}"),
            code: Some("{}"),
            note: None,
        };
        let error = library.add(&entry, 2, &content).unwrap_err();
        assert!(matches!(error.why, files::Why::Taken), "{error}");
        assert_eq!(files(&library, "s1"), before);
        fs::remove_dir_all(&library.root).unwrap();
    }
}
