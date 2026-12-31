//! What a job shows of itself: its stage in one sentence, with what the stage's params lack.

use super::Job;
use crate::models::{ErrorBody, JobInfo};
use crate::ops::labels;
use crate::types::{Param, Params};

/// The kinds that go on where they were stopped, when they are started again.
pub(super) const GO_ON: [&str; 5] = [
    "data_build",
    "data_backfill",
    "data_extend",
    "data_fill",
    "data_relocate",
];

/// The JobInfo of job.
pub fn job_info(job: &Job) -> JobInfo {
    let mut params = params(job);
    let eta = params.shift_remove("eta_seconds").flatten();
    JobInfo {
        id: job.id,
        kind: job.kind.clone(),
        auto: job.auto.then_some(true),
        state: job.state,
        home: Some(job.home.clone()),
        request: job.request.clone(),
        data_version: None, // no job the App runs takes one yet
        data_version_name: None,
        position: job.position,
        cancellable: (!job.is_finished()).then_some(!job.committing && job.stage != "cancelling"),
        fraction: job.fraction,
        stage: job.stage.clone(),
        text: labels::job_text(&job.stage, &params),
        params,
        eta_seconds: eta.as_ref().and_then(Param::as_f64),
        error: job.error.clone(),
        source: job.source.clone(),
        kept: job.kept.clone(),
        created_at: job.created_at.clone(),
        started_at: job.started_at.clone(),
        ended_at: job.ended_at.clone(),
        seq: job.seq,
    }
}

/// The stage's params: the operation's own, a queued job's place, a failed one's reason, and whether an interrupted one
/// can go on.
fn params(job: &Job) -> Params {
    let (name, value) = match job.stage.as_str() {
        "queued" => ("position", job.position.map(Param::Int)),
        "failed" => ("reason", job.error.as_ref().map(|error| Param::Str(reason(error)))),
        "interrupted" => {
            let goes_on = GO_ON.contains(&job.kind.as_str());
            ("more", Some(Param::Str(if goes_on { "，可以继续" } else { "" }.into())))
        }
        _ => return job.params.clone(),
    };
    Params::from_iter([(name.to_string(), value)])
}

/// Why a job failed, in Chinese: its first hint, else its exit's sentence.
pub(super) fn reason(error: &ErrorBody) -> String {
    let hint = error.detail.iter().find_map(|detail| detail.hint.clone());
    hint.unwrap_or_else(|| labels::exit_text(error.exit).to_string())
}
