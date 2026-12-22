//! Saved strategies (wequant/strategy/library.py), read only: each id's versions as write-once files <n>.json in
//! <home>/strategies/<id>, indexed by its meta.json; the version files are the truth. Reading takes no lock: Python's
//! save and archive replace each file whole under <id>/.lock, which only they hold.
//!
//! A file WeQuant never writes is damaged, even where Python happens to read it (app_only::DIFFERENT_ANSWERS): a
//! meta.json that does not read as WeQuant writes it is read as missing, its versions rebuilt from their files; a
//! version file that does not read is no version, and reading its strategy says so (version_unreadable); a meta.json
//! of a newer format leaves its strategy out of every list.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use wq_core::canonical::digest;
use wq_core::expr::Value;
use wq_core::strategy::{FormError, STRATEGY_VERSION, SpecError, Strategy, identity};
use wq_store::pytext::repr_str;

use crate::models::{SavedRef, Warning};
use crate::pyjson::{self, PyValue};
use crate::types::Param;

/// The meta.json format this version reads.
pub const FORMAT: i64 = 1;

/// What strategy validate reads of one saved version's index entry (its saved_at and note are checked, not kept).
#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    pub n: i64,
    pub strategy_hash: String,
    /// STRATEGY_VERSION when saved; None: unknown, rebuilt from its file.
    pub strategy_version: Option<i64>,
}

/// What strategy validate reads of a saved strategy's index (its name, creation time and archived flag are checked,
/// not kept): rebuilt counts the versions meta.json and the readable files disagree on, lost names the version files
/// that do not read, in order.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    /// By n, never empty.
    pub versions: Vec<Version>,
    pub rebuilt: usize,
    pub lost: Vec<String>,
}

impl Entry {
    /// Version n (None: the current one), or unknown_version.
    pub fn version(&self, n: Option<i64>) -> Result<&Version, NotRead> {
        let current = self.versions.last().expect("a saved strategy has a version");
        let Some(n) = n else { return Ok(current) };
        self.versions.iter().find(|v| v.n == n).ok_or_else(|| {
            let held: Vec<String> = self.versions.iter().map(|v| v.n.to_string()).collect();
            let message = format!("strategy {} has no version {n}; it has [{}]", self.id, held.join(", "));
            NotRead::NotSaved("unknown_version", message)
        })
    }
}

/// Why a saved version is not read.
#[derive(Debug)]
pub enum NotRead {
    /// unknown_strategy or unknown_version, with Python's message.
    NotSaved(&'static str, String),
    /// A meta.json of a newer format: the message bad_file gives.
    Newer(String),
    /// bad_ref, hash_mismatch.
    Spec(SpecError),
    /// The version's form, as Strategy.from_form refuses it.
    Form(FormError),
}

/// What an id's folder holds.
enum Held {
    Nothing,
    Saved(Entry),
    /// Its meta.json's format, newer than FORMAT.
    Newer(String),
    /// No meta.json to go by and not one version file that reads: those that do not, in order.
    Unreadable(Vec<String>),
}

/// The saved strategies under root (<home>/strategies).
pub struct Library {
    root: PathBuf,
}

impl Library {
    pub fn new(root: PathBuf) -> Library {
        Library { root }
    }

    /// Every saved strategy that reads, archived ones included, by id.
    pub fn entries(&self) -> Vec<Entry> {
        let mut ids: Vec<String> = fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|item| item.file_name().into_string().ok())
            .filter(|name| is_id(name))
            .collect();
        ids.sort();
        ids.iter()
            .filter_map(|id| match self.read(id) {
                Held::Saved(entry) => Some(entry),
                Held::Nothing | Held::Newer(_) | Held::Unreadable(_) => None,
            })
            .collect()
    }

    /// The saved strategy id: bad_ref unless it is an id, unknown_strategy without one, bad_file for a newer format.
    pub fn entry(&self, id: &str) -> Result<Entry, NotRead> {
        if !is_id(id) {
            let message = format!(
                "{} is not a strategy id: a-z, 0-9 and -, 1 to 40, not starting with -",
                repr_str(id)
            );
            return Err(NotRead::Spec(SpecError::new("bad_ref", vec!["id".into()], message)));
        }
        match self.read(id) {
            Held::Saved(entry) => Ok(entry),
            Held::Nothing => Err(NotRead::NotSaved(
                "unknown_strategy",
                format!("no saved strategy {}", repr_str(id)),
            )),
            Held::Unreadable(lost) => {
                let message = format!("{id}: none of its version files can be read: {}", lost.join("、"));
                Err(NotRead::Spec(SpecError::new("hash_mismatch", Vec::new(), message)))
            }
            Held::Newer(format) => Err(NotRead::Newer(format!(
                "{id} was saved by a newer WeQuant: its meta.json has format {format}, this version reads format \
                 {FORMAT}; update WeQuant to read it"
            ))),
        }
    }

