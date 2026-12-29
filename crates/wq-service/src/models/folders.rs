//! The request and result types of folder_check: what a folder the user
//! picked holds, before it becomes the data root.

#![allow(clippy::doc_markdown)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{DataScope, Years};

/// Look at a folder before choosing it as the data root.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FolderCheckRequest {
    pub path: String,
}

/// What a folder holds, and the room on its disk.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FolderCheck {
    /// The folder as every data root is written: ~ expanded, absolute, no "." or "..", no separator at the end.
    pub path: String,
    /// missing, empty and unfinished_build (a first build that a data_build goes on with): data_use_home takes it with
    /// empty_ok; app_data: data_use_home takes it; unused_copy (made by data_relocate and never used, see copy):
    /// data_use_home takes it once it is whole; python_data, incomplete and other: data_use_home refuses it
    /// (python_data_root, data_root_incomplete, not_empty).
    pub kind: FolderKind,
    /// Why data_use_home refuses the folder, as its refusal says it: for python_data, incomplete, other and an
    /// unused_copy that is not whole; null otherwise.
    pub why: Option<String>,
    /// Free bytes on the folder's disk (a missing folder's nearest existing parent's); null when unknown.
    pub free_bytes: Option<i64>,
    /// Bytes the folder's files take, for app_data and unused_copy; null otherwise or when unknown.
    pub data_bytes: Option<i64>,
    /// The last trading day of the data, for app_data and a whole unused_copy; left out otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub last_day: Option<String>,
    /// The folder holds folders.
    pub has_dirs: bool,
    /// For incomplete: only manifest.json is gone or damaged, and data_rebuild_manifest may make it anew where the
    /// folder is the data root in use; left out when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(extend("x-optional" = true))]
    pub rebuildable: bool,
    /// For app_data: files beside the versions that do not read, which stop some operations only; left out without any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(extend("x-optional" = true))]
    pub unreadable: Vec<UnreadableFile>,
    /// For unfinished_build: the years the build was asked for; left out when that is not known, as the next two.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub years: Option<Years>,
    /// For unfinished_build: the stocks it was asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub scope: Option<DataScope>,
    /// For unfinished_build: what the list of stocks was to be called; left out also when none was given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub pool_name: Option<String>,
    /// For unused_copy: whose it is, and how far it came; left out otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub copy: Option<UnusedCopy>,
}

/// A copy of a data root that was never used.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct UnusedCopy {
    /// The data root it was copied from.
    pub from: String,
    /// That is the data root in use now: data_relocate into this folder goes on with the copy.
    pub of_current: bool,
    /// Every file was copied and compared.
    pub whole: bool,
}

/// A file of a data root that does not read, and what that stops.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct UnreadableFile {
    /// Its path from the folder.
    pub file: String,
    /// What it stops and what to do, in Chinese.
    pub hint: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum FolderKind {
    Missing,
    Empty,
    AppData,
    PythonData,
    Incomplete,
    UnfinishedBuild,
    UnusedCopy,
    Other,
}
