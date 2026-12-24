//! The request and result types of data_versions and data_version_change, operations only the App has (app_only.rs),
//! and of the field data_status has of them: the data versions the App keeps by their roles, four at most.

#![allow(clippy::doc_markdown)]

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::types::{Date, Param};

/// List the data versions kept, by their roles.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct KeptVersionsRequest {}

/// The data versions kept and what for. It answers also where the version in use does not read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct KeptVersions {
    /// Says which versions and roles these are: a change asked for with another one is refused (versions_changed).
    pub state: String,
    /// Newest first.
    pub versions: Vec<KeptVersion>,
    /// The version that was in use before the user went back, until there is a new one; null when the user did not.
    pub rolled_back_from: Option<i64>,
    /// Without a candidate and with the version in use newer than the reliable one: why it is not the candidate. Null
    /// otherwise, and where a version this depends on does not read.
    pub no_candidate: Option<NoCandidate>,
}

/// One version kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct KeptVersion {
    /// The number requests take as data_version.
    pub id: i64,
    /// The display name, YYYYMMDD.N; null, as all the record says, where the version's record does not read.
    pub name: Option<String>,
    pub roles: Vec<VersionRole>,
    /// Its record reads, and its data files are there and whole by their size.
    pub readable: bool,
    /// For a version that is not readable: what is wrong and what follows, in Chinese.
    pub hint: Option<String>,
    /// Who made it the reliable version; null for the others.
    pub reliable_by: Option<ReliableBy>,
    pub first_date: Option<Date>,
    pub last_trade_date: Option<Date>,
    /// What the stocks the version holds bars for are called; with several layers, the widest one's.
    pub scope_label: Option<String>,
    pub stock_count: Option<i64>,
    /// Why it was made: the code (labels.version_reasons), its params and the text.
    pub reason_code: Option<String>,
    pub reason_params: Option<IndexMap<String, Option<Param>>>,
    pub reason: Option<String>,
    pub created_at: Option<String>,
    /// Of the candidate: when its 7 days are over.
    pub full_at: Option<String>,
    /// Why it is never chosen automatically, the user's own reason before the others; null when it may be.
    pub ruled_out: Option<RuledOutBy>,
}

/// A version by its number and name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct VersionRef {
    pub id: i64,
    /// Null where the version's record does not read.
    pub name: Option<String>,
}

/// Change the role of one version kept, or only say what that does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct VersionChangeRequest {
    /// use: the version becomes the one in use, and the one in use the previous one. mark_reliable: it is the reliable
    /// version until the user clears that. clear_reliable: it is no longer, and the App chooses again. mark_bad: it is
    /// never chosen automatically, and loses the role it has.
    pub action: VersionAction,
    #[schemars(range(min = 1))]
    pub version: i64,
    /// The state of the versions the user saw (data_versions, or data_status' rolled_back_from).
    pub state: String,
    /// Answer what the change does and change nothing.
    #[serde(default)]
    pub dry_run: bool,
}

/// What a change does, or did.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct VersionChanged {
    /// Versions no role keeps any more: they are deleted for good.
    pub removed: Vec<VersionRef>,
    /// Kept only until there is a new version, whether an update, a backfill or more stocks make it.
    pub removed_by_next_version: Vec<VersionRef>,
    /// The first day the next update adds to the version in use; null where the trading calendar does not say.
    pub next_update_from: Option<Date>,
    /// The reliable version after the change; null when there is none.
    pub reliable_after: Option<VersionRef>,
    /// The candidate after the change; null when there is none.
    pub candidate_after: Option<CandidateRef>,
    /// The kept versions made from this one, which hold its data.
    pub built_on_it: Vec<VersionRef>,
}

/// The candidate, and when its 7 days are over.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct CandidateRef {
    pub id: i64,
    pub name: String,
    pub full_at: String,
}

/// The version that was in use before the user went back to an older one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RolledBackFrom {
    pub id: i64,
    pub name: Option<String>,
    /// As data_versions': the user can go back to it.
    pub readable: bool,
    /// It stays when there is a new version, as it is the reliable one too.
    pub kept: bool,
    /// What a change of the versions' roles is asked for with (data_version_change).
    pub state: String,
}

/// What a version is kept for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum VersionRole {
    /// In use: what every page reads and an update builds on.
    Current,
    /// In use before that.
    Previous,
    /// Watched for 7 days before it becomes the reliable version.
    Candidate,
    Reliable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum ReliableBy {
    User,
    Auto,
}

/// Why a version is never chosen automatically.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum RuledOutBy {
    /// A later version recorded an error on one of its days.
    ErrorIssue,
    /// The user went back to an older version.
    RolledBack,
    MarkedBad,
}

/// Why the version in use is not the candidate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum NoCandidate {
    /// It recorded errors the version before it does not have.
    NewErrors,
    /// The same of a first build, which has none before it.
    FirstBuildErrors,
    /// The check of its files found an error.
    CheckFailed,
    NotChecked,
    /// The App's own updates did not make it.
    NotUpdatedHere,
    RuledOut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum VersionAction {
    Use,
    MarkReliable,
    ClearReliable,
    MarkBad,
}
