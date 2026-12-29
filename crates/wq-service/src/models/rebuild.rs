//! The request and result types of data_rebuild_manifest.

#![allow(clippy::doc_markdown)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::VersionRole;
use crate::types::Date;

/// Make manifest.json anew from the version files, where it is gone or damaged; without a version, only say what the
/// data would be then.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RebuildRequest {
    /// The version this operation says will be in use, once the user agrees to it: the files are looked at again, and
    /// nothing is changed where another version is found (versions_changed). Null: nothing is changed.
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub version: Option<i64>,
}

/// The data by the version files. What only manifest.json knew is lost: which versions the user marked as reliable or
/// as having problems, and whether the user had gone back to an older one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Rebuild {
    /// manifest.json was written; false: this is what it would be.
    pub done: bool,
    /// The version in use: the newest whole one.
    pub version: i64,
    /// Newest first.
    pub versions: Vec<FoundVersion>,
    /// The newer version that is damaged, and what the one in use lacks of it; null where the newest is whole.
    pub passed_over: Option<PassedOver>,
    /// The damaged manifest.json is kept under this name, in the same folder; null where it was gone.
    pub copy: Option<String>,
}

/// One version file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FoundVersion {
    pub id: i64,
    /// Null, as all the record says, where it does not read.
    pub name: Option<String>,
    /// Empty: the next version, whatever makes it, deletes this one for good. A whole one stays once it is marked as
    /// reliable.
    pub roles: Vec<VersionRole>,
    pub first_date: Option<Date>,
    pub last_trade_date: Option<Date>,
    pub scope_label: Option<String>,
    pub stock_count: Option<i64>,
    /// What is wrong with it, in Chinese; null for a whole one.
    pub problem: Option<String>,
    /// The file that is gone or damaged, relative to the data root; null for a whole one.
    pub file: Option<String>,
}

/// What going on without a damaged version costs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct PassedOver {
    pub id: i64,
    /// The history that would be missing, as the next field; null where none would, or its record does not read.
    pub lost_from: Option<Date>,
    pub lost_to: Option<Date>,
    /// The stocks that would be missing because it was made for more of them.
    pub lost_stocks: i64,
    /// About how long downloading them again takes at most; null where nothing is lost, or that is not known.
    pub seconds: Option<i64>,
    /// An update brings back all that is missing.
    pub update_restores: bool,
    /// All this in Chinese, and what to do first.
    pub hint: String,
}
