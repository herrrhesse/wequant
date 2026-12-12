//! manifest.json and versions/<id>.json.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// manifest.json's format.
pub const MANIFEST_FORMAT: u32 = 1;

/// The format of a version: of versions/<id>.json and of everything it lists (the tables' columns, the grid fields,
/// meta/securities, which repeats the number). Any change to what a version holds takes the next number, and readers
/// refuse a version of another number by name rather than by whatever field it lacks. 2: meta/securities gained
/// list_days_bound.
pub const VERSION_FORMAT: u32 = 2;

/// manifest.json: the version readers open, and the one kept to roll back to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub current: u64,
    pub previous: Option<u64>,
}

/// A whole file of a version: an axis, a table or a JSON file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub path: String,
    pub sha256: String,
    pub bytes: u64,
    /// Records of a table file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u64>,
}

/// One year of one grid field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockEntry {
    pub year: i32,
    /// The block's first trading day, YYYY-MM-DD (the header holds it as days since 1970-01-01).
    pub start: String,
    pub rows: u64,
    pub cols: u64,
    pub path: String,
    pub sha256: String,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridEntry {
    pub dtype: String,
    pub blocks: Vec<BlockEntry>,
}

/// Why a version was made: a reason code and its parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reason {
    pub code: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarInfo {
    pub days: u64,
    pub first: Option<String>,
    pub last: Option<String>,
}

/// versions/<id>.json: everything a version holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VersionDoc {
    pub format: u32,
    pub id: u64,
    /// The current version when this one was committed.
    pub parent: Option<u64>,
    pub created_at: String,
    pub reason: Reason,
    /// Where the data came from: the writer's own record (the Python store version exported, the BaoStock run...).
    #[serde(default)]
    pub source: Value,
    /// What the derived fields were computed with: rule-book digest, limit format...
    #[serde(default)]
    pub derived: Value,
    pub calendar: CalendarInfo,
    pub codes: u64,
    /// axis/calendar, axis/codes, meta/securities, meta/factors, meta/members, meta/index_bars, issues.
    pub files: BTreeMap<String, FileEntry>,
    /// One entry per grid field, its blocks by year.
    pub grid: BTreeMap<String, GridEntry>,
}

impl VersionDoc {
    /// Every file the version needs, as (path, sha256, bytes).
    pub fn all_files(&self) -> Vec<(&str, &str, u64)> {
        let whole = self
            .files
            .values()
            .map(|f| (f.path.as_str(), f.sha256.as_str(), f.bytes));
        let blocks = self
            .grid
            .values()
            .flat_map(|g| g.blocks.iter().map(|b| (b.path.as_str(), b.sha256.as_str(), b.bytes)));
        whole.chain(blocks).collect()
    }
}
