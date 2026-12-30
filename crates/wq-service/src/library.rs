//! Saved strategies (wequant/strategy/library.py): each id's versions as write-once files <n>.json in
//! <home>/strategies/<id>, indexed by its meta.json; the version files are the truth. Reading takes no lock: save and
//! archive (write.rs), here and in Python, replace each file whole under <id>/.lock, which only they hold.
//!
//! A file WeQuant never writes is damaged: a
//! meta.json that does not read as WeQuant writes it is read as missing, its versions rebuilt from their files; a
//! version file that does not read is no version, and reading its strategy says so (version_unreadable); a strategy
//! without one version that opens is refused, and strategy_list names it.
//!
//! What a newer WeQuant saved is sound, and nothing is written over it: a strategy with a meta.json of a newer format
//! is refused whole, as what its files mean is not known; else only the versions with something this program does not
//! know are.
//!
//! What the system does not let the App read (no permission, open in another program) may be whole: a folder it does
//! not list is refused, never taken for an empty one, and a meta.json is kept from every write, its versions meanwhile
//! read from their files (meta_unreadable).

mod write;

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use indexmap::IndexMap;
use wq_core::canonical::digest;
use wq_core::expr::Value;
use wq_core::strategy::{FormError, STRATEGY_MEANING, STRATEGY_VERSION, SpecError, Strategy, identity};
use wq_store::date;
use wq_store::pytext::repr_str;

use crate::error::Closed;
use crate::files::{self, is_absent};
use crate::models::{SavedRef, StrategyMode, Warning};
use crate::pyjson::{self, Format, PyValue};
use crate::types::Param;

pub use write::{Content, NotSaved};

/// The meta.json format this version reads.
pub const FORMAT: i64 = 1;

/// One saved version's index entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    pub n: i64,
    pub strategy_hash: String,
    /// UTC ISO 8601 to the second, with offset.
    pub saved_at: String,
    /// Strategy::version when saved; None: unknown, rebuilt from its file.
    pub strategy_version: Option<i64>,
    pub note: Option<String>,
}

impl Version {
    /// Whether a newer WeQuant saved this version, whose file holds form, with what this program does not know or
    /// hashes otherwise. One it knows all of opens, with strategy_version_changed.
    fn is_newer(&self, form: &Value) -> bool {
        let known = || digest(&identity(form)) == self.strategy_hash && Strategy::from_form(form).is_ok();
        self.strategy_version.is_some_and(|saved| saved > STRATEGY_VERSION) && !known()
    }
}

/// Why a version of a strategy does not open.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fault {
    /// Its file does not read, or its code.
    Damaged,
    /// A newer WeQuant saved it (Version::is_newer).
    Newer,
}

/// A saved strategy's index: rebuilt counts the versions meta.json and the readable files disagree on, lost names the
/// version files meta.json does not list that do not read, in order; unread is why the system does not let meta.json be
/// read, whose versions and name then come from the files.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub archived: bool,
    /// By n, never empty.
    pub versions: Vec<Version>,
    pub rebuilt: usize,
    pub lost: Vec<String>,
    pub unread: Option<String>,
}

impl Entry {
    /// The newest version.
    pub fn current(&self) -> &Version {
        self.versions.last().expect("a saved strategy has a version")
    }

    /// Version n (None: the current one), or unknown_version.
    pub fn version(&self, n: Option<i64>) -> Result<&Version, NotRead> {
        let Some(n) = n else { return Ok(self.current()) };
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
    /// What a newer WeQuant saved, a strategy or one version of it: the message saved_by_newer gives.
    Newer(String),
    /// bad_ref, hash_mismatch.
    Spec(SpecError),
    /// The version's form, as Strategy.from_form refuses it.
    Form(FormError),
    /// A folder or a meta.json the system does not let the App read: what it holds is not known.
    Closed(Closed),
}

impl NotRead {
    fn unknown(id: &str) -> NotRead {
        NotRead::NotSaved("unknown_strategy", format!("no saved strategy {}", repr_str(id)))
    }

