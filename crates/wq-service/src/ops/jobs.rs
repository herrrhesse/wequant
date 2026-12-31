//! jobs start | list | show | cancel | result (wequant/service/jobs.py) over the App's queue (crate::jobs).

use std::sync::Arc;

use super::folder_check::shown;
use super::status::data_status;
use super::{backtest, homes, relocate, runs};
use crate::auto_update::{self, Facts};
use crate::error::{Closed, closed, usage};
use crate::jobs::{self, Queue, job_info};
use crate::json::{JsonValue, Object};
use crate::models::{
    ErrorBody, ErrorDetail, JobInfo, JobKind, JobList, JobRef, JobStartRequest, JobState, JobsListRequest, RestsWhy,
    StatusRequest,
};
use crate::operations::{self, Answer, Operation, not_ported};
use crate::types::Exit;
use crate::{Context, pyjson, validate};

/// Queue a job, its request checked now; it starts once those before it are finished, and works on the data root in
/// use now.
pub fn jobs_start(request: JobStartRequest, context: &Context) -> Answer<JobInfo> {
    let kind = request.kind.as_str();
    let find = context
        .jobs
        .as_ref()
        .map_or(operations::ported as jobs::Find, |queue| queue.find);
    let operation = find(kind).ok_or_else(|| not_ported(kind))?;
    let queue = queue(context)?;
    if request.kind == JobKind::DataRelocate {
        relocate::not_given(context)?;
    }
    let asked = checked(operation, request.request)?;
    let under = |mut refusal: ErrorBody| {
        under_request(&mut refusal.detail);
        refusal
    };
    let (home, _) = homes::home(context)?;
    if let (JobKind::RunsRerun, Some(JsonValue::String(id))) = (request.kind, asked.get("id")) {
        // rather than once the job has waited
        runs::again(&home, id).map_err(under)?;
    }
    if request.kind == JobKind::BacktestSweep {
        backtest::check(&asked, &home).map_err(under)?;
    }
    let auto = request.auto.then(|| facts(request.kind, context)).transpose()?;
    let named = shown(&home);
    let context = Context {
        home: Some(home),
        home_from_environment: false,
        ..context.clone()
    };
    queue.submit(operation, asked, context, named, auto.as_ref())
}

/// What an update that WeQuant starts by itself goes by; refused for another job, and for data that does not read.
fn facts(kind: JobKind, context: &Context) -> Answer<Facts> {
    if kind != JobKind::DataUpdate {
        let message = format!("{} is never started by WeQuant itself", kind.as_str());
        let detail = ErrorDetail {
            hint: Some("只有“更新到今天”能自动开始，别的任务请自己点".into()),
            ..ErrorDetail::new("not_automatic", message, vec!["auto".into()])
        };
        return Err(usage(vec![detail], true));
    }
    let status = data_status(StatusRequest::default(), context);
    let status = status.map_err(|_| auto_update::refusal(Some(RestsWhy::Damaged)))?;
    Ok(Facts::of(&status, context))
}

/// The unfinished jobs first, in queue order, then the finished ones of the data root in use, newest first. Without a
/// queue there is none.
pub fn jobs_list(_: JobsListRequest, context: &Context) -> Answer<JobList> {
    let Some(queue) = &context.jobs else {
        return Ok(JobList { jobs: vec![], limit: 1 });
    };
    let (home, _) = homes::in_use(context)?;
    let home = shown(&home);
    let (unfinished, finished) = queue
        .list()
        .map_err(|error| closed(Closed::folder(queue.folder(), error), vec![]))?;
    let finished = finished.iter().rev().filter(|job| job.home == home);
    Ok(JobList {
        jobs: unfinished.iter().chain(finished).map(job_info).collect(),
        limit: 1,
    })
}

/// Where one job is.
pub fn jobs_show(request: JobRef, context: &Context) -> Answer<JobInfo> {
    let found = queue(context)?.find_job(request.id);
    found.as_ref().map(job_info).ok_or_else(|| unknown(request.id))
}

/// Cancel a job: a queued one never starts, a running one stops and leaves nothing half done; a finished one stays as
/// it is.
pub fn jobs_cancel(request: JobRef, context: &Context) -> Answer<JobInfo> {
    let found = queue(context)?.cancel(request.id)?;
    found.as_ref().map(job_info).ok_or_else(|| unknown(request.id))
}

/// End the wait of a job that waits for BaoStock, so that it tries now; one that does not wait stays as it is, and so
/// does one that rests from too many logins.
pub fn jobs_try_now(request: JobRef, context: &Context) -> Answer<JobInfo> {
    let found = queue(context)?.try_now(request.id);
    found.as_ref().map(job_info).ok_or_else(|| unknown(request.id))
}

/// A succeeded job's result, the JSON its operation gave; a failed or cancelled job's ErrorBody; NOT_FOUND while it has
/// not finished, and where a result kept from an earlier time WeQuant was open does not read.
pub fn jobs_result(request: JobRef, context: &Context) -> Answer<String> {
    let queue = queue(context)?;
    let job = queue.find_job(request.id).ok_or_else(|| unknown(request.id))?;
    if job.state == JobState::Succeeded {
        return queue.result(job.id).ok_or_else(|| unreadable(job.id));
    }
    Err(job.error.unwrap_or_else(|| {
        let state = job.state.as_str();
        let message = format!("job {} is {state}; its result comes when it has finished", job.id);
        located("job_unfinished", message)
    }))
}

fn queue(context: &Context) -> Answer<&Arc<Queue>> {
    context.jobs.as_ref().ok_or_else(jobs::none)
}

/// The request as the operation takes it, its errors located under request.
fn checked(operation: &Operation, request: Object) -> Answer<Object> {
    let given = pyjson::loads(&JsonValue::Object(request).to_json()).expect("a request's own JSON reads");
    let checked = validate::validated(&(operation.request)(), &given).map_err(|(mut details, complete)| {
        under_request(&mut details);
        usage(details, complete)
    })?;
    match checked {
        JsonValue::Object(request) => Ok(request),
        other => unreachable!("a request model gives an object, not {}", other.to_json()),
    }
}

fn under_request(details: &mut [ErrorDetail]) {
    for detail in details {
        detail.loc.insert(0, "request".into());
    }
}

fn unknown(id: i64) -> ErrorBody {
    located("unknown_job", format!("no job {id} is kept"))
}

fn unreadable(id: i64) -> ErrorBody {
    let mut failure = located(
        "job_result_unreadable",
        format!("job {id} succeeded; its result does not read"),
    );
    failure.detail[0].hint = Some(jobs::UNREADABLE.to_string());
    failure
}

fn located(code: &str, message: String) -> ErrorBody {
    let detail = ErrorDetail::new(code, message.clone(), vec!["id".into()]);
    ErrorBody::new(Exit::NotFound, message, vec![detail], true)
}
