//! data relocate (wequant/service/homes.py) for the App: the data root in use is moved or copied to another place, and
//! used there (wq_store::relocate copies, checks and deletes). The settings note where it goes before the last step, so
//! that a power cut leaves it at one of the two places, whole, and the App uses that one ([`settings`]). Pages read on
//! meanwhile, and what they save waits for the last step ([`crate::jobs::gate`]). The jobs not finished go along.

#[cfg(test)]
mod tests;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use wq_store::Error;
use wq_store::date::parse_timestamp;
use wq_store::relocate::{self as store, Host, Obstacle, Step, copy_of, obstacle, relocate, size};

use super::build::tenths;
use super::data::not_found;
use super::folder_check::{last_day, shown, target};
use super::homes::{home, refusal, settings_file};
use super::labels::JOB_KINDS;
use super::update::refused;
use crate::error::{Closed, closed, not_written};
use crate::files::{NotWritten, Why, failure};
use crate::folders::{Holds, holds, normalized, same};
use crate::jobs::gate::{Closed as Shut, Whom};
use crate::jobs::{Committing, Job, Progress, Queue};
use crate::json::JsonValue;
use crate::models::{ErrorBody, LeftFile, LeftWhy, RelocateMode, RelocateRequest, Relocated};
use crate::operations::Answer;
use crate::settings::{self, Moving};
use crate::types::{Exit, Param, Params};
use crate::{Context, disk};

const MB: u64 = 1 << 20;
const GB: f64 = (1u64 << 30) as f64;
/// How often a page hears how far the copy is.
const PACE: Duration = Duration::from_millis(100);
/// How long operations wait at once for one that goes on, and how long they are let in again before the next try.
const WAIT: Duration = Duration::from_secs(2);
const PAUSE: Duration = Duration::from_millis(500);
/// How long the old files are kept for operations that still read them.
const LEAVE: Duration = Duration::from_secs(60);

/// Put the data root in use into a new or empty folder, or into a copy of it that was cut short or never used, and use
/// it there. Cancelled or failed, it stays where it was and the copy goes.
pub fn data_relocate(request: RelocateRequest, context: &Context) -> Answer<Relocated> {
    let started = Instant::now();
    let file = settings_file(context)?;
    let progress = &context.progress;
    let queue = context.jobs.clone().unwrap_or_else(|| Queue::beside(file));
    let _alone = match progress.is_job() {
        true => None,
        false => {
            not_given(context)?;
            Some(queue.between_jobs(busy)?)
        }
    };
    let (from, _) = home(context)?;
    progress.report("relocate_check", 0.0, Params::new());
    let to = target(&request.to, context, "to")?;
    has_data(&from)?;
    no_job_in(&to, &queue)?;
    let failed = |error| failed(&from, &to, error);
    match obstacle(&from, &to) {
        Ok(None) => {}
        Ok(Some(why)) => return Err(in_the_way(&from, &to, why)),
        Err(Error::Format { .. } | Error::OtherFormat { .. }) => {
            return Err(in_the_way(&from, &to, Obstacle::NotEmpty)); // a mark that does not read
        }
        Err(error) => return Err(failed(error)),
    }
    let (_, total) = size(&from).map_err(failed)?;
    let mut app = App {
        progress,
        queue: &queue,
        settings: file,
        way: Moving {
            from: shown(&from),
            to: shown(&to),
            renamed: false,
        },
        moving: request.mode == RelocateMode::Move,
        total,
        copying: false,
        told: None,
        committing: None,
        shut: None,
        refusal: None,
    };
    let done = relocate(&from, &to, request.mode == RelocateMode::Move, &mut app);
    let done = done.map_err(|error| app.refusal.take().unwrap_or_else(|| failed(error)))?;
    if let Some(committing) = app.committing.take() {
        committing.until_the_end();
    }
    if !progress.is_job() {
        queue.settle(file, false); // else the queue does, once the job's record says that it is done
    }
    Ok(relocated(&app.way, request.mode, &done, started.elapsed()))
}

