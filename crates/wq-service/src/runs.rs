//! The run archive (wequant/runs/archive.py): one file a backtest, <home>/runs/<id>.wqrun (docs/app-format.md,
//! 回测记录). A record is saved whole or not at all, without the data write lock: a data update holds that for long.
//!
//! As with the pools (pools.rs), a record that is damaged, a newer WeQuant's or closed to the App is told from one that
//! is gone, and only the user removes it: Python's archive answers INTERNAL to every question while it has such a run.

mod compare;
mod seen;

use std::collections::HashSet;
use std::fmt::Display;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use indexmap::IndexMap;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use wq_core::backtest::Backtest;
use wq_core::backtest::versions::newer;
use wq_core::canonical::{canonical, digest};
use wq_core::expr::Value;
use wq_core::record::Tables;
use wq_store::{Error, RECORD_FORMAT, RUNS, RecordFile, record_bytes};

use crate::error::Closed;
use crate::files::{self, NotWritten, is_absent};
use crate::json::{JsonValue, form_of, of_form};
use crate::models::{FeeRule, MetricOut, Warning};
use crate::pyjson;
use crate::types::Date;

pub use seen::{Seen, Written};

pub const EXTENSION: &str = ".wqrun";
/// The documents of a record.
const RUN: &str = "run.json";
const MADE: &str = "made.json";
const METRICS: &str = "metrics.json";
const WARNINGS: &str = "warnings.json";
/// No record takes this long to write: a temporary file older than it was left by a crash or a power cut.
const STALE: Duration = Duration::from_secs(24 * 60 * 60);

/// run.json: what the record says of itself, beside what was run (Record::inputs).
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct About {
    pub id: String,
    /// The panel's first day, on which the strategy's schedule counts.
    pub anchor: Date,
    pub start: Date,
    pub end: Date,
    /// The first trading day after the data; None where nothing was noted (Python's runs).
    pub next_open: Option<NextOpen>,
    /// The rules in force then; None where they are not known any more.
    pub fees: Option<Vec<FeeRule>>,
    pub detail: Whole,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct NextOpen {
    pub date: Date,
    /// By the rules of the calendar, before the exchanges announced it.
    pub estimated: bool,
}

/// The table of every stock looked at, of which the record keeps the held and the chosen ones.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Whole {
    pub rows: u64,
    pub sha256: String,
}

/// made.json: how the record came to be. No comparison of results looks at it.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Made {
    pub from: Origin,
    pub code_version: String,
    /// UTC, to the second.
    pub created_at: String,
    /// As std::env::consts has them; None where nothing was noted (Python's runs).
    pub os: Option<String>,
    pub arch: Option<String>,
    pub store_version: i64,
    pub store_version_name: Option<String>,
    /// What the service had to say of the run, beyond the engine's own warnings.
    pub warnings: Vec<Warning>,
    /// What the user calls the run; left out without a name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    App,
    /// Converted by tools/app_export: the App's data versions are other files, so it cannot be run again.
    Python,
}

/// What the App reads of a run's inputs, whichever program ran it; the rest of them only makes the id.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Ran {
    pub engine: String,
    /// The algorithms it used, each with its version.
    pub versions: IndexMap<String, i64>,
    /// What its data are known by: of the App's runs the version file's sha256 (wq_store::Store::digest).
    pub data_key: String,
}

/// metrics.json, of which the answers take the metrics.
#[derive(Deserialize)]
struct Metrics {
    metrics: IndexMap<String, MetricOut>,
}

/// The metrics of metrics.json, as the answers take them.
pub fn metrics_out(json: &str) -> IndexMap<String, MetricOut> {
    let form = pyjson::form(&pyjson::loads(json).expect("the metrics are JSON"));
    let read: Result<Metrics, serde::de::value::Error> = Metrics::deserialize(of_form(&form));
    read.expect("each metric has a value, or why it has none").metrics
}

/// What a list shows of a run.
#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub about: About,
    pub ran: Ran,
    pub strategy_hash: String,
    /// What it began with, in yuan.
    pub cash: f64,
    pub made: Made,
    /// In the order they were computed in.
    pub metrics: IndexMap<String, MetricOut>,
    /// Of the whole file.
    pub bytes: u64,
}

