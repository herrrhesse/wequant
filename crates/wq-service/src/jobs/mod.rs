//! The App's job queue (wequant/service/queue.py): a long operation started with jobs start runs here, on a thread of
//! its own, one at a time in the order they came. A data update or a backtest takes minutes and history hours, so these
//! go first: history that is being added is stopped, waits as a queued job again and then goes on by itself, unless an
//! update ended because BaoStock cannot be used. An update that waits for BaoStock lets a backtest go first alike.
//!
//! A job works on the data root that was in use when it was started, also once another one is chosen; where the data
//! itself gets another place, its jobs go along ([`Queue::go_on_at`]). Each change goes to the listener of
//! [`crate::events`], the last one after the result and the record can be read.
//!
//! WeQuant may be open twice. The one that has jobs holds jobs/.lock until they are finished: two never run at once,
//! nor log in to BaoStock together. A record that says its job goes on while no one holds the lock is of a job that was
//! cut short, by a crash or a power cut: it is interrupted. An operation that logs in to BaoStock itself holds it too
//! ([`Queue::between_jobs`]): the jobs started meanwhile wait.
//!
//! The shell keeps the one [`Queue`], gives it to the operations ([`crate::Context::jobs`]) and closes it: with
//! [`Queue::unfinished`] and [`Queue::stop_all`] before the window goes, with [`Queue::close_if_idle`] before an update
//! is installed and [`Queue::reopen`] when that failed.

pub(crate) mod gate;
mod info;
mod progress;
mod record;
mod run;
#[cfg(test)]
pub(crate) mod tests;

use std::any::Any;
use std::fmt;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use wq_data::update::Outcome;
use wq_store::relocate;

pub use info::job_info;
pub(crate) use progress::interrupted;
pub use progress::{Committing, Progress};
pub use record::{End, Job};
use record::{KEPT, Records};
use run::Run;

use crate::auto_update::{Ahead, Facts};
use crate::error::not_written;
use crate::files::{NotWritten, failure};
use crate::folders::same;
use crate::json::{JsonValue, Object};
use crate::lock::Lock;
use crate::models::{ErrorBody, JobInfo, JobState, Kept, SourceKind, SourceState};
use crate::operations::{self, Answer, Operation};
use crate::ops::labels;
use crate::ops::listing::Listing;
use crate::ops::relocate::cut_here;
use crate::ops::segments::Segment;
use crate::settings::{self, Moving};
use crate::types::{Exit, Params};
use crate::{Context, auto_update, events};

/// How long stop_all waits for a job to stop.
const STOP: Duration = Duration::from_secs(5);
/// How long it waits for a version that is being written.
const COMMIT: Duration = Duration::from_secs(60);

/// The operation a kind of job runs; None for one the App does not do yet.
pub(crate) type Find = fn(&str) -> Option<&'static Operation>;

/// The jobs of this process, and the records of all.
pub struct Queue {
    records: Records,
    pub(crate) find: Find,
    /// How long stop_all waits: for a job, and for a version being written.
    patience: (Duration, Duration),
    live: Mutex<Live>,
    changed: Condvar,
    pub(crate) listing: Listing,
    /// Whom the switch to another place of the data keeps waiting.
    pub(crate) gate: gate::Gate,
}

/// What the queue holds in memory.
#[derive(Default)]
struct Live {
    /// The jobs not finished, in the order they start or go on; the running one is first, or behind the ones that it
    /// gives way to.
    jobs: Vec<Entry>,
    /// Held while there are any, and between them for an operation.
    lock: Option<Lock>,
    /// An operation has the queue, and no job starts ([`Between`]).
    between: bool,
    /// A thread runs them.
    working: bool,
    /// No job is taken any more.
    closed: bool,
    /// The jobs finished since WeQuant was opened, oldest first, as many as are kept: a page that follows one gets its
    /// result whatever the disk does.
    finished: Vec<Finished>,
    /// Changes nobody has been told of yet.
    news: Vec<JobInfo>,
}

struct Entry {
    job: Job,
    operation: &'static Operation,
    context: Context,
    stop: Option<Stop>,
    /// How much was done, and the versions added, when it last gave way.
    before: f64,
    added: Vec<Segment>,
    /// Why the jobs that gave way to it do not go on after it, and what is wrong with BaoStock then.
    bars: Option<(ErrorBody, SourceState)>,
    /// It waits for BaoStock.
    waits: Option<Waiting>,
    /// What an update had done when it last gave way.
    earlier: Option<Outcome>,
    /// What it asks BaoStock, for the log.
    run: Option<Run>,
    /// When it started.
    began: Option<String>,
}