    /// Version n of id (None: the current one) with its strategy, its formulas compiled anew from their text;
    /// hash_mismatch if its file was changed or does not read.
    pub fn load(&self, id: &str, n: Option<i64>) -> Result<(Entry, Version, Strategy), NotRead> {
        let entry = self.entry(id)?;
        let version = entry.version(n)?.clone();
        let form = read_form(&self.root.join(id).join(format!("{}.json", version.n)));
        let Some(form) = form.filter(|form| digest(&identity(form)) == version.strategy_hash) else {
            let message = format!(
                "{id}@{} was changed after it was saved: its hash is no longer {}",
                version.n, version.strategy_hash
            );
            return Err(NotRead::Spec(SpecError::new("hash_mismatch", Vec::new(), message)));
        };
        let strategy = Strategy::from_form(&form).map_err(NotRead::Form)?;
        Ok((entry, version, strategy))
    }

    /// Every saved version with this content, archived strategies included.
    pub fn saved_as(&self, strategy_hash: &str) -> Vec<SavedRef> {
        let entries = self.entries();
        let saved = entries.iter().flat_map(|e| e.versions.iter().map(move |v| (e, v)));
        saved
            .filter(|(_, v)| v.strategy_hash == strategy_hash)
            .map(|(e, v)| SavedRef {
                id: e.id.clone(),
                n: v.n,
            })
            .collect()
    }

    /// id's index, rebuilt from the version files where meta.json disagrees with them or does not read.
    fn read(&self, id: &str) -> Held {
        let directory = self.root.join(id);
        let (files, mut lost) = version_files(&directory);
        if files.is_empty() && lost.is_empty() {
            return Held::Nothing;
        }
        let indexed: BTreeMap<i64, Version> = match read_meta(&directory.join("meta.json")) {
            Meta::Newer(format) => return Held::Newer(format),
            Meta::Read(versions) => versions.into_iter().map(|v| (v.n, v)).collect(),
            Meta::None => BTreeMap::new(),
        };
        let mut versions = Vec::new();
        for (&n, path) in &files {
            match indexed.get(&n).cloned().or_else(|| rebuilt(n, path)) {
                Some(version) => versions.push(version),
                None => lost.push(n.to_string()),
            }
        }
        lost.sort_by(|a, b| (a.len(), a).cmp(&(b.len(), b)));
        if versions.is_empty() {
            return Held::Unreadable(lost);
        }
        let read: Vec<i64> = versions.iter().map(|v| v.n).collect();
        let rebuilt = read.iter().filter(|n| !indexed.contains_key(n)).count()
            + indexed.keys().filter(|n| !files.contains_key(n)).count();
        Held::Saved(Entry {
            id: id.to_string(),
            versions,
            rebuilt,
            lost,
        })
    }
}

/// What reading a saved version cannot vouch for, as warnings: strategy_version_changed, meta_rebuilt,
/// version_unreadable (the App's), formula_recompiled.
pub fn read_warnings(entry: &Entry, version: &Version, strategy: &Strategy) -> Vec<Warning> {
    let mut found = Vec::new();
    if let Some(saved) = version.strategy_version.filter(|&v| v != STRATEGY_VERSION) {
        let text =
            format!("saved under STRATEGY_VERSION {saved}, read under {STRATEGY_VERSION}: its meaning may differ");
        let params = [("saved", Param::Int(saved)), ("current", Param::Int(STRATEGY_VERSION))];
        found.push(warning("strategy_version_changed", text, params));
    }
    if entry.rebuilt > 0 {
        let versions = entry.rebuilt;
        let text =
            format!("meta.json disagreed with the version files on {versions} versions; the files were read instead");
        found.push(warning(
            "meta_rebuilt",
            text,
            [("versions", Param::Int(versions as i64))],
        ));
    }
    if !entry.lost.is_empty() {
        let (count, versions) = (entry.lost.len(), entry.lost.join("、"));
        let text = format!("{count} version files cannot be read and were left out: {versions}");
        let params = [("count", Param::Int(count as i64)), ("versions", Param::Str(versions))];
        found.push(warning("version_unreadable", text, params));
    }
    let now = strategy.hash();
    if now != version.strategy_hash {
        let saved = &version.strategy_hash;
        let text =
            format!("its formulas compile to other trees than when saved: the strategy now hashes {now}, not {saved}");
        let params = [("saved", Param::Str(saved.clone())), ("now", Param::Str(now))];
        found.push(warning("formula_recompiled", text, params));
    }
    found
}