/// An open record: the rest of it is read when it is asked for.
#[derive(Debug)]
pub struct Record {
    pub summary: Summary,
    /// What was run, which decides the results: the id is its digest. Kept exactly: an int may be of any size.
    pub inputs: Value,
    file: RecordFile,
}

/// Why a record is not read.
#[derive(Debug)]
pub enum NotRead {
    /// There is no such run.
    Unknown(String),
    /// Its file is not as WeQuant writes it: in what.
    Damaged(PathBuf, String),
    /// A newer WeQuant wrote its file: what of it this program does not read.
    Newer(PathBuf, String),
    /// A record under another name than its id.
    Misnamed(PathBuf),
    /// The system does not let the App read its file, or the folder: what it holds is not known.
    Closed(Closed),
}

/// Why a run was not saved or deleted; the archive is as it was.
#[derive(Debug)]
pub enum NotSaved {
    Refused(NotRead),
    /// The runs folder is a link to outside the data root: OutsideRoot's message.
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

/// The records of a data root: those that read, oldest first, and the others by file name. None is open: there may be
/// more than the system lets a program open at once.
#[derive(Debug, Default)]
pub struct Listed {
    pub runs: Vec<Arc<Summary>>,
    pub unreadable: Vec<Unread>,
}

/// A file of the archive, whatever it holds.
struct Found {
    name: String,
    bytes: u64,
    /// None where the system does not say.
    modified: Option<SystemTime>,
}

/// A file among the records that is not read as one.
#[derive(Debug)]
pub struct Unread {
    pub file: String,
    pub bytes: u64,
    /// When it was written; None where the system does not say.
    pub modified: Option<SystemTime>,
    pub why: NotRead,
}

impl Unread {
    /// The run it would be, by its name.
    pub fn id(&self) -> Option<&str> {
        self.file.strip_suffix(EXTENSION).filter(|id| is_run_id(id))
    }
}

impl Listed {
    pub fn bytes(&self) -> u64 {
        let unreadable = self.unreadable.iter().map(|file| &file.bytes);
        self.runs.iter().map(|run| &run.bytes).chain(unreadable).sum()
    }

    /// The oldest runs to remove, with their bytes, until all are within limit bytes: never one of spared, nor one that
    /// does not read, though they count (wequant/storage/retention.py runs_over).
    pub fn over(&self, limit: u64, spared: &HashSet<String>) -> Vec<(String, u64)> {
        let mut left = self.bytes();
        let mut doomed = Vec::new();
        for run in &self.runs {
            if left <= limit {
                break;
            }
            if !spared.contains(&run.about.id) {
                doomed.push((run.about.id.clone(), run.bytes));
                left -= run.bytes;
            }
        }
        doomed
    }
}

impl Record {
    /// The record at path, whatever its name.
    pub fn open(path: &Path) -> Result<Record, NotRead> {
        Record::of(RecordFile::open(path).map_err(|error| not_read(path, error))?)
    }