/// A job's wait for BaoStock.
struct Waiting {
    /// Whether the user may end it.
    may_hurry: bool,
    /// They did.
    hurried: bool,
}

impl Entry {
    fn lets_pass(&self, kind: &str) -> bool {
        self.job.lets_pass(kind, self.waits.is_some())
    }
}

struct Finished {
    job: Job,
    /// The JSON of one that succeeded.
    result: Option<String>,
}

/// No job runs while this is kept.
#[must_use]
#[derive(Debug)]
pub(crate) struct Between(Arc<Queue>);

impl Drop for Between {
    fn drop(&mut self) {
        self.0.change(|live| {
            live.between = false;
            live.unlock();
        });
    }
}

/// The right to ask BaoStock for a caller that runs no jobs itself (wq op), its own as long as the lock lives: BaoStock
/// serves one login at a time, and the jobs of a WeQuant that is open need theirs. None for a job, which has it, where
/// a server on this computer is asked, and beside an App that never had a job.
pub(crate) fn alone(context: &Context) -> Answer<Option<Lock>> {
    if context.jobs.is_some() || context.baostock.is_some() {
        return Ok(None);
    }
    let jobs = context
        .app_settings
        .as_ref()
        .map(|settings| settings.with_file_name("jobs"));
    let jobs = jobs.filter(|folder| folder.is_dir()).map(Records);
    jobs.map(|jobs| jobs.lock_soon(busy_elsewhere)).transpose()
}

/// Why a job is to stop.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stop {
    Cancelled,
    Closing,
    /// Another goes first; the job goes on after it.
    GivesWay,
}

impl Queue {
    /// The queue of the App whose settings file this is; its records are in the folder jobs beside it. Nothing is
    /// written before the first job, but for data on its way to another place when WeQuant was cut short.
    pub fn beside(settings: &Path) -> Arc<Queue> {
        let queue = Queue::new(settings, operations::ported, (STOP, COMMIT));
        queue.settle(settings, true);
        Arc::new(queue)
    }

    pub(crate) fn new(settings: &Path, find: Find, patience: (Duration, Duration)) -> Queue {
        Queue {
            records: Records(settings.with_file_name("jobs")),
            find,
            patience,
            live: Mutex::default(),
            changed: Condvar::new(),
            listing: Listing::default(),
            gate: gate::Gate::default(),
        }
    }

    /// Queues a job of operation on a checked request; context names the data root it works on. auto is what an update
    /// goes by that WeQuant starts by itself: looked at here, where no other can start meanwhile.
    pub(crate) fn submit(
        self: &Arc<Self>,
        operation: &'static Operation,
        request: Object,
        context: Context,
        home: String,
        auto: Option<&Facts>,
    ) -> Answer<JobInfo> {
        self.change(|live| {
            if live.closed {
                return Err(closing());
            }
            self.own(live, another)?;
            let place = live.place(operation.name);
            let may = auto.map_or(Ok(()), |facts| {
                auto_update::begin(facts, live.ahead_of_update(&home), &context)
            });
            let job = may.and_then(|()| self.first_record(live, operation.name, home, request, auto.is_some()));
            if job.is_err() {
                live.unlock();
            }
            let job = job?;
            let context = Context {
                progress: Progress(Some((self.clone(), job.id))),
                ..context
            };
            let info = job_info(&job);
            live.news.push(info.clone());
            let entry = Entry {
                job,
                operation,
                context,
                stop: None,
                before: 0.0,
                added: Vec::new(),
                bars: None,
                waits: None,
                earlier: None,
                run: None,
                began: None,
            };
            live.jobs.insert(place, entry);
            let behind = live.jobs.get(place + 1).map(|entry| &entry.job);
            if let Some(running) = behind.filter(|job| job.state == JobState::Running).map(|job| job.id) {
                self.stop(live, running, Stop::GivesWay);
            }
            if !live.working {
                live.working = true;
                let queue = self.clone();
                thread::spawn(move || queue.work());
            }
            Ok(info)
        })
    }

