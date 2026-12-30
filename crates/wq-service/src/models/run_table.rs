//! The request and result types of runs_table_export: a run's orders or its daily holdings as a CSV file.

#![allow(clippy::doc_markdown)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{OrderReason, OrderStatus};

/// A table of a run that a CSV file can have: every order, what was held at each day's close, or every trade, those
/// still held last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum RunTable {
    Orders,
    Positions,
    Trades,
}

impl RunTable {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            RunTable::Orders => "orders",
            RunTable::Positions => "positions",
            RunTable::Trades => "trades",
        }
    }
}

/// Write a table of an archived run to a CSV file for a spreadsheet: UTF-8 with a BOM, every number in full.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RunTableRequest {
    #[schemars(length(min = 1))]
    pub id: String,
    pub table: RunTable,
    /// Only the orders of this status; null: all. For table orders alone.
    #[serde(default)]
    pub status: Option<OrderStatus>,
    /// Only the orders with this reason; null: all. For table orders alone.
    #[serde(default)]
    pub reason: Option<OrderReason>,
    /// Where to write it; null: <home>/exports/<id>-<table>.csv.
    #[serde(default)]
    pub path: Option<String>,
}

/// The file written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RunTableWritten {
    pub path: String,
    /// Without the header.
    pub rows: i64,
}