    /// A run that was just played, before it is saved: ran is what decides its results, tables what these are
    /// (wq_core::record::parts), and warnings the engine's.
    pub fn new(
        ran: Value,
        about: impl FnOnce(String) -> About,
        made: &Made,
        metrics: String,
        warnings: &[Warning],
        tables: Vec<(&'static str, Vec<u8>)>,
    ) -> Record {
        let document = |value: &Value| canonical(value).into_bytes();
        let mut run = form_of(&JsonValue::of(&about(digest(&ran))));
        if let Value::Dict(fields) = &mut run {
            fields.push(("inputs".into(), ran));
        }
        let mut parts = vec![
            (RUN, document(&run)),
            (MADE, document(&form_of(&JsonValue::of(made)))),
            (METRICS, metrics.into_bytes()),
            (WARNINGS, document(&form_of(&JsonValue::of(&warnings)))),
        ];
        parts.extend(tables);
        let bytes = record_bytes(&parts).expect("the parts of a record have names of their own");
        let file = RecordFile::unsaved(bytes).expect("a record this program wrote");
        Record::of(file).unwrap_or_else(|why| panic!("a record this program wrote does not read: {why:?}"))
    }

    fn of(file: RecordFile) -> Result<Record, NotRead> {
        let run = json(&file, RUN)?;
        let about: About = typed(&file, RUN, &run)?;
        let made = document(&file, MADE)?;
        let Metrics { metrics } = document(&file, METRICS)?;
        let without = |what: &str| damaged(&file, format!("{RUN}: a run without {what}"));
        let inputs = run.get("inputs").ok_or_else(|| without("inputs"))?;
        if digest(inputs) != about.id {
            let why = "its id is not the digest of its inputs";
            return Err(damaged(&file, why.into()));
        }
        let ran = typed(&file, "run.json: inputs", inputs)?;
        let description = inputs.get("description");
        let strategy = description.and_then(|description| description.get("strategy"));
        let cash = description.and_then(Backtest::cash_as_run);
        let summary = Summary {
            strategy_hash: digest(strategy.ok_or_else(|| without("a strategy"))?),
            cash: cash.ok_or_else(|| without("its cash"))?,
            about,
            ran,
            made,
            metrics,
            bytes: file.bytes(),
        };
        let inputs = inputs.clone();
        Ok(Record { summary, inputs, file })
    }

    /// The record at path, a file of the archive: its name is the run's id.
    fn archived(path: &Path) -> Result<Record, NotRead> {
        Record::open(path)?.named(path)
    }

    /// The record as long as path, which it was read from, has its id as name.
    fn named(self, path: &Path) -> Result<Record, NotRead> {
        let record = self;
        match path.file_name() == Some(file_name(&record.summary.about.id).as_ref()) {
            true => Ok(record),
            false => Err(NotRead::Misnamed(path.to_path_buf())),
        }
    }

    /// The bytes of the whole file, each of its parts checked.
    pub fn whole(&self) -> Result<Vec<u8>, NotRead> {
        record_bytes(&self.parts()?).map_err(|why| self.damaged(why))
    }

    /// So, with name for its own or without one; what else made.json says stays, Python's entries too.
    pub fn whole_named(&self, name: Option<&str>) -> Result<Vec<u8>, NotRead> {
        let mut made = json(&self.file, MADE)?;
        if let Value::Dict(fields) = &mut made {
            fields.retain(|(field, _)| field != "name");
            fields.extend(name.map(|name| ("name".into(), Value::Str(name.into()))));
        }
        let mut parts = self.parts()?;
        for (_, bytes) in parts.iter_mut().filter(|(part, _)| *part == MADE) {
            *bytes = canonical(&made).into_bytes();
        }
        record_bytes(&parts).map_err(|why| self.damaged(why))
    }

    fn parts(&self) -> Result<Vec<(&str, Vec<u8>)>, NotRead> {
        let part = |name| Ok((name, self.part(name)?.unwrap_or_default()));
        self.file.parts().iter().map(|of| part(of.name.as_str())).collect()
    }

    fn part(&self, name: &str) -> Result<Option<Vec<u8>>, NotRead> {
        self.file.part(name).map_err(|error| self.not_read(error))
    }

    pub fn path(&self) -> &Path {
        self.file.path()
    }

    /// The engine's warnings, in its order.
    pub fn warnings(&self) -> Result<Vec<Warning>, NotRead> {
        document(&self.file, WARNINGS)
    }

    /// Why a table of the record does not read.
    pub fn not_read(&self, error: Error) -> NotRead {
        not_read(self.file.path(), error)
    }

    /// That the record is not as WeQuant writes one: in what.
    pub fn damaged(&self, why: impl Display) -> NotRead {
        damaged(&self.file, why.to_string())
    }

    /// Why its strategy does not open. A record is found by the digest of its inputs, so they are as they were written:
    /// a newer program's, when one of the algorithms they name is.
    pub fn not_opened(&self, why: String) -> NotRead {
        let used = &self.summary.ran.versions;
        match newer(used.iter().map(|(name, version)| (name.as_str(), *version))) {
            true => NotRead::Newer(self.path().to_path_buf(), why),
            false => self.damaged(why),
        }
    }

    /// What the account did, what was decided and why.
    pub fn tables(&self) -> Result<Tables<'_>, NotRead> {
        Tables::of(&self.file).map_err(|error| not_read(self.file.path(), error))
    }
}

/// The run archive of a data root.
pub struct Archive {
    home: PathBuf,
    root: PathBuf,
}

impl Archive {
    pub fn new(home: &Path) -> Archive {
        Archive {
            home: home.to_path_buf(),
            root: home.join(RUNS),
        }
    }