pub(crate) fn warning<const N: usize>(code: &str, text: String, params: [(&str, Param); N]) -> Warning {
    Warning {
        code: code.to_string(),
        text,
        params: params
            .into_iter()
            .map(|(k, v)| (k.to_string(), Some(v)))
            .collect::<IndexMap<_, _>>(),
    }
}

/// library.ID: a-z, 0-9 and -, 1 to 40, not starting with -.
fn is_id(id: &str) -> bool {
    let ok = |b: &u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    let bytes = id.as_bytes();
    (1..=40).contains(&bytes.len()) && ok(&bytes[0]) && bytes[1..].iter().all(|b| ok(b) || *b == b'-')
}

/// The version files of a folder by n, and the names of those whose n is beyond i64 (lost).
fn version_files(directory: &Path) -> (BTreeMap<i64, PathBuf>, Vec<String>) {
    let (mut files, mut lost) = (BTreeMap::new(), Vec::new());
    for item in fs::read_dir(directory).into_iter().flatten().flatten() {
        let Ok(name) = item.file_name().into_string() else {
            continue;
        };
        let Some(digits) = name.strip_suffix(".json") else {
            continue;
        };
        let digits_only = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
        if !digits_only || digits.starts_with('0') {
            continue;
        }
        match digits.parse::<i64>() {
            Ok(n) => {
                files.insert(n, item.path());
            }
            Err(_) => lost.push(digits.to_string()),
        }
    }
    (files, lost)
}

/// The index entry of a version file meta.json does not list, its strategy version unknown; None if the file does
/// not read.
fn rebuilt(n: i64, path: &Path) -> Option<Version> {
    let form = read_form(path)?;
    Some(Version {
        n,
        strategy_hash: digest(&identity(&form)),
        strategy_version: None,
    })
}

/// A version file's form; None unless it is UTF-8 JSON of finite numbers (what canonical can hash).
fn read_form(path: &Path) -> Option<Value> {
    let form = pyjson::form(&read_json(path)?);
    finite(&form).then_some(form)
}

fn read_json(path: &Path) -> Option<PyValue> {
    let text = String::from_utf8(fs::read(path).ok()?).ok()?;
    pyjson::loads_file(&text)
}

fn finite(value: &Value) -> bool {
    match value {
        Value::Float(x) => x.is_finite(),
        Value::List(items) => items.iter().all(finite),
        Value::Dict(pairs) => pairs.iter().all(|(_, v)| finite(v)),
        _ => true,
    }
}

#[derive(Debug, PartialEq)]
enum Meta {
    /// Missing, or damaged: read as missing.
    None,
    /// Its versions.
    Read(Vec<Version>),
    /// Of a newer format: the format, as written.
    Newer(String),
}

fn read_meta(path: &Path) -> Meta {
    read_json(path).map_or(Meta::None, |found| meta_of(&found))
}

/// A meta.json's value as the App reads it.
fn meta_of(found: &PyValue) -> Meta {
    let PyValue::Dict(pairs) = found else {
        return Meta::None;
    };
    let get = |key: &str| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    match get("format") {
        Some(PyValue::Int(FORMAT)) => {}
        Some(PyValue::Int(n)) if *n > FORMAT => return Meta::Newer(n.to_string()),
        Some(PyValue::BigInt(digits)) if !digits.starts_with('-') => return Meta::Newer(digits.clone()),
        _ => return Meta::None,
    }
    let written = matches!(get("name"), Some(PyValue::Str(_)))
        && matches!(get("created_at"), Some(PyValue::Str(_)))
        && matches!(get("archived"), Some(PyValue::Bool(_)));
    let versions = match get("versions") {
        Some(PyValue::List(items)) if written => items.iter().map(meta_version).collect::<Option<Vec<_>>>(),
        _ => None,
    };
    versions.map_or(Meta::None, Meta::Read)
}

