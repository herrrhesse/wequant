//! Stock pools (wequant/pools/book.py): the user's named lists of stocks, one file each, <home>/pools/<id>.json.
//!
//! As with the saved strategies (library.rs), a file WeQuant never writes is damaged and one the system does not let the
//! App read may be whole: neither is taken for a pool that is gone, and neither is written over or deleted. The file's
//! name is the pool's id, whatever the file says (app_only::DIFFERENT_ANSWERS).

pub mod parse;

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use wq_core::expr::is_code;
use wq_core::strategy::{Key, SpecError};
use wq_store::pytext::repr_str;
use wq_store::pyunicode::is_space;

use crate::error::Closed;
use crate::files::{self, NotWritten, is_absent};
use crate::pyjson::{self, Format, PyValue};

/// The format of a pool file this version reads and writes.
const FORMAT: i64 = 1;

/// A named list of stocks, in the user's order.
#[derive(Clone, Debug, PartialEq)]
pub struct StockPool {
    pub id: String,
    pub name: String,
    pub codes: Vec<String>,
    pub created_at: String,
    pub modified_at: String,
}

/// Why a pool is not read.
#[derive(Debug)]
pub enum NotRead {
    /// There is no such pool.
    Unknown(String),
    /// Its file is not as WeQuant writes it.
    Damaged(PathBuf),
    /// A newer WeQuant wrote its file, in this format.
    Newer(PathBuf, String),
    /// A file of the pools folder that is named as no pool is.
    Misnamed(PathBuf),
    /// The system does not let the App read its file, or the folder: what it holds is not known.
    Closed(Closed),
}

/// Why a pool was not saved or deleted; its file is as it was.
#[derive(Debug)]
pub enum NotSaved {
    Refused(NotRead),
    /// An empty name, or a bad or repeated code.
    Spec(SpecError),
    /// The pools folder is a link to outside the data root: OutsideRoot's message.
    Outside(String),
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

/// The pools of a data root: those that read, oldest first, and the other files by name with why.
#[derive(Debug, Default)]
pub struct Listed {
    pub pools: Vec<StockPool>,
    pub unreadable: Vec<(String, NotRead)>,
}

/// The stock pools of a data root.
pub struct PoolBook {
    home: PathBuf,
    root: PathBuf,
}

impl PoolBook {
    pub fn new(home: &Path) -> PoolBook {
        PoolBook {
            home: home.to_path_buf(),
            root: home.join("pools"),
        }
    }

    /// Every pool; refused when the folder of them all is not listed.
    pub fn listed(&self) -> Result<Listed, NotRead> {
        let mut found = Listed::default();
        for name in self.file_names()? {
            let path = self.root.join(&name);
            let id = name.strip_suffix(".json").filter(|id| is_id(id));
            let Some(id) = id else {
                found.unreadable.push((name, NotRead::Misnamed(path)));
                continue;
            };
            match self.load(id) {
                Ok(pool) => found.pools.push(pool),
                Err(NotRead::Unknown(_)) => {} // deleted meanwhile
                Err(why) => found.unreadable.push((name, why)),
            }
        }
        found
            .pools
            .sort_by(|a, b| (&a.created_at, &a.id).cmp(&(&b.created_at, &b.id)));
        Ok(found)
    }

    /// The names of the pools folder's files that Python takes for pools (p-*.json), in order; none without a folder.
    fn file_names(&self) -> Result<Vec<String>, NotRead> {
        let listed = fs::read_dir(&self.root).and_then(|items| items.collect::<io::Result<Vec<_>>>());
        let items = match listed {
            Ok(items) => items,
            Err(error) if is_absent(&error) => return Ok(Vec::new()),
            Err(error) => return Err(NotRead::Closed(Closed::folder(&self.root, error))),
        };
        let files = items.iter().filter(|item| !item.path().is_dir());
        let mut names: Vec<String> = files
            .map(|item| item.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("p-") && name.ends_with(".json"))
            .collect();
        names.sort();
        Ok(names)
    }

    /// The pool id.
    pub fn load(&self, id: &str) -> Result<StockPool, NotRead> {
        let unknown = || NotRead::Unknown(format!("no stock pool {}", repr_str(id)));
        if !is_id(id) {
            return Err(unknown());
        }
        let path = self.file(id);
        match files::read(&path) {
            Ok(bytes) => read(id, &path, bytes),
            Err(error) if is_absent(&error) || path.is_dir() => Err(unknown()),
            Err(error) => Err(NotRead::Closed(Closed::file(&path, error))),
        }
    }