    /// Keeps every job from running until the answer is dropped, for an operation that logs in to BaoStock itself; one
    /// started meanwhile waits in the queue. While there is a job, also another WeQuant's, the refusal is busy's.
    pub(crate) fn between_jobs(self: &Arc<Self>, busy: fn() -> ErrorBody) -> Answer<Between> {
        self.change(|live| {
            if live.closed {
                return Err(closing());
            }
            if live.between || !live.jobs.is_empty() {
                return Err(busy());
            }
            self.own(live, busy)?;
            live.between = true;
            Ok(Between(self.clone()))
        })
    }

    /// As [`Self::between_jobs`], for an operation on a data root's versions that sends nothing: only a job on that
    /// data root is in its way. None while jobs of others go on: then one on this may start meanwhile, and does not
    /// find the version it began with once it writes its own.
    pub(crate) fn without_jobs_in(self: &Arc<Self>, home: &str, busy: fn() -> ErrorBody) -> Answer<Option<Between>> {
        let of_others = {
            let live = self.live();
            if live.jobs.iter().any(|entry| same(&entry.job.home, home)) {
                return Err(busy());
            }
            !live.jobs.is_empty()
        };
        match of_others {
            true => Ok(None),
            false => self.between_jobs(busy).map(Some),
        }
    }

    /// The data gets another place, so its jobs go on there, those not finished before anything else looks at them.
    pub(crate) fn go_on_at(&self, Moving { from, to, .. }: &Moving) {
        self.change(|live| {
            for entry in live.jobs.iter_mut().filter(|entry| same(&entry.job.home, from)) {
                entry.job.home.clone_from(to);
                entry.job.seq += 1;
                entry.context.home = Some(to.into());
                let _ = self.records.save(&entry.job); // else it still names the old place once WeQuant is cut short
                live.news.push(job_info(&entry.job));
            }
            let finished = live.finished.iter_mut().map(|finished| &mut finished.job);
            for job in finished.filter(|job| same(&job.home, from)) {
                job.home.clone_from(to);
            }
        });
    }

    /// Ends the data's way to another place that the settings note, for a caller without a job, and at the start (cut),
    /// where a power cut left it so. Not while another WeQuant has jobs: it may be on the way.
    pub(crate) fn settle(&self, settings: &Path, cut: bool) {
        if settings::moving(settings).is_none() {
            return;
        }
        let live = self.live(); // no job starts meanwhile
        let lock = live.lock.is_none().then(|| self.records.lock());
        if !matches!(lock, Some(Err(_))) {
            self.arrive(settings, cut);
        }
    }

    /// The new place counts as used from now on, the records name it, and the note goes. Where that was cut short, what
    /// another program saved at the old place meanwhile goes along, and the job that was on the way is done, once the
    /// data is found to be there.
    fn arrive(&self, settings: &Path, cut: bool) {
        let Some(way) = settings::moving(settings) else {
            return;
        };
        if settings::configured_home(settings).as_ref() == Some(&way.to) {
            if relocate::in_use(Path::new(&way.to)).is_err() {
                return; // the next start tries again
            }
            cut_here();
            if cut && way.renamed {
                relocate::bring_along(Path::new(&way.from), Path::new(&way.to));
            }
            if cut {
                self.finish_relocation(&way);
            }
            self.follow(&way);
        }
        let _ = settings::settled(settings);
    }

    /// The records of the jobs done, and of those another start of WeQuant left, name the data's new place.
    fn follow(&self, Moving { from, to, .. }: &Moving) {
        for id in self.records.ids().unwrap_or_default() {
            if let Some(job) = self.records.read(id).filter(|job| same(&job.home, from)) {
                let _ = self.records.save(&Job {
                    home: to.clone(),
                    ..job
                });
                cut_here();
            }
        }
    }

    /// The job that put the data at its new place, and was cut short after that, has done it: the last that ran.
    fn finish_relocation(&self, way: &Moving) {
        let ids = self.records.ids().unwrap_or_default().into_iter().rev();
        let mut running = ids
            .filter_map(|id| self.records.read(id))
            .filter(|job| job.state == JobState::Running);
        let Some(mut job) = running.next() else {
            return;
        };
        job.end(End::Done);
        let Some(result) = crate::ops::relocate::cut_short(&job, way) else {
            return;
        };
        let result = serde_json::to_string(&result).expect("a result serializes");
        let saved = self.records.save_result(job.id, &result);
        let _ = saved.and_then(|()| self.records.save(&job));
        cut_here();
    }