fn relocated(way: &Moving, mode: RelocateMode, done: &store::Relocated, took: Duration) -> Relocated {
    let left_files = done.left_behind.iter().map(|left| LeftFile {
        path: shown(&left.path),
        why: match left.why {
            store::Why::Same => LeftWhy::Same,
            store::Why::NotCopied => LeftWhy::NotCopied,
            store::Why::Changed => LeftWhy::Changed,
            store::Why::HalfWritten => LeftWhy::HalfWritten,
        },
    });
    let left_files: Vec<LeftFile> = left_files.collect();
    Relocated {
        home: way.to.clone(),
        previous: way.from.clone(),
        mode,
        files: done.files as i64,
        bytes: done.bytes as i64,
        renamed: done.renamed,
        seconds: tenths(took),
        left_behind: left_files.iter().map(|left| left.path.clone()).collect(),
        left_files,
    }
}

/// What the job would have answered that put the data at its new place before the power was cut; None for a job that
/// was not on this way.
pub(crate) fn cut_short(job: &Job, way: &Moving) -> Option<Relocated> {
    let text = |name: &str| match job.request.get(name) {
        Some(JsonValue::String(text)) => Some(text.as_str()),
        _ => None,
    };
    let to = normalized(Path::new(text("to")?)).ok()?;
    if shown(&to) != way.to {
        return None;
    }
    let moved = text("mode")? == RelocateMode::Move.as_str();
    let (files, bytes) = store::size(&to).ok()?;
    let done = store::Relocated {
        files,
        bytes,
        renamed: way.renamed,
        left_behind: if moved {
            store::end_move(Path::new(&way.from), &to)
        } else {
            vec![]
        },
    };
    let mode = if moved { RelocateMode::Move } else { RelocateMode::Copy };
    let time = |text: &Option<String>| text.as_deref().and_then(parse_timestamp);
    let took = time(&job.ended_at)
        .zip(time(&job.started_at))
        .map_or(0, |(end, start)| end - start);
    Some(relocated(
        way,
        mode,
        &done,
        Duration::from_secs(took.try_into().unwrap_or(0)),
    ))
}

/// Refused for a caller that names the data root itself: the next start names the old place again.
pub(super) fn not_given(context: &Context) -> Answer<()> {
    if context.home.is_none() {
        return Ok(());
    }
    let hint = "这次打开时已经指定了数据文件夹（--home 或环境变量 WEQUANT_HOME），换了位置，下次打开还是会去找原来的。请不要指定，重新打开以后再换位置";
    let message = "the data root was given by an argument or the environment, which the next start would find again";
    Err(refused(Exit::Usage, "home_is_given", message.into(), hint.into()))
}

/// The App on the data's way: it shows how far that is and knows what is in use.
struct App<'a> {
    progress: &'a Progress,
    queue: &'a Arc<Queue>,
    settings: &'a Path,
    way: Moving,
    moving: bool,
    /// The bytes of the data.
    total: u64,
    /// The data is copied file by file; else its folder gets another name.
    copying: bool,
    /// The stage a page heard of last, and when.
    told: Option<(&'static str, Instant)>,
    /// Held from the switch on: what comes then is not stopped halfway.
    committing: Option<Committing>,
    /// Held until the new place has everything, or the folder its old name again.
    shut: Option<Shut<'a>>,
    /// Why the App stopped it.
    refusal: Option<ErrorBody>,
}

impl App<'_> {
    /// Whether the App lets it go on; else why not is kept.
    fn may(&mut self, answer: Answer<()>) -> bool {
        self.refusal = answer.err();
        self.refusal.is_none()
    }

    fn switched(&mut self, last: &mut dyn FnMut() -> wq_store::Result<bool>) -> Answer<wq_store::Result<bool>> {
        let queue = self.queue;
        let whom = if self.copying { Whom::Saves } else { Whom::All };
        let shut = loop {
            if let Some(shut) = queue.gate.close(whom, WAIT) {
                break shut;
            }
            self.progress.wait(PAUSE)?;
        };
        let committing = self.progress.commit()?;
        if self.copying {
            self.progress.report("relocate_switch", 0.92, Params::new()); // a new name is no stage: it may be refused
        }
        let unwritten = |error| not_written(&error, vec![]);
        self.way.renamed = !self.copying;
        settings::begin_moving(self.settings, &self.way).map_err(unwritten)?;
        cut_here();
        let last = last();
        cut_here();
        let arrived = match last {
            Ok(true) => settings::arrived(self.settings, &self.way),
            _ => {
                let _ = settings::settled(self.settings); // what stays noted is no harm: the data never left
                return Ok(last);
            }
        };
        if let Err(error) = arrived {
            self.shut = (!self.copying).then_some(shut);
            return Err(unwritten(error));
        }
        cut_here();
        self.shut = Some(shut);
        self.committing = Some(committing);
        Ok(last)
    }
}

