//! What a running operation tells the queue and hears from it: how far it is, whether to stop, and that it writes a
//! version now, which is not to be stopped halfway.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use wq_data::update::Outcome;
use wq_source::Ledger;

use super::run::Run;
use super::{Entry, Queue, Stop};
use crate::events;
use crate::models::{ErrorBody, Kept, SourceState};
use crate::ops::labels;
use crate::ops::segments::Segment;
use crate::types::{Exit, Params};

/// An operation's link to the job it runs as. The default is no job's, of an operation asked directly: nobody hears
/// it, and it is never stopped.
#[derive(Clone, Debug, Default)]
pub struct Progress(pub(super) Option<(Arc<Queue>, i64)>);

impl Progress {
    /// Whether the operation runs as a job.
    pub(crate) fn is_job(&self) -> bool {
        self.0.is_some()
    }

    /// The operation is at a stage (a code of labels.job_stages, with the params of its sentence), fraction of the
    /// whole done. A param eta_seconds is the time left (JobInfo.eta_seconds).
    pub fn report(&self, stage: &str, fraction: f64, params: Params) {
        if let Some((queue, id)) = &self.0 {
            queue.report(*id, stage, fraction, params);
        }
    }

    /// INTERRUPTED once the job is to stop: the operation ends with it and leaves nothing half done.
    pub fn check(&self) -> Result<(), ErrorBody> {
        self.wait(Duration::ZERO)
    }

    /// Waits, but no longer than until the job is to stop: INTERRUPTED then.
    pub fn wait(&self, time: Duration) -> Result<(), ErrorBody> {
        let stopped = match &self.0 {
            Some((queue, id)) => queue.wait(*id, time),
            None => {
                std::thread::sleep(time);
                false
            }
        };
        if stopped { Err(interrupted()) } else { Ok(()) }
    }

    /// Whether the job is to stop because WeQuant closes: what it has done so far may stay for the next time.
    pub(crate) fn is_closing(&self) -> bool {
        self.0.as_ref().is_some_and(|(queue, id)| queue.is_closing(*id))
    }

    /// The operation writes a version until the answer is dropped: from here on the job is not stopped, and WeQuant
    /// waits for it before it closes. INTERRUPTED if it is to stop already.
    pub fn commit(&self) -> Result<Committing, ErrorBody> {
        match &self.0 {
            Some((queue, id)) if !queue.commit(*id) => Err(interrupted()),
            job => Ok(Committing(job.clone())),
        }
    }

    /// The job has added a version. [`Progress::added`] tells them all, also those from before the job gave way and
    /// its operation was run again.
    pub(crate) fn add(&self, version: Segment) {
        self.keep(|entry| entry.added.push(version));
    }

    pub(crate) fn added(&self) -> Vec<Segment> {
        let mut added = Vec::new();
        self.keep(|entry| added.clone_from(&entry.added));
        added
    }

    /// The history that gave way to this job does not go on after it, for this reason.
    pub(crate) fn bar(&self, why: ErrorBody, source: SourceState) {
        self.keep(|entry| entry.bars = Some((why, source)));
    }

    /// What is wrong with BaoStock while the job goes on asking it, at the stage it is at; None once it answered.
    pub(crate) fn ails(&self, source: Option<SourceState>) {
        if let Some((queue, id)) = &self.0 {
            queue.ails(*id, source);
        }
    }

    /// The job waits for BaoStock for so long, unless the user has it tried now: how long it did, None where it is to
    /// stop. words are those of the stage's sentence.
    pub(crate) fn hold(&self, time: Duration, state: (SourceState, Kept), words: &[(&str, &str)]) -> Option<Duration> {
        let (queue, id) = self.0.as_ref()?;
        let words = words.iter().map(|&(name, word)| (name.to_string(), Some(word.into())));
        queue.hold(*id, time, state, words.collect())
    }

    /// The job ends without what it was to do: what is wrong with BaoStock, where that is why, and what is there.
    pub(crate) fn ends(&self, source: Option<SourceState>, kept: Kept) {
        self.keep(|entry| {
            if source.is_some() {
                entry.job.source = source;
            }
            entry.job.kept = Some(kept);
        });
    }

    /// Whether the job stops for another to go first, and is run again after that.
    pub(crate) fn gives_way(&self) -> bool {
        let mut gives_way = false;
        self.keep(|entry| gives_way = entry.stop == Some(Stop::GivesWay));
        gives_way
    }

    /// What an update did before it gave way, for the run after that.
    pub(crate) fn did(&self, outcome: Outcome) {
        self.keep(|entry| entry.earlier = Some(outcome));
    }

    pub(crate) fn earlier(&self) -> Option<Outcome> {
        let mut earlier = None;
        self.keep(|entry| earlier = entry.earlier.take());
        earlier
    }

    /// The job begins to ask BaoStock, counted by a ledger, for the data at home: the log says so, and what came of it
    /// once it ends. asked is what the user wants, where that is not the whole data.
    pub(crate) fn begins(&self, home: &Path, ledger: &Ledger, asked: Option<String>) {
        if !self.is_job() {
            return;
        }
        let run = Run::begin(home, ledger.clone());
        let mut line = String::new();
        self.keep(|entry| {
            let name = labels::job_name(&entry.job.kind);
            line = format!("{name} {}", run.first_line(entry.job.auto, asked));
            entry.run = Some(run);
        });
        events::log(&line);
    }

    /// A line for the log, with what the job is and where it is.
    pub(crate) fn log(&self, line: &str) {
        let mut job = String::new();
        self.keep(|entry| job = labels::job_place(&entry.job.kind, &entry.job.stage));
        events::log(&format!("{job}{line}"));
    }

    fn keep(&self, keep: impl FnOnce(&mut Entry)) {
        if let Some((queue, id)) = &self.0 {
            queue.keep(*id, keep);
        }
    }
}

/// A version is being written, until this is dropped.
#[must_use]
#[derive(Debug)]
pub struct Committing(Option<(Arc<Queue>, i64)>);

impl Committing {
    /// Nothing is left to be stopped: the job stays like this until it has ended.
    pub fn until_the_end(mut self) {
        self.0 = None;
    }
}

impl Drop for Committing {
    fn drop(&mut self) {
        if let Some((queue, id)) = &self.0 {
            queue.committed(*id);
        }
    }
}

pub(crate) fn interrupted() -> ErrorBody {
    ErrorBody::new(Exit::Interrupted, "the job was stopped", vec![], true)
}
