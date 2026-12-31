//! The request and result types of wequant/service/update.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// Fetch BaoStock's trading days after the store's last one and merge them as one version.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct UpdateRequest {}

/// What the update did; ok unless conflicts or rejected rows stopped it (the store is then unchanged).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct UpdateResult {
    /// True when the check found nothing to act on.
    pub ok: bool,
    pub status: UpdateStatus,
    /// The outcome in one Chinese sentence (labels.update_statuses filled from this result).
    pub text: String,
    pub data_version: i64,
    /// The current version afterwards: the new one when updated.
    pub data_version_name: String,
    pub previous_version: i64,
    /// Days merged; with conflicts, the days held back.
    pub days: Vec<Date>,
    /// The first day BaoStock has not published yet; null when every closed day is in.
    pub waiting: Option<Date>,
    /// Resolutions proposed for conflicts, waiting for approval on the data page.
    pub proposed: i64,
    pub unresolved: i64,
    /// This update's data_issues rows by kind.
    pub issues: IndexMap<String, i64>,
    /// Index rows added, by code.
    pub indexes: IndexMap<String, i64>,
    /// Why BaoStock's rows were rejected; empty otherwise.
    pub problems: Vec<String>,
    /// Requests to BaoStock, the login included.
    pub requests: i64,
    /// New members of an index the data's scope names whose history was added (S2.11), as a version of its own.
    #[serde(default)]
    pub joined: i64,
    /// Rows of the days before this update that BaoStock had not published when they were asked for, filled in now as a
    /// version of their own; only those it filled in.
    #[serde(default)]
    pub filled: Vec<FilledDay>,
    /// The stocks whose data is not all there; left out when it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub missing: Option<Missing>,
    /// Why BaoStock kept it from doing all of it; left out when it did, and when something else was in the way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub stopped: Option<StoppedShort>,
}

/// The stocks whose missing rows of a day an update filled in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FilledDay {
    pub date: Date,
    pub codes: Vec<String>,
}
