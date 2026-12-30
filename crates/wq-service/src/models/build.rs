//! The request and result types of wequant/service/build.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// How long a first build of the last `years` years of a scope will take.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct BuildEstimateRequest {
    #[serde(default = "BuildEstimateRequest::default_years")]
    pub years: Years,
    #[serde(default = "BuildEstimateRequest::default_scope")]
    #[schemars(extend("x-optional" = true))]
    pub scope: DataScope,
    /// The folder to build in, as folder_check takes its path (default, and where empty: the data root in use). The
    /// estimate leaves out what a build cut short there downloaded; one it cannot look into has nothing downloaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub home: Option<String>,
}

impl BuildEstimateRequest {
    pub(crate) fn default_years() -> Years {
        Years::Three
    }
    /// CSI 300 and CSI 500.
    pub(crate) fn default_scope() -> DataScope {
        DataScope {
            all: false,
            indexes: vec![OfferedIndex::Csi300, OfferedIndex::Csi500],
            stocks: Vec::new(),
        }
    }
}

/// A first build's size and expected time, from measured BaoStock speeds; BaoStock's own speed varies.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct BuildEstimate {
    pub years: i64,
    pub scope: DataScope,
    /// Stocks to fetch: an index's from member counts measured over the last 1, 3 and 5 years, a list's its codes.
    pub stocks: i64,
    /// Trading days, from BaoStock's calendar when the raw layer has it, else 243 a year.
    pub days: i64,
    pub requests: i64,
    /// Expected time; the frontend shows it as 预计约 X 小时.
    pub seconds: i64,
    /// Stocks whose history files the raw layer holds from an earlier, stopped build: they cost nothing again.
    pub already: i64,
    /// The first member-list day of each index of the scope (empty for every stock or a list alone): a backfill after
    /// the build stops at the latest of them.
    pub member_floors: Vec<BackfillFloor>,
    /// About how much of the disk the build takes, its downloads included, estimated on the high side.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub bytes: Option<i64>,
    /// About how much more the earlier years take that a data_backfill after the build adds, estimated as bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub history_bytes: Option<i64>,
    /// The days it takes at as many requests a day as BaoStock allows, today's so far taken off: mostly 1.
    pub calendar_days: i64,
    /// About how long that data_backfill takes, in seconds. Only where there are earlier years.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub history_seconds: Option<i64>,
    /// The days it takes, as calendar_days, without the requests of the build; null where there are no earlier years.
    pub history_calendar_days: Option<i64>,
}

/// A first build of an empty data root from BaoStock: the last `years` years of a scope.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct BuildRequest {
    #[serde(default = "BuildEstimateRequest::default_years")]
    pub years: Years,
    #[serde(default = "BuildEstimateRequest::default_scope")]
    #[schemars(extend("x-optional" = true))]
    pub scope: DataScope,
    /// The stock pool a scope's stocks are saved as once built (default 首次建库名单); unused without stocks.
    #[serde(default)]
    #[schemars(length(min = 1))]
    pub pool_name: Option<String>,
}

/// What a build or one backfill segment did.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct BuildResult {
    /// built: a new version; exists: the data root has data already (no new version); complete: no older history
    /// left; not_published: BaoStock has no day of the window yet.
    pub status: BuildStatus,
    pub version: Option<i64>,
    pub version_name: Option<String>,
    pub first: Option<Date>,
    pub last: Option<Date>,
    pub days: i64,
    pub requests: i64,
    pub seconds: f64,
    /// Stocks with bars in the version made; 0 without one.
    #[serde(default)]
    pub stocks: i64,
    /// The stock pool a build saved its scope's stocks as; null otherwise.
    #[serde(default)]
    pub pool_id: Option<String>,
    /// What there is to say of a build besides its status, in Chinese: stocks BaoStock has no data of, days not added
    /// and why, a build before that was completed instead or whose downloads were not used; left out without any.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[schemars(extend("x-optional" = true))]
    pub text: String,
    /// The stocks whose data is not all there; left out when it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub missing: Option<Missing>,
    /// Why BaoStock kept it from doing all of it; left out when it did, and when something else was in the way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub stopped: Option<StoppedShort>,
}

/// The history before the data root's first day, back to the start of `oldest`, one version per segment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct BackfillRequest {
    #[serde(default = "BackfillRequest::default_oldest")]
    #[schemars(range(min = 1990))]
    pub oldest: i64,
}

impl BackfillRequest {
    pub(crate) fn default_oldest() -> i64 {
        2000
    }
}

/// The segments added, newest first, until no history was left.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct BackfillResult {
    pub segments: Vec<BuildResult>,
    pub status: Complete,
    /// Set when the history stops at the first member list of an index of the oldest layer (S2.11).
    #[serde(default)]
    pub floor: Option<BackfillFloor>,
    /// The stocks whose data is not all there; left out when it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub missing: Option<Missing>,
}

/// How long adding scope to the data's widest layer will take.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ExtendEstimateRequest {
    /// What to add: an index, every stock or a list.
    pub scope: DataScope,
}

/// An extension's size and expected time; sends no request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ExtendEstimate {
    /// The widest layer's scope once extended.
    pub scope: DataScope,
    /// Nothing to fetch: the data holds it already from its first day, or holds every stock it picks.
    pub covered: bool,
    /// Stocks to fetch: those new to the data and those it holds only from a later day.
    pub stocks: i64,
    pub requests: i64,
    pub seconds: i64,
    /// The days it takes at as many requests a day as BaoStock allows, today's so far taken off: mostly 1.
    pub calendar_days: i64,
    /// The day the added stocks reach back to: the data's first day.
    pub since: Date,
    /// About how much more of the disk the data takes with them, the downloads included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub bytes: Option<i64>,
}

/// Add scope to the data's widest layer, newest years first, SEGMENT_YEARS years a version, back to its first day;
/// the same request again carries on a stopped extension.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ExtendRequest {
    pub scope: DataScope,
    /// The stock pool the added stocks are saved as (default 扩大范围名单); unused without stocks.
    #[serde(default)]
    #[schemars(length(min = 1))]
    pub pool_name: Option<String>,
}

/// The segments added, newest first, and the layers after them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ExtendResult {
    /// built: at least one segment; covered: nothing to add (no version).
    pub status: ExtendStatus,
    pub segments: Vec<BuildResult>,
    pub layers: Vec<ScopeLayer>,
    /// Stocks with bars now that had none before.
    pub added: i64,
    pub pool_id: Option<String>,
    /// What there is to say besides, in Chinese: listed stocks BaoStock has no data of, a stock pool that was not
    /// saved, versions that brought no stock and only made the scope wider; left out without any.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[schemars(extend("x-optional" = true))]
    pub text: String,
    /// The stocks whose data is not all there; left out when it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub missing: Option<Missing>,
}
