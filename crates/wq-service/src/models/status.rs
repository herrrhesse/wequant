//! The request and result types of wequant/service/status.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// One store version to describe.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct StatusRequest {
    /// Store version to read (default: the current one).
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub data_version: Option<i64>,
}

/// One store version: its tables and meta, next to every version the store keeps.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct DataStatus {
    pub data_version: i64,
    /// The version's display name, YYYYMMDD.N.
    pub data_version_name: String,
    /// The current version: the newest data, which updates build on.
    pub current_version: i64,
    /// What requests without a data_version read: the version set in use while it is kept, else the current one.
    pub version_in_use: i64,
    /// A version other than the current one is in use; data_use_version with null goes back.
    pub using_old_version: bool,
    /// The first trading day after the current version's last, by BaoStock's calendar in the raw layer; null without
    /// that calendar or a day after it.
    pub next_trading_day: Option<Date>,
    /// data update has a closed trading day to fetch (a day closes at 18:00 Shanghai time); null without the
    /// calendar.
    pub update_due: Option<bool>,
    /// Versions the store keeps, oldest first.
    pub versions: Vec<i64>,
    /// The same versions with their names and reasons, newest first.
    pub version_list: Vec<StatusVersionInfo>,
    /// Older versions the store keeps whose record does not read, oldest first: versions and version_list leave them
    /// out, and no old file is cleaned up while they are kept; left out when there is none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(extend("x-optional" = true))]
    pub unreadable_versions: Vec<UnreadableDataVersion>,
    /// The version that was in use before the user went back to an older one, until there is a new version; left out
    /// when the user did not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub rolled_back_from: Option<RolledBackFrom>,
    pub created_at: String,
    pub last_trade_date: Option<Date>,
    /// The version records a limit check of its own inputs with the current rule book.
    pub limit_check_current: bool,
    pub tables: Vec<TableStatus>,
    /// Every other manifest key, such as source and limit_check.
    pub meta: IndexMap<String, JsonValue>,
    /// The data root's folder, absolute (round 3: the data page's 存储位置).
    pub home: String,
    /// The stocks the version holds bars for, in layers by first day, and the strategy scopes they cover (S2.11).
    pub scope: ScopeStatus,
    /// The stocks whose data is not all there, which each update asks for again; left out when it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub missing: Option<Missing>,
    /// The stocks of which BaoStock does not have some days either, as data_fill found: no update asks for them; left
    /// out when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub absent: Option<Missing>,
}

/// A kept version whose record does not read (the App's own model).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct UnreadableDataVersion {
    pub id: i64,
    /// What it means, in one Chinese sentence for the user.
    pub hint: String,
}

/// One version the store keeps.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(rename = "wequant__service__status__VersionInfo", title = "VersionInfo")]
pub struct StatusVersionInfo {
    /// The number requests take as data_version.
    pub id: i64,
    /// The display name, YYYYMMDD.N: the version's last trade date, then which version of that day; written when the
    /// version was made and never changed (legacy versions: the day and their own number).
    pub name: String,
    /// Why it was made, in Chinese, e.g. 每日更新.
    pub reason: String,
    /// The reason's code (labels.version_reasons) and its params.
    pub reason_code: String,
    pub reason_params: IndexMap<String, Option<Param>>,
    pub last_trade_date: Option<Date>,
    pub created_at: String,
    /// Kept by every cleanup.
    pub pinned: bool,
}

/// One table of the version.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct TableStatus {
    pub name: String,
    pub files: i64,
    pub rows: i64,
}