    /// saved_by_newer for a meta.json of a newer format.
    fn newer(id: &str, format: &str) -> NotRead {
        NotRead::Newer(format!(
            "{id} was saved by a newer WeQuant: its meta.json has format {format}, this version reads format {FORMAT}; \
             update WeQuant to read it"
        ))
    }

    /// saved_by_newer for version n, beside others that open.
    fn newer_version(id: &str, n: i64) -> NotRead {
        NotRead::Newer(format!(
            "{id}@{n} was saved by a newer WeQuant, with what this one does not know; update WeQuant to read it"
        ))
    }

    /// saved_by_newer for a strategy none of whose versions opens, some of them for that.
    fn every_version_newer(id: &str) -> NotRead {
        NotRead::Newer(format!(
            "{id} was saved by a newer WeQuant: none of its versions opens in this one; update WeQuant to read it"
        ))
    }

    /// hash_mismatch for version n, whose file does not read.
    fn version(id: &str, n: i64) -> NotRead {
        NotRead::Spec(SpecError::new(
            "hash_mismatch",
            Vec::new(),
            format!("{id}@{n}: its file cannot be read"),
        ))
    }

    /// hash_mismatch for a strategy none of whose versions reads.
    fn every_version(id: &str, versions: &[String]) -> NotRead {
        let message = format!("{id}: none of its version files can be read: {}", versions.join("、"));
        NotRead::Spec(SpecError::new("hash_mismatch", Vec::new(), message))
    }
}

/// The saved strategies by id: those with a version that reads, and the others with why and their name if meta.json
/// gives one.
#[derive(Default)]
pub struct Listed {
    pub entries: Vec<Entry>,
    pub unreadable: Vec<(String, Option<String>, NotRead)>,
}

impl Listed {
    /// Every saved version with this content, archived strategies included; none of a strategy that cannot be opened.
    pub fn saved_as(&self, strategy_hash: &str) -> Vec<SavedRef> {
        let saved = self.entries.iter().flat_map(|e| e.versions.iter().map(move |v| (e, v)));
        saved
            .filter(|(_, v)| v.strategy_hash == strategy_hash)
            .map(|(e, v)| SavedRef {
                id: e.id.clone(),
                n: v.n,
            })
            .collect()
    }

    /// Every strategy's name, those that cannot be opened included: by its id where its meta.json gives none, as a
    /// rebuilt one is named.
    pub fn names(&self) -> HashSet<String> {
        let unreadable = self
            .unreadable
            .iter()
            .map(|(id, name, _)| name.as_ref().unwrap_or(id).clone());
        self.entries.iter().map(|e| e.name.clone()).chain(unreadable).collect()
    }
}

/// The saved strategies under root (<home>/strategies).
pub struct Library {
    root: PathBuf,
}

impl Library {
    pub fn new(root: PathBuf) -> Library {
        Library { root }
    }

    /// Every saved strategy, archived ones included; refused when the folder of them all is not listed.
    pub fn listed(&self) -> Result<Listed, NotRead> {
        let mut ids = names_in(&self.root)?;
        ids.retain(|name| is_id(name));
        ids.sort();
        let (mut entries, mut unreadable) = (Vec::new(), Vec::new());
        for id in ids {
            let Some(read) = self.read(&id).transpose() else {
                continue;
            };
            match read.and_then(|entry| self.none_opens(&entry).map_or(Ok(entry), Err)) {
                Ok(entry) => entries.push(entry),
                Err(why) => {
                    let name = name_of(&self.meta(&id));
                    unreadable.push((id, name, why));
                }
            }
        }
        Ok(Listed { entries, unreadable })
    }

    /// Every saved version with this content (Listed::saved_as); none where the library is not listed, as it only adds
    /// to an answer.
    pub fn saved_as(&self, strategy_hash: &str) -> Vec<SavedRef> {
        self.listed().unwrap_or_default().saved_as(strategy_hash)
    }

    /// The saved strategy id: bad_ref unless it is an id, unknown_strategy without one, saved_by_newer for a newer
    /// format.
    pub fn entry(&self, id: &str) -> Result<Entry, NotRead> {
        check_id(id)?;
        self.read(id)?.ok_or_else(|| NotRead::unknown(id))
    }

