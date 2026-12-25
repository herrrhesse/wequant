//! The request and result types of wequant/service/pools.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// How a strategy's copied list differs from its stock pool now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct PoolDrift {
    pub pool_id: String,
    /// The pool's name now; null: the pool was deleted.
    pub pool_name: Option<String>,
    /// On the pool now, not on the strategy's list.
    pub added: Vec<String>,
    /// On the strategy's list, no longer on the pool.
    pub removed: Vec<String>,
}

/// Every stock pool.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct PoolsListRequest {}

/// The stock pools, oldest first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct PoolList {
    pub rows: Vec<PoolRow>,
    /// Files of the pools folder the App cannot open as a pool, by name; left out when there is none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(extend("x-optional" = true))]
    pub unreadable: Vec<UnreadablePool>,
}

/// A stock pool's file the App cannot open (the App's own model).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct UnreadablePool {
    /// Its name in the pools folder, such as p-0123abcd.json.
    pub file: String,
    /// bad_file: it is damaged; saved_by_newer: it is sound, and reads once WeQuant is updated; bad_name: WeQuant gives
    /// no pool such a file name; no_access and file_in_use: the system does not let it be read now.
    pub code: String,
    /// Why, in one Chinese sentence for the user.
    pub hint: String,
}

/// One stock pool in the list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct PoolRow {
    pub id: String,
    pub name: String,
    /// Stocks on it.
    pub count: i64,
    pub created_at: String,
    pub modified_at: String,
}

/// One stock pool.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct PoolRequest {
    #[schemars(length(min = 1))]
    pub id: String,
}

/// A stock pool with its stocks, in the user's order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct PoolOut {
    pub id: String,
    pub name: String,
    pub stocks: Vec<PoolStock>,
    /// ISO 8601 with offset.
    pub created_at: String,
    pub modified_at: String,
    /// Codes the data (the version in use) has no stock for; empty without data.
    pub missing: Vec<String>,
}

/// A stock of a pool or a parsed list, with its name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct PoolStock {
    pub code: String,
    /// As the data has it now; null: the data has no name (or no such stock).
    pub name: Option<String>,
}

/// A new stock pool, or a pool renamed and refilled.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct PoolSaveRequest {
    /// null: a new pool with a generated id.
    #[serde(default)]
    #[schemars(length(min = 1))]
    pub id: Option<String>,
    #[schemars(length(min = 1))]
    pub name: String,
    /// Codes such as 600000.SH, in the order to keep.
    #[serde(default)]
    #[schemars(extend("x-check" = "distinct"))]
    pub codes: Vec<Code>,
}

/// A pasted list, or the text of an uploaded CSV or TXT file (first column codes, second names).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ParseRequest {
    /// Items split at line breaks, commas, spaces, tabs and semicolons: codes such as 600519, 600519.SH, sh600519,
    /// sh.600519 or SH600519, or stocks' current names.
    pub text: String,
}

/// Every item accounted for: the stocks found, the items that named none, the repeats.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ParsedStocks {
    /// In the order first named, each once.
    pub stocks: Vec<PoolStock>,
    pub unparsed: Vec<UnparsedItem>,
    /// Items naming a stock already found, kept once.
    pub duplicates: Vec<String>,
}

/// An item that names no one stock.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct UnparsedItem {
    pub item: String,
    /// labels.parse_reasons: not_found, ambiguous, beijing, not_a_stock or header.
    pub reason: ParseReason,
    /// The stocks an ambiguous item could mean; empty otherwise.
    pub candidates: Vec<PoolStock>,
}

/// An index's members on the data's last day with members, as a list to start a pool from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct IndexPoolRequest {
    /// Store version to read (default: the current one).
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub data_version: Option<i64>,
    pub index: OfferedIndex,
}

/// An index's members on one day.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct IndexPool {
    pub index: String,
    /// The members' day: the version's last trading day, or the last day it has members for.
    pub date: Date,
    pub data_version: i64,
    pub data_version_name: String,
    pub stocks: Vec<PoolStock>,
}

/// A stock pool as a CSV file: a header row, then code and name per row.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct PoolCsv {
    pub file_name: String,
    /// UTF-8 text with a byte order mark, so that spreadsheet programs read the names.
    pub csv: String,
}

/// A new stock pool from a CSV or TXT file's text, read as parse reads it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct PoolImportRequest {
    #[schemars(length(min = 1))]
    pub name: String,
    pub text: String,
}

/// The pool made, and the items that named no stock or repeated one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct PoolImported {
    pub pool: PoolOut,
    pub unparsed: Vec<UnparsedItem>,
    pub duplicates: Vec<String>,
}