    /// Whether there is a file of the run id, whether it reads or not.
    pub fn has(&self, id: &str) -> bool {
        is_run_id(id) && !files::is_free(&self.path(id))
    }

    /// Of all records, those that do not read too.
    pub fn bytes(&self) -> Result<u64, NotRead> {
        Ok(self.files()?.iter().map(|file| file.bytes).sum())
    }

    /// The oldest runs to remove, with their bytes, until the archive is within limit bytes (Listed::over). No record
    /// is opened while it is.
    pub fn over(&self, limit: u64, spared: &HashSet<String>) -> Result<Vec<(String, u64)>, NotRead> {
        match self.bytes()? <= limit {
            true => Ok(Vec::new()),
            false => Ok(self.listed()?.over(limit, spared)),
        }
    }

    /// Every record, each read from its file; refused when the folder of them all is not listed.
    pub fn listed(&self) -> Result<Listed, NotRead> {
        self.list(|file| self.read(file))
    }

    fn read(&self, file: &Found) -> Result<Arc<Summary>, NotRead> {
        Record::archived(&self.root.join(&file.name)).map(|record| Arc::new(record.summary))
    }

    /// Every record, as read tells of each file.
    fn list(&self, mut read: impl FnMut(&Found) -> Result<Arc<Summary>, NotRead>) -> Result<Listed, NotRead> {
        let mut found = Listed::default();
        for file in self.files()? {
            match read(&file) {
                Ok(run) => found.runs.push(run),
                Err(NotRead::Unknown(_)) => {} // deleted meanwhile
                Err(why) => found.unreadable.push(Unread {
                    file: file.name,
                    bytes: file.bytes,
                    modified: file.modified,
                    why,
                }),
            }
        }
        found
            .runs
            .sort_by(|a, b| (&a.made.created_at, &a.about.id).cmp(&(&b.made.created_at, &b.about.id)));
        Ok(found)
    }

    /// The archived run id.
    pub fn open(&self, id: &str) -> Result<Record, NotRead> {
        self.of_id(id, Record::archived)
    }

    /// The archived run id, its file read whole and not held open.
    pub fn load(&self, id: &str) -> Result<Record, NotRead> {
        self.of_id(id, |path| {
            let file = RecordFile::load(path).map_err(|error| not_read(path, error))?;
            Record::of(file)?.named(path)
        })
    }

    fn of_id(&self, id: &str, read: impl Fn(&Path) -> Result<Record, NotRead>) -> Result<Record, NotRead> {
        if !is_run_id(id) {
            return Err(self.unknown(id));
        }
        read(&self.path(id)).map_err(|why| match why {
            NotRead::Unknown(_) => self.unknown(id),
            why => why,
        })
    }

    /// Save a record's bytes (Record::whole) under its id, over the one that is there.
    pub fn save(&self, id: &str, whole: &[u8]) -> Result<(), NotSaved> {
        self.check_inside()?;
        self.sweep();
        Ok(files::write(&self.path(id), whole)?)
    }

    /// Save a record's bytes over the one that is there. One deleted while they were made stays deleted.
    pub fn replace(&self, id: &str, whole: &[u8]) -> Result<(), NotSaved> {
        self.check_inside()?;
        let prepared = files::prepare(&self.path(id), whole)?;
        match self.has(id) {
            true => Ok(prepared.put()?),
            false => Err(self.unknown(id).into()),
        }
    }

    /// Save a record made elsewhere (Record::whole) under its id; one that is there stays as it is.
    pub fn add(&self, id: &str, whole: &[u8]) -> Result<(), NotSaved> {
        self.check_inside()?;
        Ok(files::prepare(&self.path(id), whole)?.put_new()?)
    }

    /// Remove the archived run id, whether it reads or not: the bytes it took.
    pub fn delete(&self, id: &str) -> Result<u64, NotSaved> {
        if !self.has(id) {
            return Err(self.unknown(id).into());
        }
        self.check_inside()?;
        let path = self.path(id);
        let bytes = fs::metadata(&path).map_or(0, |about| about.len());
        files::remove(&path)?;
        Ok(bytes)
    }

