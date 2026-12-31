//! The jobs as the disk keeps them: jobs/<id>.json beside the App's settings file, and <id>.result.json with the
//! result of one that succeeded. They are there rather than in the data root, as Python has them, because the setup's
//! progress in the settings names a job, and a number stays one job's whichever data root is in use.

use std::io;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use wq_store::date::utc_now;

use crate::error::not_written;
use crate::files::{self, NotWritten, failure};
use crate::json::Object;
use crate::lock::{Lock, NotLocked};
use crate::models::{ErrorBody, JobState, Kept, SourceKind, SourceState};
use crate::operations::Answer;
use crate::pyjson;
use crate::types::{Exit, Param, Params};

/// How many finished jobs are kept; the oldest go first.
pub(super) const KEPT: usize = 50;
/// The kinds that give way, with what they do in the sentence of the stage giving_way.
const GIVE_WAY: [(&str, &str); 3] = [("data_backfill", "补"), ("data_extend", "扩大"), ("data_fill", "补")];
/// The kinds they give way to: each takes minutes at most, and history hours.
const GO_FIRST: [(&str, &str); 4] = [
    ("data_update", "更新到今天"),
    ("backtest", "回测"),
    ("backtest_sweep", "试几组参数"),
    ("runs_rerun", "重新回测"),
];
/// The kinds that give way as history does while they wait for BaoStock, and to what: that needs nothing from there.
const WAIT: [(&str, &str); 2] = [("data_update", "更新"), ("data_refetch", "重新下载")];
const WITHOUT_SOURCE: [&str; 3] = ["backtest", "backtest_sweep", "runs_rerun"];
/// How often, and how long apart, the lock is tried.
const TRIES: usize = 10;
const PAUSE: Duration = Duration::from_millis(50);
/// The digits of the longest number a job gets: JavaScript holds each such number exactly.
const DIGITS: usize = 15;

/// One job, as its record holds it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub id: i64,
    pub kind: String,
    /// WeQuant started it by itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto: bool,
    /// The data root it works on, as setup status writes it.
    pub home: String,
    pub request: Object,
    pub state: JobState,
    /// Place in the queue, 1 = next to start; None once it has started.
    pub position: Option<i64>,
    pub stage: String,
    pub fraction: f64,
    pub params: Params,
    pub error: Option<ErrorBody>,
    /// What is wrong with BaoStock while the job waits for it, and once it ended for that or was stopped meanwhile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceState>,
    /// What is there for the next time, while it waits and where it ended without what it was to do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<Kept>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    /// Counts the job's changes.
    pub seq: i64,
    /// It is past the point where it can still be stopped, as only the process that runs it knows.
    #[serde(skip)]
    pub committing: bool,
}

/// How a job ends.
#[derive(Debug)]
pub enum End {
    Done,
    Failed(ErrorBody),
    /// Its operation panicked, with these words.
    Crashed(String),
    Cancelled,
    /// WeQuant closed first.
    Interrupted,
}

impl Job {
    pub fn is_finished(&self) -> bool {
        !matches!(self.state, JobState::Queued | JobState::Running)
    }

    /// Starts to run, off the queue; one that gave way goes on.
    pub fn start(&mut self) {
        self.state = JobState::Running;
        self.position = None;
        self.started_at.get_or_insert_with(utc_now);
        self.at("start", self.fraction, Params::new());
    }

    /// Whether it gives way to the kinds that go first.
    pub fn adds_history(&self) -> bool {
        said(&GIVE_WAY, &self.kind).is_some()
    }

    /// Whether it asks BaoStock, or no job is to beside it.
    pub fn asks_source(&self) -> bool {
        !WITHOUT_SOURCE.contains(&self.kind.as_str())
    }

    /// It is past the point where it can be stopped, or before it again.
    pub fn commits(&mut self, committing: bool) {
        self.committing = committing;
        self.seq += 1;
    }

    /// Stops for a job of kind first to go first.
    pub fn gives_way(&mut self, first: &str) {
        let what = said(&GIVE_WAY, &self.kind).or_else(|| said(&WAIT, &self.kind));
        let words = [("first", said(&GO_FIRST, first)), ("what", what)];
        let params = words.map(|(name, word)| (name.to_string(), word.map(Param::from)));
        self.at("giving_way", self.fraction, params.into());
    }

    /// Whether it lets a job of another kind go first; an update or one stock's download only while it waits for
    /// BaoStock.
    pub fn lets_pass(&self, kind: &str, waits: bool) -> bool {
        self.adds_history() && said(&GO_FIRST, kind).is_some()
            || waits && said(&WAIT, &self.kind).is_some() && WITHOUT_SOURCE.contains(&kind)
    }

    /// Reaches a stage (a code of labels.job_stages), fraction of the whole done.
    pub fn at(&mut self, stage: &str, fraction: f64, params: Params) {
        self.stage = stage.to_string();
        self.fraction = fraction;
        self.params = params;
        self.seq += 1;
    }