    /// Version n of id (None: the current one) with its strategy, its formulas compiled anew from their text;
    /// hash_mismatch if its file was changed or does not read, saved_by_newer if a newer WeQuant's. Never another
    /// version in its place: every operation on a saved strategy reads it here.
    pub fn load(&self, id: &str, n: Option<i64>) -> Result<(Entry, Version, Strategy), NotRead> {
        let entry = self.entry(id)?;
        let version = entry.version(n)?.clone();
        let Some(form) = read_form(&self.file(id, version.n)) else {
            return Err(self.refusal(&entry, version.n));
        };
        if version.is_newer(&form) {
            return Err(self.refusal(&entry, version.n));
        }
        if digest(&identity(&form)) != version.strategy_hash {
            let message = format!(
                "{id}@{} was changed after it was saved: its hash is no longer {}",
                version.n, version.strategy_hash
            );
            return Err(NotRead::Spec(SpecError::new("hash_mismatch", Vec::new(), message)));
        }
        let strategy = Strategy::from_form(&form).map_err(NotRead::Form)?;
        Ok((entry, version, strategy))
    }

    /// The text a version of entry was written as, byte for byte; None for a version saved from the form.
    pub fn code(&self, entry: &Entry, version: &Version) -> Result<Option<String>, NotRead> {
        let newer = self.fault(&entry.id, version) == Some(Fault::Newer);
        let code = read_code(&self.code_file(&entry.id, version.n)).filter(|_| !newer);
        code.ok_or_else(|| self.refusal(entry, version.n))
    }

    /// The versions of entry that do not open, by number, and why; those meta.json does not list included, not those
    /// whose number is beyond i64. Reading one of them is refused.
    pub fn unreadable(&self, entry: &Entry) -> Vec<(i64, Fault)> {
        let faulty = |v: &Version| Some((v.n, self.fault(&entry.id, v)?));
        let lost = entry
            .lost
            .iter()
            .filter_map(|n| Some((n.parse().ok()?, Fault::Damaged)));
        let mut found: Vec<_> = entry.versions.iter().filter_map(faulty).chain(lost).collect();
        found.sort_unstable_by_key(|&(n, _)| n);
        found
    }

    /// Why version n of entry, which does not open, is refused.
    pub fn refusal(&self, entry: &Entry, n: i64) -> NotRead {
        let newer = |v: &Version| v.n == n && self.fault(&entry.id, v) == Some(Fault::Newer);
        self.none_opens(entry)
            .unwrap_or_else(|| match entry.versions.iter().any(newer) {
                true => NotRead::newer_version(&entry.id, n),
                false => NotRead::version(&entry.id, n),
            })
    }

    /// The refusal of entry when no version of it opens; the current one is tried first, and the first that opens ends
    /// the search.
    fn none_opens(&self, entry: &Entry) -> Option<NotRead> {
        self.none_of(&entry.id, &entry.versions, &entry.lost)
    }

    /// none_opens of id's versions, and of those lost.
    fn none_of(&self, id: &str, versions: &[Version], lost: &[String]) -> Option<NotRead> {
        let mut newer = false;
        for version in versions.iter().rev() {
            newer |= self.fault(id, version)? == Fault::Newer; // None: this one opens
        }
        if newer {
            return Some(NotRead::every_version_newer(id));
        }
        let listed = versions.iter().map(|v| v.n.to_string());
        let lost = in_order(listed.chain(lost.iter().cloned()).collect());
        Some(NotRead::every_version(id, &lost))
    }

    /// Why a version of id does not open; None: it does, unless it was changed by hand.
    fn fault(&self, id: &str, version: &Version) -> Option<Fault> {
        match read_form(&self.file(id, version.n)) {
            Some(form) if version.is_newer(&form) => Some(Fault::Newer),
            Some(_) if read_code(&self.code_file(id, version.n)).is_some() => None,
            _ => Some(Fault::Damaged),
        }
    }