/// One version of meta.json: exactly n, strategy_hash, saved_at, strategy_version and note, of WeQuant's types.
fn meta_version(value: &PyValue) -> Option<Version> {
    let PyValue::Dict(pairs) = value else { return None };
    const KEYS: [&str; 5] = ["n", "strategy_hash", "saved_at", "strategy_version", "note"];
    if !pairs.iter().all(|(k, _)| KEYS.contains(&k.as_str())) {
        return None;
    }
    let get = |key: &str| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    let note = matches!(get("note")?, PyValue::Str(_) | PyValue::Null);
    match (
        get("n")?,
        get("strategy_hash")?,
        get("saved_at")?,
        get("strategy_version")?,
    ) {
        (PyValue::Int(n), PyValue::Str(hash), PyValue::Str(_), version) if note => Some(Version {
            n: *n,
            strategy_hash: hash.clone(),
            strategy_version: match version {
                PyValue::Int(v) => Some(*v),
                PyValue::Null => None,
                _ => return None,
            },
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(text: &str) -> Meta {
        meta_of(&pyjson::loads_file(text).expect("JSON"))
    }

    const VERSION: &str = r#"{"n": 1, "strategy_hash": "abc", "saved_at": "t", "strategy_version": 2, "note": null}"#;

    /// A meta.json of format 1 with these fields, then these versions.
    fn written(fields: &str, versions: &str) -> String {
        format!(r#"{{"format": 1, "id": "s", {fields}, "versions": [{versions}]}}"#)
    }

    const FIELDS: &str = r#""name": "s", "created_at": "t", "archived": false"#;

    #[test]
    fn a_meta_json_reads_only_as_wequant_writes_it() {
        let read = Meta::Read(vec![Version {
            n: 1,
            strategy_hash: "abc".into(),
            strategy_version: Some(2),
        }]);
        assert_eq!(meta(&written(FIELDS, VERSION)), read);
        let damaged = [
            written(r#""name": 5, "created_at": "t", "archived": false"#, VERSION),
            written(r#""name": "s", "archived": false"#, VERSION),
            written(r#""name": "s", "created_at": "t", "archived": "no""#, VERSION),
            written(FIELDS, &VERSION.replace(r#""n": 1"#, r#""n": 1.0"#)),
            written(FIELDS, &VERSION.replace(r#""n": 1"#, r#""n": true"#)),
            written(
                FIELDS,
                &VERSION.replace(r#""strategy_hash": "abc""#, r#""strategy_hash": 7"#),
            ),
            written(FIELDS, &VERSION.replace(r#""saved_at": "t""#, r#""saved_at": null"#)),
            written(
                FIELDS,
                &VERSION.replace(r#""strategy_version": 2"#, r#""strategy_version": true"#),
            ),
            written(FIELDS, &VERSION.replace(r#""note": null"#, r#""note": 5"#)),
            written(
                FIELDS,
                &VERSION.replace(r#""note": null"#, r#""note": null, "extra": 1"#),
            ),
            written(FIELDS, &VERSION.replace(r#", "note": null"#, "")),
            written(FIELDS, "5"),
            written(FIELDS, VERSION).replace(r#""format": 1"#, r#""format": 1.0"#),
            written(FIELDS, VERSION).replace(r#""format": 1"#, r#""format": true"#),
            written(FIELDS, VERSION).replace(r#""format": 1"#, r#""format": "1""#),
            written(FIELDS, VERSION).replace(r#""format": 1, "#, ""),
            format!(r#"{{"format": 1, {FIELDS}, "versions": {VERSION}}}"#),
            "[]".into(),
        ];
        for text in damaged {
            assert_eq!(meta(&text), Meta::None, "{text}");
        }
    }

    #[test]
    fn only_an_integer_format_above_1_is_newer() {
        let with = |format: &str| meta(&format!(r#"{{"format": {format}, "versions": "anything"}}"#));
        assert_eq!(with("2"), Meta::Newer("2".into()));
        let big = "1000000000000000000000000000000";
        assert_eq!(with(big), Meta::Newer(big.into()));
        for format in ["0", "-3", "-1000000000000000000000000000000", "2.0", "\"2\"", "null"] {
            assert_eq!(with(format), Meta::None, "{format}");
        }
    }

    #[test]
    fn a_strategy_id_is_lower_case_letters_digits_and_dashes_not_first() {
        for id in ["a", "0", "s-1f2e", &"x".repeat(40)] {
            assert!(is_id(id), "{id}");
        }
        for id in ["", "-a", "A", "a_b", "a.b", "a/b", "ä", &"x".repeat(41)] {
            assert!(!is_id(id), "{id}");
        }
    }
}