    /// Whether WeQuant is closing, or an update is being installed.
    pub(crate) fn is_closed(&self) -> bool {
        self.live().closed
    }

    /// What there is before an update of home's data, were it started now.
    pub(crate) fn ahead_of_update(&self, home: &str) -> Ahead {
        self.live().ahead_of_update(home)
    }

    /// The jobs this process has not finished, in queue order.
    pub fn unfinished(&self) -> Vec<JobInfo> {
        self.live().in_order().into_iter().map(job_info).collect()
    }

    /// Stops every job of this process and takes no more: true once none is left, false when one goes on after 5
    /// seconds (60 while it writes a version). The next start then finds that job interrupted.
    pub fn stop_all(&self) -> bool {
        self.change(|live| {
            live.closed = true;
            for id in live.ids() {
                self.stop(live, id, Stop::Closing);
            }
        });
        let (stop, commit) = self.patience;
        let last = Instant::now() + commit;
        let mut until = Instant::now() + stop;
        let mut committing = false;
        let mut live = self.live();
        while live.between || !live.jobs.is_empty() {
            // a job that has just written its version still has to end
            let was = std::mem::replace(&mut committing, live.jobs.iter().any(|entry| entry.job.committing));
            if was && !committing {
                until = Instant::now() + stop;
            }
            let left = if committing { last } else { until }.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            live = self
                .changed
                .wait_timeout(live, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        true
    }

    /// Takes no more jobs, if this process has none: whether it has none. Before an update is installed. An operation
    /// between jobs hears it, and is waited for.
    pub fn close_if_idle(&self) -> bool {
        let mut live = self.live();
        let idle = live.jobs.is_empty();
        if idle {
            live.closed = true;
            drop(
                self.changed
                    .wait_timeout_while(live, self.patience.0, |live| live.between),
            );
        }
        idle
    }

    /// Takes jobs again, after an update could not be installed.
    pub fn reopen(&self) {
        self.live().closed = false;
    }

    /// Where the records are.
    pub(crate) fn folder(&self) -> &Path {
        &self.records.0
    }

    /// The jobs this process has not finished, in queue order, and every finished one, by number. Another WeQuant's
    /// unfinished ones are left out: this one does not hear how they go on.
    pub(crate) fn list(&self) -> io::Result<(Vec<Job>, Vec<Job>)> {
        self.change(|live| {
            let ids = self.records.ids()?;
            let known = ids.iter().filter_map(|id| self.job(live, *id));
            let finished = known.filter(Job::is_finished).collect();
            Ok((live.in_order().into_iter().cloned().collect(), finished))
        })
    }

    /// The job of a number, another WeQuant's as its record has it.
    pub(crate) fn find_job(&self, id: i64) -> Option<Job> {
        self.change(|live| self.job(live, id))
    }

    /// The result's JSON of a succeeded job; None when it was done before WeQuant was opened, and its file does not
    /// read.
    pub(crate) fn result(&self, id: i64) -> Option<String> {
        let live = self.live();
        let known = live.finished.iter().find(|finished| finished.job.id == id);
        known
            .and_then(|finished| finished.result.clone())
            .or_else(|| self.records.result(id))
    }

    /// Stops a job: a queued one never starts, a running one is asked to stop and shows it; a finished one stays as it
    /// is. None for no job; refused for another WeQuant's.
    pub(crate) fn cancel(&self, id: i64) -> Answer<Option<Job>> {
        self.change(|live| {
            self.stop(live, id, Stop::Cancelled);
            match self.job(live, id) {
                Some(job) if !job.is_finished() && live.entry(id).is_none() => Err(another()),
                found => Ok(found),
            }
        })
    }

    /// The job of a number as it is now: this process's, or its record's. A record that says the job goes on is another
    /// WeQuant's while that holds the lock; else the job was cut short, and is interrupted.
    fn job(&self, live: &mut Live, id: i64) -> Option<Job> {
        if let Some(job) = live.known(id) {
            return Some(job.clone());
        }
        let job = self.records.read(id)?;
        let lock = match (&live.lock, job.is_finished()) {
            (_, true) => return Some(job),
            (Some(_), _) => None,
            (None, _) => match self.records.lock() {
                Ok(lock) => Some(lock),
                Err(_) => return Some(job),
            },
        };
        let mut job = self.records.read(id)?; // again: it may have ended before the lock was free
        if !job.is_finished() {
            job.end(End::Interrupted);
            let _ = self.records.save(&job); // what the disk does not take is marked the next time
        }
        drop(lock);
        Some(job)
    }

    /// Takes the lock unless it is this process's already, tried for a moment; held is the refusal while another
    /// WeQuant has it.
    fn own(&self, live: &mut Live, held: fn() -> ErrorBody) -> Answer<()> {
        if live.lock.is_none() {
            live.lock = Some(self.records.lock_soon(held)?);
        }
        Ok(())
    }

    /// The record of a new job, on the disk before the job is known.
    fn first_record(&self, live: &Live, kind: &str, home: String, request: Object, auto: bool) -> Answer<Job> {
        let ids = self.records.ids().map_err(|error| {
            let path = self.records.0.clone();
            let why = failure(error);
            not_written(&NotWritten { path, why }, vec![])
        })?;
        let before = live.jobs[..live.place(kind)].iter();
        let job = Job {
            id: ids.last().copied().max(live.last()).unwrap_or(0) + 1,
            kind: kind.to_string(),
            auto,
            home,
            request,
            state: JobState::Queued,
            position: Some(1 + before.filter(|entry| entry.job.position.is_some()).count() as i64),
            stage: "queued".into(),
            fraction: 0.0,
            params: Params::new(),
            error: None,
            source: None,
            kept: None,
            created_at: wq_store::date::utc_now(),
            started_at: None,
            ended_at: None,
            seq: 0,
            committing: false,
        };
        self.records.save(&job).map_err(|error| not_written(&error, vec![]))?;
        Ok(job)
    }

    /// Runs the jobs until none is left.
    fn work(&self) {
        while let Some((id, operation, request, context)) = self.started() {
            let run = AssertUnwindSafe(|| crate::run(operation, JsonValue::Object(request), &context));
            let (end, result) = match catch_unwind(run) {
                Ok(Ok(result)) => (End::Done, Some(result)),
                Ok(Err(error)) if error.exit == Exit::Interrupted => (End::Cancelled, None),
                Ok(Err(error)) => (End::Failed(error), None),
                Err(panic) => (End::Crashed(words(&*panic)), None),
            };
            self.tell(id, &end);
            self.change(|live| self.end(live, id, end, result));
        }
    }

    /// Tells the log what came of a job that asked BaoStock, before anyone else hears that it ended.
    fn tell(&self, id: i64, end: &End) {
        let mut told = None;
        self.keep(id, |entry| {
            told = entry.run.take().map(|run| (run, entry.job.clone(), entry.stop));
        });
        if let Some((run, job, stop)) = told {
            let lines = run.last_lines(&job, stop, end);
            let kind = labels::job_name(&job.kind);
            lines.iter().for_each(|line| events::log(&format!("{kind} {line}")));
        }
    }

    /// The first job, started once no operation has the queue. None can take it from then on: there is a job.
    fn started(&self) -> Option<(i64, &'static Operation, Object, Context)> {
        drop(self.changed.wait_while(self.live(), |live| live.between));
        self.change(|live| self.next(live))
    }

    /// Starts the first job; None when there is none, and the thread ends.
    fn next(&self, live: &mut Live) -> Option<(i64, &'static Operation, Object, Context)> {
        let Some(entry) = live.jobs.first_mut() else {
            live.working = false;
            return None;
        };
        entry.job.start();
        entry.began.get_or_insert_with(entry.context.fresh.now);
        let _ = self.records.save(&entry.job); // the record still says it is queued: as unfinished as running
        live.news.push(job_info(&entry.job));
        let started = (
            entry.job.id,
            entry.operation,
            entry.job.request.clone(),
            entry.context.clone(),
        );
        Some(started)
    }

    /// Asks job id to stop, if it is one of this process's and nobody has, or only for another to go first; one that
    /// has not started ends at once.
    fn stop(&self, live: &mut Live, id: i64, why: Stop) {
        let first = live
            .jobs
            .first()
            .map(|entry| entry.job.kind.clone())
            .unwrap_or_default();
        let asked = |entry: &Entry| entry.stop.is_some_and(|stop| stop != Stop::GivesWay);
        let Some(entry) = live.entry(id).filter(|entry| !asked(entry)) else {
            return;
        };
        entry.stop = Some(why);
        if entry.job.state == JobState::Queued {
            return self.end(live, id, End::Cancelled, None);
        }
        match why {
            Stop::GivesWay => entry.job.gives_way(&first),
            _ => entry.job.at("cancelling", entry.job.fraction, Params::new()),
        }
        let info = job_info(&entry.job);
        live.news.push(info);
    }

    /// Job id, stopped for another, waits in its place behind that.
    fn wait_again(&self, entry: &mut Entry) {
        entry.stop = None;
        entry.before = entry.job.fraction;
        entry.job.state = JobState::Queued;
        (entry.job.source, entry.job.kept) = (None, None);
        let _ = self.records.save(&entry.job);
    }

    /// Ends job id, on the disk first; one that gave way goes on later.
    fn end(&self, live: &mut Live, id: i64, end: End, result: Option<String>) {
        let at = live.jobs.iter().position(|entry| entry.job.id == id);
        let at = at.expect("a job ends once");
        if matches!(end, End::Cancelled) && live.jobs[at].stop == Some(Stop::GivesWay) {
            return self.wait_again(&mut live.jobs[at]);
        }
        let Entry {
            mut job,
            context,
            stop,
            bars,
            began,
            ..
        } = live.jobs.remove(at);
        let end = match end {
            End::Cancelled if stop == Some(Stop::Closing) => End::Interrupted,
            end => end,
        };
        auto_update::ended(&job, &end, result.as_deref(), began.as_deref(), &context);
        job.end(end);
        live.news.push(job_info(&job));
        // What the disk does not take is known as long as WeQuant is open. The record says how the job ended even where
        // its result was not taken: reopened, WeQuant answers that this does not read, not that the job was cut short.
        if let Some(result) = &result {
            let _ = self.records.save_result(id, result);
        }
        let saved = self.records.save(&job).is_ok();
        // only now: a power cut before it finds the note, and that the job is done
        if let Some(settings) = context.settings.filter(|_| saved && job.kind == "data_relocate") {
            self.arrive(&settings, false);
        }
        live.finished.push(Finished { job, result });
        let beyond = live.finished.len().saturating_sub(KEPT);
        live.finished.drain(..beyond);
        if let Some((why, source)) = bars {
            for id in live.waiting() {
                if let Some(entry) = live.entry(id) {
                    entry.job.source = Some(source.clone());
                }
                self.end(live, id, End::Failed(why.clone()), None);
            }
        }
        if live.jobs.is_empty() {
            self.records.prune();
            live.unlock();
        }
    }

    fn report(&self, id: i64, stage: &str, fraction: f64, params: Params) {
        self.change(|live| {
            if let Some(entry) = live.entry(id).filter(|entry| entry.stop.is_none()) {
                let done = entry.before + (1.0 - entry.before) * fraction;
                if entry.job.stage != stage {
                    // from one stage to the next it went on without what failed; after a wait it is asked once more
                    entry.job.source = entry.job.source.take().filter(|_| entry.job.stage == "source_wait");
                    entry.job.kept = None;
                }
                entry.job.at(stage, done, params);
                let info = job_info(&entry.job);
                live.news.push(info);
            }
        });
    }

    /// Job id shows what is wrong with BaoStock beside the stage it is at, or no longer.
    fn ails(&self, id: i64, source: Option<SourceState>) {
        self.change(|live| {
            let entry = live.entry(id).filter(|entry| entry.stop.is_none());
            if let Some(entry) = entry.filter(|entry| source.is_some() || entry.job.source.is_some()) {
                (entry.job.source, entry.job.kept) = (source, None);
                entry.job.seq += 1;
                let info = job_info(&entry.job);
                live.news.push(info);
            }
        });
    }

    /// Waits for time to pass or job id to be stopped: whether it is.
    fn wait(&self, id: i64, time: Duration) -> bool {
        let goes_on = |live: &mut Live| live.entry(id).is_some_and(|entry| entry.stop.is_none());
        let waited = self.changed.wait_timeout_while(self.live(), time, goes_on);
        let (mut live, _) = waited.unwrap_or_else(PoisonError::into_inner);
        !goes_on(&mut live)
    }

    /// Job id waits for BaoStock, as it shows, for so long or until the user has it tried now, or it is to stop: how
    /// long it waited, None where it is to stop. An update lets the jobs behind it go first that ask BaoStock nothing.
    fn hold(&self, id: i64, time: Duration, (source, kept): (SourceState, Kept), params: Params) -> Option<Duration> {
        let began = Instant::now();
        self.change(|live| {
            let entry = live.entry(id).filter(|entry| entry.stop.is_none())?;
            entry.waits = Some(Waiting {
                may_hurry: source.kind != SourceKind::ManyLogins,
                hurried: false,
            });
            (entry.job.source, entry.job.kept) = (Some(source), Some(kept));
            entry.job.at("source_wait", entry.job.fraction, params);
            let info = job_info(&entry.job);
            live.news.push(info);
            if live.let_pass(id) {
                self.stop(live, id, Stop::GivesWay);
            }
            Some(())
        })?;
        let goes_on = |live: &mut Live| {
            let entry = live.entry(id);
            entry.is_some_and(|entry| entry.stop.is_none() && entry.waits.as_ref().is_some_and(|waits| !waits.hurried))
        };
        let waited = self.changed.wait_timeout_while(self.live(), time, goes_on);
        let (mut live, _) = waited.unwrap_or_else(PoisonError::into_inner);
        let entry = live.entry(id)?;
        entry.waits = None;
        entry.stop.is_none().then(|| began.elapsed())
    }

    /// Ends the wait of a job of this process for BaoStock, unless that rests from too many logins: the job as it is.
    pub(crate) fn try_now(&self, id: i64) -> Option<Job> {
        self.change(|live| {
            let waits = live.entry(id).and_then(|entry| entry.waits.as_mut());
            if let Some(waits) = waits.filter(|waits| waits.may_hurry) {
                waits.hurried = true;
            }
            self.job(live, id)
        })
    }

    /// Job id writes a version from now on, unless it is to stop: whether it may.
    fn commit(&self, id: i64) -> bool {
        self.change(|live| {
            let Some(entry) = live.entry(id).filter(|entry| entry.stop.is_none()) else {
                return false;
            };
            entry.job.commits(true);
            let info = job_info(&entry.job);
            live.news.push(info);
            true
        })
    }

    fn committed(&self, id: i64) {
        self.change(|live| {
            if let Some(entry) = live.entry(id) {
                entry.job.commits(false);
                let info = job_info(&entry.job);
                live.news.push(info);
            }
        });
    }

    /// Whether job id is to stop as WeQuant closes, not because the user cancelled it.
    fn is_closing(&self, id: i64) -> bool {
        self.live()
            .entry(id)
            .is_some_and(|entry| entry.stop == Some(Stop::Closing))
    }

    /// Changes what is kept of job id until it ends.
    fn keep(&self, id: i64, keep: impl FnOnce(&mut Entry)) {
        self.live().entry(id).map(keep);
    }

    fn live(&self) -> MutexGuard<'_, Live> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes what the queue holds, then tells the listener, without the lock on it.
    fn change<T>(&self, change: impl FnOnce(&mut Live) -> T) -> T {
        let mut live = self.live();
        let done = change(&mut live);
        live.renumber();
        let news = std::mem::take(&mut live.news);
        drop(live);
        self.changed.notify_all();
        news.iter().for_each(events::notify);
        done
    }
}

impl fmt::Debug for Queue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Queue").field(&self.records.0).finish()
    }
}