impl Host for App<'_> {
    fn has_room(&mut self, bytes: u64) -> bool {
        self.copying = true;
        let free = disk::free_bytes(Path::new(&self.way.to));
        let room = match free.filter(|&free| free < bytes) {
            Some(free) => Err(no_space(&self.way.to, free, bytes)),
            None => Ok(()),
        };
        self.may(room)
    }

    fn going_on(&mut self, step: Step) -> bool {
        let (stage, before, bytes) = match step {
            Step::Copied(bytes) => ("relocate_copy", 0, bytes),
            Step::Compared(bytes) => ("relocate_compare", self.total, bytes),
        };
        let told = self.told.filter(|(last, _)| *last == stage);
        if told.is_none_or(|(_, at)| at.elapsed() >= PACE) {
            let done = (before + bytes) as f64 / (2 * self.total.max(1)) as f64;
            let mb = |bytes: u64| Some(Param::Int((bytes / MB) as i64));
            let params = [
                ("done_mb".to_string(), mb(bytes)),
                ("total_mb".to_string(), mb(self.total)),
            ];
            self.progress
                .report(stage, 0.05 + 0.85 * done, Params::from_iter(params));
            self.told = Some((stage, Instant::now()));
        }
        let stopped = self.progress.check();
        self.may(stopped)
    }

    /// A copy of gigabytes is not for nothing where the user closes WeQuant; one that is cancelled goes.
    fn keeps_copy(&mut self) -> bool {
        self.progress.is_closing()
    }

    fn switch(&mut self, last: &mut dyn FnMut() -> wq_store::Result<bool>) -> wq_store::Result<bool> {
        self.switched(last).unwrap_or_else(|refusal| {
            self.refusal = Some(refusal);
            Err(Error::Stopped)
        })
    }

    fn let_in(&mut self) {
        self.queue.go_on_at(&self.way);
        cut_here();
        self.shut = None;
        cut_here();
        if self.moving && self.copying {
            self.progress.report("relocate_remove", 0.95, Params::new());
            self.queue.gate.until_left(LEAVE);
        }
    }
}

/// Refused where there is nothing to put anywhere. Damaged data goes as it is, and an unfinished build.
fn has_data(from: &Path) -> Answer<()> {
    match holds(from) {
        Ok(Holds::Missing | Holds::Empty | Holds::Other) => {
            Err(not_found("no_store", format!("no store at {}", shown(from)), vec![]))
        }
        Ok(found @ (Holds::PythonData | Holds::UnfinishedCopy(_))) => {
            let mut failure = refusal(from, &found, false);
            failure.detail[0].loc.clear();
            Err(failure)
        }
        Ok(Holds::AppData | Holds::Incomplete(_) | Holds::UnfinishedBuild(_)) | Err(_) => Ok(()), // the copy finds out
    }
}

/// Refused while a job is to work in the folder the data goes to: a first build that waits there.
fn no_job_in(to: &Path, queue: &Queue) -> Answer<()> {
    let to = shown(to);
    let jobs = queue.unfinished();
    let Some(job) = jobs
        .iter()
        .find(|job| job.home.as_ref().is_some_and(|home| same(home, &to)))
    else {
        return Ok(());
    };
    let known = JOB_KINDS.iter().find(|(kind, ..)| *kind == job.kind);
    let what = known.map_or(job.kind.as_str(), |(_, label, _)| label);
    let hint = format!("新位置里还有没做完的任务（{what}）：请等它做完，或者先取消它，也可以换一个位置");
    let message = format!("job {} works in {to}", job.id);
    Err(refused(Exit::Locked, "store_busy", message, hint))
}

fn in_the_way(from: &Path, to: &Path, why: Obstacle) -> ErrorBody {
    let at = shown(to);
    if why == Obstacle::Inside {
        let message = format!("{at} and the data root {} contain each other", shown(from));
        return ErrorBody::one(Exit::Usage, "inside", message);
    }
    let mut failure = ErrorBody::one(Exit::Usage, "not_empty", format!("{at} is not an empty folder"));
    if let Some(hint) = taken(to) {
        failure.detail[0].hint = Some(hint);
    }
    failure
}