    /// code when version n of id was written as code, else form.
    pub fn mode(&self, id: &str, n: i64) -> StrategyMode {
        match self.code_file(id, n).exists() {
            true => StrategyMode::Code,
            false => StrategyMode::Form,
        }
    }

    fn file(&self, id: &str, n: i64) -> PathBuf {
        self.root.join(id).join(format!("{n}.json"))
    }

    fn code_file(&self, id: &str, n: i64) -> PathBuf {
        self.root.join(id).join(format!("{n}.code.json"))
    }

    fn meta(&self, id: &str) -> PathBuf {
        self.root.join(id).join("meta.json")
    }

    /// id's index, rebuilt from the version files where meta.json disagrees with them or does not read; None without a
    /// version file.
    fn read(&self, id: &str) -> Result<Option<Entry>, NotRead> {
        self.folder(id)?.map(|folder| folder.entry(id)).transpose()
    }

    /// What id's folder holds; None without a version file.
    fn folder(&self, id: &str) -> Result<Option<Folder>, NotRead> {
        let (files, mut lost) = version_files(&self.root.join(id))?;
        if files.is_empty() && lost.is_empty() {
            return Ok(None);
        }
        let (found, unread) = match read_meta(&self.meta(id)) {
            Ok(found) => (found, None),
            Err(error) => (Meta::None, Some(error)),
        };
        let index = match found {
            Meta::Newer(format) => return Err(NotRead::newer(id, &format)),
            Meta::Read(index) => Some(index),
            Meta::None => None,
        };
        let indexed: BTreeMap<i64, Version> = index
            .iter()
            .flat_map(|index| &index.versions)
            .map(|v| (v.n, v.clone()))
            .collect();
        let mut versions = Vec::new();
        for (&n, path) in &files {
            match indexed.get(&n).cloned().or_else(|| rebuilt(n, path)) {
                Some(version) => versions.push(version),
                None => lost.push(n.to_string()),
            }
        }
        let unlisted = versions.iter().filter(|v| !indexed.contains_key(&v.n)).count();
        let gone = indexed.keys().filter(|n| !files.contains_key(n)).count();
        let rebuilt = if unread.is_none() { unlisted + gone } else { 0 }; // unread tells more
        Ok(Some(Folder {
            index,
            versions,
            rebuilt,
            lost: in_order(lost),
            unread,
        }))
    }
}

/// A strategy's folder read: its meta.json, and Entry's versions (perhaps none), rebuilt, lost and unread.
#[derive(Default)]
struct Folder {
    index: Option<Index>,
    versions: Vec<Version>,
    rebuilt: usize,
    lost: Vec<String>,
    /// Why the system does not let meta.json be read.
    unread: Option<io::Error>,
}

impl Folder {
    /// id's index; refused when no version file reads.
    fn entry(self, id: &str) -> Result<Entry, NotRead> {
        if self.versions.is_empty() {
            return Err(NotRead::every_version(id, &self.lost));
        }
        let index = self.index.unwrap_or_else(|| Index {
            name: id.to_string(),
            created_at: self.versions[0].saved_at.clone(),
            archived: false,
            versions: Vec::new(),
        });
        Ok(Entry {
            id: id.to_string(),
            name: index.name,
            created_at: index.created_at,
            archived: index.archived,
            versions: self.versions,
            rebuilt: self.rebuilt,
            lost: self.lost,
            unread: self.unread.map(|error| files::reason(&error)),
        })
    }
}

/// The text of a code file, Some(None) without one; None if it does not read or is not UTF-8.
fn read_code(path: &Path) -> Option<Option<String>> {
    if !path.exists() {
        return Some(None);
    }
    String::from_utf8(fs::read(path).ok()?).ok().map(Some)
}

/// Version numbers by their value, which may be beyond i64.
fn in_order(mut versions: Vec<String>) -> Vec<String> {
    versions.sort_by(|a, b| (a.len(), a).cmp(&(b.len(), b)));
    versions
}

/// What reading a saved version cannot vouch for, as warnings: strategy_version_changed, meta_rebuilt, meta_unreadable
/// and version_unreadable (the App's), formula_recompiled.
pub fn read_warnings(entry: &Entry, version: &Version, strategy: &Strategy) -> Vec<Warning> {
    let mut found = Vec::new();
    let same = STRATEGY_MEANING..=STRATEGY_VERSION;
    if let Some(saved) = version.strategy_version.filter(|saved| !same.contains(saved)) {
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
    found.extend(meta_unreadable(entry));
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

/// Why entry's name, notes and archived state are not known, where the system does not let its meta.json be read.
pub fn meta_unreadable(entry: &Entry) -> Option<Warning> {
    let reason = entry.unread.clone()?;
    let text = format!("meta.json cannot be read now ({reason}); the version files were read instead");
    Some(warning("meta_unreadable", text, [("reason", Param::Str(reason))]))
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

/// bad_ref unless id is a strategy id.
fn check_id(id: &str) -> Result<(), NotRead> {
    if is_id(id) {
        return Ok(());
    }
    let id = repr_str(id);
    let message = format!("{id} is not a strategy id: a-z, 0-9 and -, 1 to 40, not starting with -");
    Err(NotRead::Spec(SpecError::new("bad_ref", vec!["id".into()], message)))
}

/// library.ID: a-z, 0-9 and -, 1 to 40, not starting with -.
fn is_id(id: &str) -> bool {
    let ok = |b: &u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    let bytes = id.as_bytes();
    (1..=40).contains(&bytes.len()) && ok(&bytes[0]) && bytes[1..].iter().all(|b| ok(b) || *b == b'-')
}

/// The names of what is in a folder; none when there is no folder there.
fn names_in(folder: &Path) -> Result<Vec<String>, NotRead> {
    let listed = fs::read_dir(folder).and_then(|items| items.map(|item| Ok(item?.file_name())).collect());
    match listed {
        Ok::<Vec<_>, _>(names) => Ok(names.into_iter().filter_map(|name| name.into_string().ok()).collect()),
        Err(error) if is_absent(&error) => Ok(Vec::new()),
        Err(error) => Err(NotRead::Closed(Closed::folder(folder, error))),
    }
}

/// The version files of a folder by n, and the names of those whose n is beyond i64 (lost).
fn version_files(directory: &Path) -> Result<(BTreeMap<i64, PathBuf>, Vec<String>), NotRead> {
    let (mut files, mut lost) = (BTreeMap::new(), Vec::new());
    for name in names_in(directory)? {
        let Some(digits) = name.strip_suffix(".json").and_then(number) else {
            continue;
        };
        match digits.parse::<i64>() {
            Ok(n) => {
                files.insert(n, directory.join(&name));
            }
            Err(_) => lost.push(digits.to_string()),
        }
    }
    Ok((files, lost))
}

/// A version's number as a file name writes it: digits, the first not 0.
fn number(stem: &str) -> Option<&str> {
    let digits = !stem.is_empty() && stem.bytes().all(|b| b.is_ascii_digit());
    (digits && !stem.starts_with('0')).then_some(stem)
}

/// The index entry of a version file meta.json does not list: saved_at the time the file was written, its strategy
/// version and note unknown; None if the file does not read.
fn rebuilt(n: i64, path: &Path) -> Option<Version> {
    let form = read_form(path)?;
    let written = fs::metadata(path).and_then(|found| found.modified()).ok()?;
    let seconds = written.duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
    Some(Version {
        n,
        strategy_hash: digest(&identity(&form)),
        saved_at: date::timestamp(i64::try_from(seconds).ok()?),
        strategy_version: None,
        note: None,
    })
}

/// A version file's form; None unless it is UTF-8 JSON of finite numbers (what canonical can hash).
fn read_form(path: &Path) -> Option<Value> {
    let form = pyjson::form(&read_json(path)?);
    finite(&form).then_some(form)
}

fn read_json(path: &Path) -> Option<PyValue> {
    json_of(fs::read(path).ok()?)
}

fn json_of(bytes: Vec<u8>) -> Option<PyValue> {
    pyjson::loads_file(&String::from_utf8(bytes).ok()?)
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
    Read(Index),
    /// Of a newer format: the format, as written.
    Newer(String),
}

/// A meta.json as WeQuant writes it.
#[derive(Debug, PartialEq)]
struct Index {
    name: String,
    created_at: String,
    archived: bool,
    versions: Vec<Version>,
}

/// The name a meta.json gives, whatever else it holds.
fn name_of(path: &Path) -> Option<String> {
    let PyValue::Dict(ref pairs) = read_json(path)? else {
        return None;
    };
    pairs.iter().find_map(|(key, value)| match value {
        PyValue::Str(name) if key == "name" => Some(name.clone()),
        _ => None,
    })
}

/// The meta.json at path; an error when it is there and the system does not let it be read. A folder of that name is
/// damaged.
fn read_meta(path: &Path) -> io::Result<Meta> {
    match files::read(path) {
        Ok(bytes) => Ok(json_of(bytes).map_or(Meta::None, |found| meta_of(&found))),
        Err(error) if is_absent(&error) || path.is_dir() => Ok(Meta::None),
        Err(error) => Err(error),
    }
}

/// A meta.json's value as the App reads it.
fn meta_of(found: &PyValue) -> Meta {
    let PyValue::Dict(pairs) = found else {
        return Meta::None;
    };
    let get = |key: &str| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    match pyjson::format_of(found, FORMAT) {
        Format::Known => {}
        Format::Newer(format) => return Meta::Newer(format),
        Format::Unknown => return Meta::None,
    }
    let (
        Some(PyValue::Str(name)),
        Some(PyValue::Str(created_at)),
        Some(PyValue::Bool(archived)),
        Some(PyValue::List(versions)),
    ) = (get("name"), get("created_at"), get("archived"), get("versions"))
    else {
        return Meta::None;
    };
    let versions = versions.iter().map(meta_version).collect::<Option<Vec<_>>>();
    versions.map_or(Meta::None, |versions| {
        Meta::Read(Index {
            name: name.clone(),
            created_at: created_at.clone(),
            archived: *archived,
            versions,
        })
    })
}

/// One version of meta.json: exactly n, strategy_hash, saved_at, strategy_version and note, of WeQuant's types.
fn meta_version(value: &PyValue) -> Option<Version> {
    let PyValue::Dict(pairs) = value else { return None };
    const KEYS: [&str; 5] = ["n", "strategy_hash", "saved_at", "strategy_version", "note"];
    if !pairs.iter().all(|(k, _)| KEYS.contains(&k.as_str())) {
        return None;
    }
    let get = |key: &str| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    let note = match get("note")? {
        PyValue::Str(note) => Some(note.clone()),
        PyValue::Null => None,
        _ => return None,
    };
    match (
        get("n")?,
        get("strategy_hash")?,
        get("saved_at")?,
        get("strategy_version")?,
    ) {
        (PyValue::Int(n), PyValue::Str(hash), PyValue::Str(saved_at), version) => Some(Version {
            n: *n,
            strategy_hash: hash.clone(),
            saved_at: saved_at.clone(),
            note,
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
        let version = Version {
            n: 1,
            strategy_hash: "abc".into(),
            saved_at: "t".into(),
            strategy_version: Some(2),
            note: None,
        };
        let read = Meta::Read(Index {
            name: "s".into(),
            created_at: "t".into(),
            archived: false,
            versions: vec![version],
        });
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

    /// JSON has no such numbers, but Python's json reads them, and no strategy is hashed with them.
    #[test]
    fn a_form_with_a_number_that_is_not_finite_does_not_read() {
        for (form, reads) in [
            (r#"{"a": [1.5, {"b": 2.5}]}"#, true),
            (r#"{"a": [1.5, NaN]}"#, false),
            (r#"{"a": [Infinity, 1.5]}"#, false),
            (r#"{"a": [1.5, {"b": -Infinity, "c": 1.5}]}"#, false),
        ] {
            assert_eq!(
                finite(&pyjson::form(&pyjson::loads_file(form).unwrap())),
                reads,
                "{form}"
            );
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
