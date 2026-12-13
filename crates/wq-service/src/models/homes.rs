//! The request and result types of wequant/service/homes.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// A data root moved or copied and in use.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Relocated {
    pub home: String,
    pub previous: String,
    pub mode: RelocateMode,
    pub files: i64,
    pub bytes: i64,
    /// A move on one disk: the folder was renamed, nothing copied.
    pub renamed: bool,
    pub seconds: f64,
    /// After a move, files of the old folder that could not be removed (the data is safe in the new one).
    pub left_behind: Vec<String>,
}

/// Read and write another data root from now on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct UseHomeRequest {
    pub path: String,
    /// Also a new or empty folder, made when missing (the setup's 换一个文件夹, F-33); a folder with other files is
    /// still refused (not_empty).
    #[serde(default)]
    pub empty_ok: bool,
}

/// The data root now in use, and the one before.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct HomeSwitched {
    pub home: String,
    pub previous: String,
}

/// How far the first-run setup has got, as the frontend saved it; every field may be null.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct SetupState {
    /// The wizard's step, e.g. folder, source, build, history, import_check, import, ready.
    #[serde(default)]
    pub step: Option<String>,
    #[serde(default)]
    pub source: Option<SetupSource>,
    /// The folder chosen in the wizard.
    #[serde(default)]
    pub home: Option<String>,
    /// Years of history a BaoStock build starts with.
    #[serde(default)]
    pub years: Option<Years>,
    /// The build's or import's background job.
    #[serde(default)]
    pub job_id: Option<i64>,
    /// The folder of the user's own data to import.
    #[serde(default)]
    pub import_path: Option<String>,
    /// Add the earlier years in the background once the build is done (F-33).
    #[serde(default)]
    pub backfill: Option<bool>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

/// No fields.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct SetupStatusRequest {}

/// The data root in use, whether it needs the first-run setup, and the setup's saved progress.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct SetupStatus {
    pub home: String,
    /// Where the folder comes from: --home, $WEQUANT_HOME, the user's last choice, or the system's default.
    pub home_source: HomeSource,
    pub has_data: bool,
    /// True while the folder holds no WeQuant data: the frontend shows the first-run setup.
    pub needs_setup: bool,
    pub setup: SetupState,
}

// A field left out is None and keeps the saved value; one given as null is Some(None) (pydantic's exclude_unset).
/// The setup's progress to keep (each field given replaces the saved one); clear forgets all of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct SetupSaveRequest {
    /// The wizard's step, e.g. folder, source, build, history, import_check, import, ready.
    #[serde(default, deserialize_with = "given")]
    pub step: Option<Option<String>>,
    #[serde(default, deserialize_with = "given")]
    pub source: Option<Option<SetupSource>>,
    /// The folder chosen in the wizard.
    #[serde(default, deserialize_with = "given")]
    pub home: Option<Option<String>>,
    /// Years of history a BaoStock build starts with.
    #[serde(default, deserialize_with = "given")]
    pub years: Option<Option<Years>>,
    /// The build's or import's background job.
    #[serde(default, deserialize_with = "given")]
    pub job_id: Option<Option<i64>>,
    /// The folder of the user's own data to import.
    #[serde(default, deserialize_with = "given")]
    pub import_path: Option<Option<String>>,
    /// Add the earlier years in the background once the build is done (F-33).
    #[serde(default, deserialize_with = "given")]
    pub backfill: Option<Option<bool>>,
    #[serde(default, deserialize_with = "given")]
    pub updated_at: Option<Option<String>>,
    #[serde(default)]
    pub clear: bool,
}

/// A field that is there, its value null or not.
fn given<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(found: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(found).map(Some)
}