impl Live {
    /// Lets the lock go once nothing needs it.
    fn unlock(&mut self) {
        if self.jobs.is_empty() && !self.between {
            self.lock = None;
        }
    }

    fn entry(&mut self, id: i64) -> Option<&mut Entry> {
        self.jobs.iter_mut().find(|entry| entry.job.id == id)
    }

    /// The job of a number, where the memory has it rather than its record.
    fn known(&self, id: i64) -> Option<&Job> {
        let unfinished = self.jobs.iter().map(|entry| &entry.job);
        let finished = self.finished.iter().map(|finished| &finished.job);
        unfinished.chain(finished).find(|job| job.id == id)
    }

    /// The jobs not finished, the running one first, also while it gives way.
    fn in_order(&self) -> Vec<&Job> {
        let mut jobs: Vec<&Job> = self.jobs.iter().map(|entry| &entry.job).collect();
        jobs.sort_by_key(|job| job.state != JobState::Running);
        jobs
    }

    /// Where a new job goes: before the first job that gives way to its kind, else last.
    fn place(&self, kind: &str) -> usize {
        let first = self.jobs.iter().position(|entry| entry.lets_pass(kind));
        first.unwrap_or(self.jobs.len())
    }

    fn ahead_of_update(&self, home: &str) -> Ahead {
        const UPDATE: &str = "data_update";
        let updates = |entry: &Entry| entry.job.kind == UPDATE && same(&entry.job.home, home);
        let in_the_way = |entry: &Entry| entry.job.asks_source() && !entry.lets_pass(UPDATE);
        match &self.jobs {
            jobs if jobs.iter().any(updates) => Ahead::Update,
            jobs if self.between || jobs.iter().any(in_the_way) => Ahead::Busy,
            _ => Ahead::Nothing,
        }
    }