    /// Refuses where nothing may be written or deleted: another program's files may be there.
    pub fn check_inside(&self) -> Result<(), NotSaved> {
        files::check_inside(&self.home, &self.root).map_err(NotSaved::Outside)
    }

    fn unknown(&self, id: &str) -> NotRead {
        NotRead::Unknown(format!("no run {id} in {}", self.root.display()))
    }

    /// Where the file of the run id is, or would be.
    pub fn path(&self, id: &str) -> PathBuf {
        self.root.join(file_name(id))
    }

    /// Each record file, by name; none without a folder.
    fn files(&self) -> Result<Vec<Found>, NotRead> {
        let listed = fs::read_dir(&self.root).and_then(|items| items.collect::<io::Result<Vec<_>>>());
        let items = match listed {
            Ok(items) => items,
            Err(error) if is_absent(&error) => return Ok(Vec::new()),
            Err(error) => return Err(NotRead::Closed(Closed::folder(&self.root, error))),
        };
        let mut files = Vec::new();
        for item in items {
            let name = item.file_name().to_string_lossy().into_owned();
            let (bytes, modified) = match fs::metadata(item.path()) {
                _ if !name.ends_with(EXTENSION) => continue,
                Ok(about) if about.is_file() => (about.len(), about.modified().ok()),
                Err(error) if !is_absent(&error) => (0, None),
                _ => continue,
            };
            files.push(Found { name, bytes, modified });
        }
        files.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(files)
    }

    /// Remove the temporary files that writes cut short have left; what cannot be removed stays.
    fn sweep(&self) {
        let items = fs::read_dir(&self.root).into_iter().flatten().flatten();
        for item in items.filter(|item| files::is_temporary(&item.file_name())) {
            let written = item.metadata().and_then(|about| about.modified());
            let age = written.map(|written| SystemTime::now().duration_since(written).unwrap_or_default());
            if age.is_ok_and(|age| age > STALE) {
                let _ = fs::remove_file(item.path());
            }
        }
    }
}

fn file_name(id: &str) -> String {
    format!("{id}{EXTENSION}")
}

/// 16 lowercase hexadecimal digits.
pub fn is_run_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Read as a saved strategy is: serde_json's reader rounds an int beyond 64 bits, which gives the inputs another id,
/// and stops at 128 levels, which a formula can go beyond.
fn json(file: &RecordFile, name: &str) -> Result<Value, NotRead> {
    let text = text(file, name)?;
    let value = pyjson::loads_file(&text).ok_or_else(|| damaged(file, format!("{name} is no JSON")))?;
    Ok(pyjson::form(&value))
}

fn typed<T: DeserializeOwned>(file: &RecordFile, name: &str, value: &Value) -> Result<T, NotRead> {
    T::deserialize(of_form(value)).map_err(|why: serde::de::value::Error| damaged(file, format!("{name}: {why}")))
}

fn document<T: DeserializeOwned>(file: &RecordFile, name: &str) -> Result<T, NotRead> {
    typed(file, name, &json(file, name)?)
}

fn text(file: &RecordFile, name: &str) -> Result<String, NotRead> {
    let bytes = file.part(name).map_err(|error| not_read(file.path(), error))?;
    let bytes = bytes.ok_or_else(|| damaged(file, format!("no {name}")))?;
    String::from_utf8(bytes).map_err(|_| damaged(file, format!("{name} is no text")))
}

fn damaged(file: &RecordFile, why: String) -> NotRead {
    NotRead::Damaged(file.path().to_path_buf(), why)
}

fn not_read(path: &Path, error: Error) -> NotRead {
    match error {
        Error::Io { source, .. } if is_absent(&source) => NotRead::Unknown(format!("no {}", path.display())),
        Error::Io { source, .. } => NotRead::Closed(Closed::file(path, source)),
        Error::OtherFormat { found, .. } if found > u64::from(RECORD_FORMAT) => {
            NotRead::Newer(path.to_path_buf(), format!("a run of format {found}"))
        }
        error => NotRead::Damaged(path.to_path_buf(), error.to_string()),
    }
}