    pub fn end(&mut self, end: End) {
        let stopped = |why: &str| Some(ErrorBody::new(Exit::Interrupted, why, vec![], true));
        let (state, stage, error) = match end {
            End::Done => (JobState::Succeeded, "done", None),
            End::Failed(error) => (JobState::Failed, "failed", Some(error)),
            End::Crashed(words) => {
                let error = ErrorBody::new(Exit::Internal, format!("the job stopped: {words}"), vec![], true);
                (JobState::Failed, "crashed", Some(error))
            }
            End::Cancelled => (JobState::Cancelled, "cancelled", stopped("the job was cancelled")),
            End::Interrupted => {
                let why = "WeQuant closed before the job had finished";
                (JobState::Cancelled, "interrupted", stopped(why))
            }
        };
        let fraction = if state == JobState::Succeeded {
            1.0
        } else {
            self.fraction
        };
        self.state = state;
        self.position = None;
        self.error = error;
        self.ended_at = Some(utc_now());
        match (&mut self.source, state) {
            (_, JobState::Succeeded) => (self.source, self.kept) = (None, None),
            // it is not tried again; from tomorrow on it may be
            (Some(source), _) if source.kind != SourceKind::DayLimit => (source.next_at, source.until) = (None, None),
            _ => {}
        }
        self.at(stage, fraction, Params::new());
    }
}

fn said(kinds: &[(&str, &'static str)], kind: &str) -> Option<&'static str> {
    kinds.iter().find(|(name, _)| *name == kind).map(|(_, word)| *word)
}

/// The folder of the records.
#[derive(Debug)]
pub struct Records(pub PathBuf);

impl Records {
    /// The numbers that name a file here, in order: one whose record is damaged stays taken. None before the first job.
    pub fn ids(&self) -> io::Result<Vec<i64>> {
        let entries = match self.0.read_dir() {
            Err(error) if files::is_absent(&error) => return Ok(Vec::new()),
            entries => entries?,
        };
        let mut ids = Vec::new();
        for entry in entries {
            ids.extend(number(&entry?.file_name().to_string_lossy()));
        }
        ids.sort_unstable();
        ids.dedup();
        Ok(ids)
    }

    /// The job of a number; None without a record that reads.
    pub fn read(&self, id: i64) -> Option<Job> {
        let text = files::read(&self.record(id)).ok()?;
        serde_json::from_slice(&text).ok()
    }

    pub fn save(&self, job: &Job) -> Result<(), NotWritten> {
        let text = serde_json::to_vec(job).expect("a record serializes");
        files::write(&self.record(job.id), &text)
    }

    /// The JSON of a succeeded job's result; None when its file does not read as JSON.
    pub fn result(&self, id: i64) -> Option<String> {
        let text = String::from_utf8(files::read(&self.of_result(id)).ok()?).ok()?;
        pyjson::loads(&text).is_ok().then_some(text)
    }

    pub fn save_result(&self, id: i64, result: &str) -> Result<(), NotWritten> {
        files::write(&self.of_result(id), result.as_bytes())
    }

    /// Forgets the oldest jobs beyond KEPT, once none goes on; what cannot be deleted stays.
    pub fn prune(&self) {
        for id in self.ids().unwrap_or_default().iter().rev().skip(KEPT) {
            let _ = files::remove(&self.of_result(*id));
            let _ = files::remove(&self.record(*id));
        }
    }

    /// The right to run jobs and to change records, one WeQuant's at a time.
    pub fn lock(&self) -> Result<Lock, NotLocked> {
        files::make_folder(&self.0).map_err(NotLocked::Io)?;
        Lock::take(&self.0.join(".lock"), &utc_now())
    }

    /// The same, tried for a moment while another WeQuant has it: one holds it that long to mark interrupted jobs.
    pub fn lock_soon(&self, held: fn() -> ErrorBody) -> Answer<Lock> {
        for _ in 0..TRIES {
            match self.lock() {
                Ok(lock) => return Ok(lock),
                Err(NotLocked::Held(_)) => thread::sleep(PAUSE),
                Err(NotLocked::Io(error)) => {
                    let (path, why) = (self.0.clone(), failure(error));
                    return Err(not_written(&NotWritten { path, why }, vec![]));
                }
            }
        }
        Err(held())
    }

    fn record(&self, id: i64) -> PathBuf {
        self.0.join(format!("{id}.json"))
    }

    fn of_result(&self, id: i64) -> PathBuf {
        self.0.join(format!("{id}.result.json"))
    }
}

/// The job a file is of: 7 for 7.json and 7.result.json.
fn number(name: &str) -> Option<i64> {
    let digits = name
        .strip_suffix(".result.json")
        .or_else(|| name.strip_suffix(".json"))?;
    let written = digits.len() <= DIGITS && digits.bytes().all(|b| b.is_ascii_digit()) && !digits.starts_with('0');
    digits.parse().ok().filter(|_| written)
}