    /// Puts the jobs behind job id that it lets pass before it: whether there are any.
    fn let_pass(&mut self, id: i64) -> bool {
        let Some(at) = self.jobs.iter().position(|entry| entry.job.id == id) else {
            return false;
        };
        let behind = self.jobs.split_off(at + 1);
        let waiting = &self.jobs[at];
        let (first, last): (Vec<_>, Vec<_>) = behind.into_iter().partition(|entry| waiting.lets_pass(&entry.job.kind));
        let any = !first.is_empty();
        self.jobs.splice(at..at, first);
        self.jobs.extend(last);
        any
    }

    /// The queued jobs that give way.
    fn waiting(&self) -> Vec<i64> {
        let jobs = self.jobs.iter().map(|entry| &entry.job);
        let waiting = jobs.filter(|job| job.state == JobState::Queued && job.adds_history());
        waiting.map(|job| job.id).collect()
    }

    fn ids(&self) -> Vec<i64> {
        self.jobs.iter().map(|entry| entry.job.id).collect()
    }

    /// The highest number of a job of this process, whose record may be gone.
    fn last(&self) -> Option<i64> {
        let unfinished = self.jobs.iter().map(|entry| entry.job.id);
        let finished = self.finished.iter().map(|finished| finished.job.id);
        unfinished.chain(finished).max()
    }

