//! The request and result types of data_own_check and data_own_import: the user's own daily bars, in CSV files.

#![allow(clippy::doc_markdown)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::types::Date;

/// The user's CSV files: some files, or a folder, whose CSV files are read and whose subfolders are not. A file with a
/// column name, list_date or delist_date and no prices is the list of stocks; every other one has daily bars.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct OwnRequest {
    #[schemars(length(min = 1))]
    pub paths: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum OwnFileKind {
    /// Daily bars.
    Bars,
    /// The list of stocks: names, listing and delisting dates.
    Securities,
    /// Not a CSV file: not read.
    Other,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct OwnFile {
    /// Without its folder.
    pub name: String,
    pub kind: OwnFileKind,
    /// Without the header; 0 for a file not read.
    pub rows: i64,
}

/// labels.own_rules has the words for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum OwnRule {
    /// A file lacks a required column: nothing can be imported.
    MissingColumns,
    /// The code, the date or a number does not read, or a price is not above zero.
    Unreadable,
    /// The code is no A-share's: an index, a fund, a B-share.
    NotAStock,
    /// An earlier row has the same code and date.
    Duplicate,
    /// The four prices contradict each other.
    PriceOrder,
    /// A price has more than two decimals: it may be an adjusted one.
    PriceDecimals,
    /// Amount / volume is not between low and high: another unit, or adjusted prices.
    AveragePrice,
    /// The factor is empty where other rows of the stock have one: the one before counts.
    FactorGap,
}

/// A rule that some rows break.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct OwnProblem {
    pub rule: OwnRule,
    /// Whether these rows are imported all the same, as they are.
    pub kept: bool,
    /// How many rows break it (missing_columns: columns, of all files).
    pub rows: i64,
    /// The first five.
    pub examples: Vec<OwnExample>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct OwnExample {
    pub file: String,
    /// As an editor counts the file's lines, the header the first; null for missing_columns.
    pub line: Option<i64>,
    /// The part of the row that breaks the rule, as the file has it ("close=abc"); missing_columns: the column.
    pub text: String,
}

/// What the files lack or the import does another way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum OwnCaveatKind {
    /// No factor, of every stock or of some.
    Factor,
    /// No ST flag.
    St,
    /// No turnover rate, of every stock or of some.
    Turn,
    /// No name, of every stock or of some.
    Name,
    /// No listing date, of every stock or of some.
    ListDate,
    /// No index members: always.
    Members,
    /// No index bars: always.
    IndexBars,
    /// Beijing stocks: BaoStock has none of them.
    Beijing,
    /// Stocks listed later do not come by themselves.
    NewStocks,
    /// Days without a row between a stock's first bar and its last one: taken for suspended.
    MissingRows,
    /// The longest time no stock has a row in, longer than any holiday.
    Gap,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct OwnCaveat {
    pub what: OwnCaveatKind,
    /// What does not work because of it, or works differently, for the user.
    pub text: String,
}

/// What the files hold, which rows break which rule, and what will be different with this data. Nothing is written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct OwnCheck {
    /// Whether the files can be imported.
    pub ok: bool,
    /// Why not, and what to do, for the user; null when ok.
    pub reason: Option<String>,
    pub files: Vec<OwnFile>,
    /// The rows of daily bars, those not imported among them.
    pub rows: i64,
    /// The rows of a day without trading (tradestatus 0, or no volume): they give no bar.
    pub suspended: i64,
    pub codes: i64,
    pub days: i64,
    pub first: Option<Date>,
    pub last: Option<Date>,
    /// The optional columns found: preclose, factor, st, tradestatus, turn, name, list_date, delist_date.
    pub optional: Vec<String>,
    pub problems: Vec<OwnProblem>,
    pub caveats: Vec<OwnCaveat>,
}

/// The version made from the user's files.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct OwnImported {
    pub version: i64,
    pub version_name: String,
    pub days: i64,
    pub codes: i64,
    pub first: Date,
    pub last: Date,
    /// data_issues rows: rows not imported and bars flagged.
    pub issues: i64,
    /// As data_own_check has them.
    pub problems: Vec<OwnProblem>,
    pub caveats: Vec<OwnCaveat>,
}