/// What is in the way in the folder to, and what to do; None where the code's own sentence says it.
fn taken(to: &Path) -> Option<String> {
    let hint = match holds(to).ok()? {
        Holds::AppData => format!(
            "那里已经有一份完整的 WeQuant 数据{}。可以直接改用它，或者换一个位置",
            about(to)
        ),
        Holds::UnfinishedCopy(whose) => format!(
            "那里是从 {} 复制来的一份，没有做完，不能用，也不是现在这份数据的，所以不会去覆盖它。不要了的话，请自己删掉那个文件夹再来，或者换一个位置",
            whose.display()
        ),
        Holds::UnfinishedBuild(_) => "那里上次建库没有做完。请换一个位置，或者先到那里接着建".to_string(),
        Holds::PythonData => "那里是 Python 版 WeQuant 的数据。请换一个空文件夹".to_string(),
        Holds::Incomplete(_) => "那里有一份打不开的 WeQuant 数据，不会去覆盖它。请换一个位置".to_string(),
        Holds::Missing | Holds::Empty | Holds::Other => return None,
    };
    Some(hint)
}

/// Of the data in root, as the sentence goes on: its last day, and whose copy it is while it was never used.
fn about(root: &Path) -> String {
    let last = last_day(root).map(|day| format!("，最后一天是 {day}"));
    let whose = copy_of(root).ok().flatten();
    let whose = whose.map(|whose| format!("，是从 {} 复制来的，还没有用过", whose.display()));
    [last, whose].into_iter().flatten().collect()
}

fn no_space(to: &str, free: u64, bytes: u64) -> ErrorBody {
    let message = format!("{to} has {free} bytes free; the data takes {bytes}");
    let (free, bytes) = (free as f64 / GB, bytes as f64 / GB);
    let hint = format!("新位置所在的磁盘只剩 {free:.1} GB，这些数据需要 {bytes:.1} GB：请换一个位置，或者先腾出空间");
    refused(Exit::Usage, "no_space", message, hint)
}

/// Why the data stays where it was, in words for the user.
fn failed(from: &Path, to: &Path, error: Error) -> ErrorBody {
    let message = error.to_string();
    let there = error.path().is_some_and(|path| path.starts_with(to));
    match error {
        Error::Locked { .. } => {
            let hint = match there {
                true => "另一个 WeQuant 正在用新位置的文件夹：请等它做完，或者换一个位置",
                false => "正在更新或者整理数据，等它做完以后再换位置",
            };
            refused(Exit::Locked, "store_busy", message, hint.into())
        }
        Error::Linked { path } => {
            let at = shown(&path);
            let hint = match path == from {
                true => format!(
                    "数据文件夹 {at} 是指向别处的链接，不能移动。可以选「复制过去」，或者先改用它指向的文件夹，再移动"
                ),
                false => format!(
                    "{at} 是指向别处的链接，它指向的文件不会跟着走。请把链接换成它指向的文件或文件夹本身，再换位置"
                ),
            };
            refused(Exit::Usage, "outside_data_root", message, hint)
        }
        Error::Io { path, source } if !there => {
            let what = if path.is_dir() { Closed::folder } else { Closed::file };
            closed(what(&path, source), vec![])
        }
        Error::Io { path, source } => match failure(source) {
            Why::Other(source) => closed(Closed::file(&path, source), vec![]),
            why => not_written(&NotWritten { path, why }, vec![]),
        },
        Error::Format { .. } if there => ErrorBody::one(Exit::Usage, "copy_mismatch", message),
        Error::Invalid(_) => in_the_way(from, to, Obstacle::NotEmpty), // since it was looked at
        _ => ErrorBody::new(Exit::Internal, message, vec![], true),
    }
}

fn busy() -> ErrorBody {
    let hint = "有任务还没有做完，排队的也算。请等它做完，或者先取消它，再换位置";
    refused(
        Exit::Locked,
        "store_busy",
        "a background job has not finished".into(),
        hint.into(),
    )
}

/// Where a test may cut the work short, as a power cut does.
pub(crate) fn cut_here() {
    #[cfg(test)]
    tests::cut();
}