    /// Pool id renamed and refilled, or a new one with the first free id token gives.
    pub fn save(
        &self,
        name: &str,
        codes: Vec<String>,
        id: Option<&str>,
        now: &str,
        token: fn() -> String,
    ) -> Result<StockPool, NotSaved> {
        check(name, &codes).map_err(NotSaved::Spec)?;
        let created_at = id.map(|id| self.load(id)).transpose()?.map(|pool| pool.created_at);
        let pool = StockPool {
            id: id.map_or_else(|| self.new_id(token), str::to_string),
            name: name.to_string(),
            codes,
            created_at: created_at.unwrap_or_else(|| now.to_string()),
            modified_at: now.to_string(),
        };
        self.check_inside()?;
        let content = files::prepare(&self.file(&pool.id), document(&pool).as_bytes())?;
        match id {
            Some(_) => content.put()?,
            None => content.put_new()?,
        }
        Ok(pool)
    }

    /// Remove pool id, which is returned.
    pub fn delete(&self, id: &str) -> Result<StockPool, NotSaved> {
        let pool = self.load(id)?;
        self.check_inside()?;
        files::remove(&self.file(id))?;
        Ok(pool)
    }

    fn file(&self, id: &str) -> PathBuf {
        self.root.join(format!("{id}.json"))
    }

    fn new_id(&self, token: fn() -> String) -> String {
        loop {
            let id = format!("p-{}", token());
            if fs::symlink_metadata(self.file(&id)).is_err() {
                return id;
            }
        }
    }

    /// Refuse a pools folder that a link leads out of the data root (files.check_inside).
    fn check_inside(&self) -> Result<(), NotSaved> {
        let (Ok(root), Ok(home)) = (fs::canonicalize(&self.root), fs::canonicalize(&self.home)) else {
            return Ok(()); // no folder yet: it is made in the data root
        };
        if root.starts_with(home) {
            return Ok(());
        }
        Err(NotSaved::Outside(format!(
            "{} resolves outside the data root {}; refusing to write or delete there",
            self.root.display(),
            self.home.display()
        )))
    }
}

/// p- and the eight lowercase hexadecimal digits Python's pool book gives every new pool.
fn is_id(id: &str) -> bool {
    let digits = id.strip_prefix("p-").unwrap_or_default().as_bytes();
    digits.len() == 8 && digits.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn check(name: &str, codes: &[String]) -> Result<(), SpecError> {
    if name.chars().all(is_space) {
        let loc = vec!["name".into()];
        return Err(SpecError::new("out_of_range", loc, "a pool's name is not empty"));
    }
    let mut seen = HashSet::new();
    for (i, code) in codes.iter().enumerate() {
        let refused = |rule: &'static str, why: &str| {
            let loc: Vec<Key> = vec!["codes".into(), i.into()];
            Err(SpecError::new(rule, loc, format!("{} {why}", repr_str(code))))
        };
        if !is_code(code) {
            return refused("wrong_type", "is not a code such as 600000.SH");
        }
        if !seen.insert(code) {
            return refused("duplicate_value", "is given twice");
        }
    }
    Ok(())
}

/// The pool of a file's bytes.
fn read(id: &str, path: &Path, bytes: Vec<u8>) -> Result<StockPool, NotRead> {
    let damaged = || NotRead::Damaged(path.to_path_buf());
    let text = String::from_utf8(bytes).map_err(|_| damaged())?;
    let found = pyjson::loads_file(&text).ok_or_else(damaged)?;
    match pyjson::format_of(&found, FORMAT) {
        Format::Known => pool_of(id, &found).ok_or_else(damaged),
        Format::Newer(format) => Err(NotRead::Newer(path.to_path_buf(), format)),
        Format::Unknown => Err(damaged()),
    }
}

/// The pool a file's value says; None unless it has every key, of its type.
fn pool_of(id: &str, found: &PyValue) -> Option<StockPool> {
    let text = |value: &PyValue| match value {
        PyValue::Str(text) => Some(text.clone()),
        _ => None,
    };
    let PyValue::List(codes) = found.get("codes")? else {
        return None;
    };
    text(found.get("id")?)?;
    Some(StockPool {
        id: id.to_string(),
        name: text(found.get("name")?)?,
        codes: codes.iter().map(text).collect::<Option<_>>()?,
        created_at: text(found.get("created_at")?)?,
        modified_at: text(found.get("modified_at")?)?,
    })
}

/// A pool file as Python writes it (canonical.document): sorted keys, indented by 1, a final newline.
fn document(pool: &StockPool) -> String {
    let text = |text: &String| PyValue::Str(text.clone());
    let pairs = [
        ("codes", PyValue::List(pool.codes.iter().map(text).collect())),
        ("created_at", text(&pool.created_at)),
        ("format", PyValue::Int(FORMAT)),
        ("id", text(&pool.id)),
        ("modified_at", text(&pool.modified_at)),
        ("name", text(&pool.name)),
    ];
    let pairs = pairs.into_iter().map(|(key, value)| (key.to_string(), value));
    pyjson::dumps(&PyValue::Dict(pairs.collect()), 1) + "\n"
}
