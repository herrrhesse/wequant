//! The request and result types of folder_check, an operation only the App has (app_only.rs): what a folder the user
//! picked holds, before it becomes the data root.

#![allow(clippy::doc_markdown)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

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
    /// missing and empty: data_use_home takes it with empty_ok; app_data: data_use_home takes it; python_data,
    /// incomplete and other: data_use_home refuses it (python_data_root, data_root_incomplete, not_empty).
    pub kind: FolderKind,
    /// Why data_use_home refuses the folder, as its refusal says it: for python_data, incomplete and other; null
    /// otherwise.
    pub why: Option<String>,
    /// Free bytes on the folder's disk (a missing folder's nearest existing parent's); null when unknown.
    pub free_bytes: Option<i64>,
    /// Bytes the folder's files take, for app_data; null otherwise or when unknown.
    pub data_bytes: Option<i64>,
    /// The folder holds folders.
    pub has_dirs: bool,
    /// For app_data: files beside the versions that do not read, which stop some operations only; left out without any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(extend("x-optional" = true))]
    pub unreadable: Vec<UnreadableFile>,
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
    Other,
}