    /// Gives the queued jobs their places; one that moved up has changed.
    fn renumber(&mut self) {
        let queued = self.jobs.iter_mut().filter(|entry| entry.job.state == JobState::Queued);
        for (entry, place) in queued.zip(1..) {
            if entry.job.position != Some(place) {
                entry.job.position = Some(place);
                entry.job.seq += 1;
                self.news.push(job_info(&entry.job));
            }
        }
    }
}

const CLOSING: &str = "WeQuant 正在关闭，不能开始新任务";
const ANOTHER: &str = "另一个 WeQuant 正在运行后台任务，请等它做完，或者到那个窗口里操作";
const ELSEWHERE: &str = "打开着的 WeQuant 正在做后台任务，BaoStock 一次只能给一个任务用：等它做完再试";
/// Of a caller without a queue; the code's own sentence in the labels.
pub(crate) const NONE: &str = "后台任务只在打开着的 WeQuant 里运行";
/// Of job_result_unreadable, in the labels too.
pub(crate) const UNREADABLE: &str =
    "记录结果的文件坏了或读不了。任务本身已经做完，不用重做；更新或建库的数据以数据页为准";

/// The refusal of a caller without a queue (wq op).
pub(crate) fn none() -> ErrorBody {
    no_queue("background jobs run while WeQuant is open", NONE)
}

/// The refusal once WeQuant takes no more jobs, and of what it stops then.
pub(crate) fn closing() -> ErrorBody {
    no_queue("WeQuant is closing", CLOSING)
}

fn another() -> ErrorBody {
    no_queue("another WeQuant is running background jobs", ANOTHER)
}

/// The refusal of a caller without a queue that would take the login of a job.
fn busy_elsewhere() -> ErrorBody {
    let mut refused = ErrorBody::one(
        Exit::Locked,
        "store_busy",
        "a WeQuant that is open is running background jobs",
    );
    refused.detail[0].hint = Some(ELSEWHERE.to_string());
    refused
}

fn no_queue(message: &str, hint: &str) -> ErrorBody {
    let mut refused = ErrorBody::one(Exit::Usage, "no_job_queue", message);
    refused.detail[0].hint = Some(hint.to_string());
    refused
}

/// What a panic said.
fn words(panic: &(dyn Any + Send)) -> String {
    let said = panic.downcast_ref::<String>().map(String::as_str);
    let said = said.or_else(|| panic.downcast_ref::<&str>().copied());
    said.unwrap_or("it panicked").to_string()
}
