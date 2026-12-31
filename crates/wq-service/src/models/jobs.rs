//! The request and result types of wequant/service/jobs.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// A job to start: its kind and its operation's request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct JobStartRequest {
    pub kind: JobKind,
    /// The request the operation takes (backtest: a BacktestRequest, runs_rerun: a RunRequest, data_update: {}); a null
    /// data_version is pinned to the version current now, so a version committed while the job waits or runs changes
    /// nothing. An update builds on the version current when it plans and commits nothing if the store moved on
    /// meanwhile.
    #[serde(default)]
    pub request: IndexMap<String, JsonValue>,
    /// WeQuant starts it by itself: data_update alone, refused with auto_update_rests unless data_status's
    /// auto_update.start is true.
    #[serde(default)]
    pub auto: bool,
}

/// Where one job is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct JobInfo {
    pub id: i64,
    /// A code of labels.job_kinds.
    pub kind: String,
    /// WeQuant started it by itself; left out for a job of the user's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub auto: Option<bool>,
    pub state: JobState,
    /// The data root it works on, as setup_status writes it; it stays there when another one is chosen, and goes along
    /// when data_relocate puts that one somewhere else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub home: Option<String>,
    /// The request as the job runs it, data_version pinned.
    pub request: IndexMap<String, JsonValue>,
    pub data_version: Option<i64>,
    /// Null once that version is no longer kept.
    pub data_version_name: Option<String>,
    /// Place in the queue, 1 = next to start; null unless queued.
    pub position: Option<i64>,
    /// Whether jobs_cancel still stops it: not while it writes a version or takes another place of the data into use.
    /// Left out once it has finished.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub cancellable: Option<bool>,
    /// Done, from 0 to 1.
    pub fraction: f64,
    /// A code of labels.job_stages; its template filled from params is text.
    pub stage: String,
    pub params: IndexMap<String, Option<Param>>,
    /// The stage in one Chinese sentence.
    pub text: String,
    /// Expected seconds left, for the jobs that measure their own pace (a first build, a backfill); null otherwise
    /// (F-33).
    #[serde(default)]
    pub eta_seconds: Option<f64>,
    /// Why a failed or cancelled job has no result; null otherwise.
    pub error: Option<ErrorBody>,
    /// What is wrong with BaoStock, while the job waits for it, and once that ended it or it was cancelled waiting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub source: Option<SourceState>,
    /// What there is already: while a job that adds data waits, and once it failed or was cancelled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub kept: Option<Kept>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    /// Counts the job's changes.
    pub seq: i64,
}

/// Every job kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct JobsListRequest {}

/// Running and queued jobs first, in queue order, then finished ones, newest first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct JobList {
    pub jobs: Vec<JobInfo>,
    /// Jobs that run at a time; the others wait.
    pub limit: i64,
}

/// One job.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct JobRef {
    #[schemars(range(min = 1))]
    pub id: i64,
}
