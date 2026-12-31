//! The request and result types of wequant/service/storage.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// Pin a run so the archive's size limit never removes it (cleanup then keeps its version), or unpin it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct PinRunRequest {
    #[schemars(length(min = 1))]
    pub id: String,
    #[serde(default = "PinRunRequest::default_pinned")]
    pub pinned: bool,
}

impl PinRunRequest {
    pub(crate) fn default_pinned() -> bool {
        true
    }
}

/// Name an archived run, or take its name off (the App's own request).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RenameRunRequest {
    #[schemars(length(min = 1))]
    pub id: String,
    /// At most 80 characters in one line, blanks around them dropped; null or blank: no name.
    #[schemars(length(max = 80), regex(pattern = r"^[^\x00-\x1f\x7f]*$"))]
    pub name: Option<String>,
}

/// The run and the name it has now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RunRenamed {
    pub id: String,
    pub name: Option<String>,
}

/// The data root's settings (<home>/settings.json) as they read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct SettingsOut {
    /// The run archive's size limit; beyond it the oldest unpinned runs go when a run is archived.
    pub runs_limit_gb: f64,
    /// Data versions cleanup keeps, besides the pinned ones, the one in use and those pinned runs read.
    pub keep_versions: Option<i64>,
    /// What requests without a data_version read; null: the current version.
    pub version_in_use: Option<i64>,
    pub pinned_versions: Vec<i64>,
    pub pinned_runs: Vec<String>,
    /// WeQuant updates the data by itself once there are new trading days.
    pub auto_update: bool,
    /// Why a value of settings.json reads as its default.
    pub problems: Vec<String>,
    /// Each of problems in Chinese: which setting, and how it reads now. Left out without any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(extend("x-optional" = true))]
    pub problem_hints: Vec<String>,
}

/// Remove one archived run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct DeleteRunRequest {
    #[schemars(length(min = 1))]
    pub id: String,
}

/// The run removed and the bytes it took.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RunDeleted {
    pub id: String,
    pub bytes: i64,
}

/// How much each part of the data root takes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct UsageRequest {}

/// Bytes on disk, the limits, and what cleanup would free.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct StorageUsage {
    /// The data the current version and the one in use read.
    pub current: i64,
    /// Files only other kept versions read.
    pub versions: i64,
    /// Panels.
    pub cache: i64,
    /// The run archive.
    pub runs: i64,
    pub runs_limit: i64,
    pub keep_versions: Option<i64>,
    /// Files and manifests of versions cleanup does not keep.
    pub free_versions: i64,
    /// Panels of versions other than the one in use.
    pub free_cache: i64,
    /// The oldest unpinned runs beyond the archive's limit.
    pub free_runs: i64,
    /// All of it.
    pub free: i64,
    /// Why no run is cleaned up, in Chinese: settings.json does not say which are to stay. Left out where it does, and
    /// without runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub runs_kept: Option<String>,
    /// The whole data root, the downloads and what the user put there too: what data_relocate takes along. In
    /// storage_usage's answer; left out where that cannot be counted: a folder does not list, or something is a link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub folder: Option<FolderSize>,
}

/// How much a folder holds (the App's own model).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FolderSize {
    pub files: i64,
    pub bytes: i64,
}

/// Clean up now: versions, runs over the limit and panels, as cleanup keeps them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct CleanupRequest {
    /// Only count.
    #[serde(default)]
    pub dry_run: bool,
}

/// Usage before and after, and what went.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Cleanup {
    pub before: StorageUsage,
    pub after: StorageUsage,
    pub files_removed: i64,
    pub runs_removed: Vec<String>,
    pub panels_removed: i64,
}

/// The data root's settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct SettingsRequest {}

/// New settings; a null field keeps its own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct SettingsUpdate {
    #[serde(default)]
    #[schemars(extend("exclusiveMinimum" = 0))]
    pub runs_limit_gb: Option<f64>,
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub keep_versions: Option<i64>,
    #[serde(default)]
    pub auto_update: Option<bool>,
}
