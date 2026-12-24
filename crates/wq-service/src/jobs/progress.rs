//! What a running operation tells the queue and hears from it: how far it is, whether to stop, and that it writes a
//! version now, which is not to be stopped halfway.

use std::sync::Arc;
use std::time::Duration;

use super::{Entry, Queue};
use crate::models::ErrorBody;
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

    /// The job has added a version. [`Progress::added`] tells them all, also those from before the job gave way to an
    /// update and its operation was run again.
    pub(crate) fn add(&self, version: Segment) {
        self.keep(|entry| entry.added.push(version));
    }

    pub(crate) fn added(&self) -> Vec<Segment> {
        let mut added = Vec::new();
        self.keep(|entry| added.clone_from(&entry.added));
        added
    }

    /// The history that gave way to this job does not go on after it, for this reason.
    pub(crate) fn bar(&self, why: ErrorBody) {
        self.keep(|entry| entry.bars = Some(why));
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
