//! The grid fields and the table files of a version, as docs/app-format.md lists them.

use crate::dtype::{DType, Fill};

/// i32 cells without a value (no bar, no preclose, no limit): i32::MIN.
pub const NA_I32: i32 = i32::MIN;
/// i64 cells without a value (no bar): i64::MIN.
pub const NA_I64: i64 = i64::MIN;

/// Prices are stored in 厘 (0.001 yuan; index points × 1000).
pub const PRICE_SCALE: f64 = 1000.0;

/// Day status (wequant.panel.status).
pub const NOT_LISTED: i8 = 0;
pub const TRADED: i8 = 1;
pub const SUSPENDED: i8 = 2;
pub const MISSING: i8 = 3;

/// preclose_source: where a bar's preclose came from. A source value (BaoStock's or the user's own data) always replaces a
/// derived one and is never replaced by one; checks of the preclose read source values only.
pub const PRECLOSE_SOURCED: i8 = 0;
/// Derived: the previous bar's close (no adjustment event since it).
pub const PRECLOSE_FROM_CLOSE: i8 = 1;
/// Derived: the previous bar's close divided by the factor step since it, rounded half-up to the fen.
pub const PRECLOSE_FROM_FACTOR: i8 = 2;
/// Derived: the previous bar's close on a day with an adjustment event but no factor data for it.
pub const PRECLOSE_FACTOR_MISSING: i8 = 3;
/// No preclose (no bar, or no previous close): the fill.
pub const PRECLOSE_NONE: i8 = -1;

/// limit_state: no bar, a band applies, a rule sets no limit, no rule / no preclose / voided (wequant.rules.limits).
pub const NO_BAR: i8 = 0;
pub const LIMITED: i8 = 1;
pub const FREE: i8 = 2;
pub const UNKNOWN: i8 = 3;

/// The values a field's cells may hold besides its fill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Values {
    /// Greater than zero.
    Positive,
    /// Zero or more (and finite for f64).
    NonNegative,
    /// One of these.
    OneOf(&'static [i64]),
}

/// A grid field: its name (the folder under grid/), type, what a cell without data reads as, and its values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldSpec {
    pub name: &'static str,
    pub dtype: DType,
    pub fill: Fill,
    pub values: Values,
    /// Computed when the version is committed from several tables and the trading rules, not copied from a source.
    pub derived: bool,
    pub doc: &'static str,
}

const fn field(name: &'static str, dtype: DType, fill: Fill, values: Values, doc: &'static str) -> FieldSpec {
    FieldSpec {
        name,
        dtype,
        fill,
        values,
        derived: false,
        doc,
    }
}

const fn derived(name: &'static str, dtype: DType, fill: Fill, values: Values, doc: &'static str) -> FieldSpec {
    FieldSpec {
        name,
        dtype,
        fill,
        values,
        derived: true,
        doc,
    }
}

const PRICE: Values = Values::Positive;
const NA32: Fill = Fill::Int(NA_I32 as i64);
const TRI: Values = Values::OneOf(&[-1, 0, 1]);

/// Every grid field of a version, in the order the format document lists them.
pub const FIELDS: [FieldSpec; 17] = [
    field("open", DType::I32, NA32, PRICE, "厘; NA without a bar"),
    field("high", DType::I32, NA32, PRICE, "厘; NA without a bar"),
    field("low", DType::I32, NA32, PRICE, "厘; NA without a bar"),
    field("close", DType::I32, NA32, PRICE, "厘; NA without a bar"),
    field(
        "preclose",
        DType::I32,
        NA32,
        PRICE,
        "厘; NA without a bar or without a previous close",
    ),
    field(
        "preclose_source",
        DType::I8,
        Fill::Int(PRECLOSE_NONE as i64),
        Values::OneOf(&[0, 1, 2, 3]),
        "0 source value, 1 previous close, 2 previous close over the factor step, 3 previous close (event without \
         factor data); -1 without a preclose",
    ),
    field(
        "volume",
        DType::I64,
        Fill::Int(NA_I64),
        Values::NonNegative,
        "shares; NA without a bar",
    ),
    field(
        "amount",
        DType::F64,
        Fill::Nan,
        Values::NonNegative,
        "yuan; NaN without a bar or unknown, never 0",
    ),
    field(
        "turn",
        DType::F64,
        Fill::Nan,
        Values::NonNegative,
        "percent of tradable shares; NaN unknown",
    ),
    field(
        "tradestatus",
        DType::I8,
        Fill::Int(-1),
        TRI,
        "daily_status: 1 traded, 0 suspended, -1 no row",
    ),
    field(
        "st",
        DType::I8,
        Fill::Int(-1),
        TRI,
        "daily_status: 1 ST, 0 not, -1 no row",
    ),
    derived(
        "status",
        DType::I8,
        Fill::Int(0),
        Values::OneOf(&[0, 1, 2, 3]),
        "0 not listed, 1 traded, 2 suspended, 3 missing",
    ),
    derived(
        "list_days",
        DType::I16,
        Fill::Int(0),
        Values::NonNegative,
        "trading days since listing, that day 1",
    ),
    derived(
        "delisting",
        DType::I16,
        Fill::Int(0),
        Values::NonNegative,
        "day of the delisting period, 0 outside",
    ),
    derived(
        "limit_state",
        DType::I8,
        Fill::Int(0),
        Values::OneOf(&[0, 1, 2, 3]),
        "0 no bar, 1 limited, 2 free, 3 unknown",
    ),
    derived("limit_up", DType::I32, NA32, PRICE, "厘; NA unless limit_state is 1"),
    derived("limit_down", DType::I32, NA32, PRICE, "厘; NA unless limit_state is 1"),
];

pub fn spec(name: &str) -> Option<&'static FieldSpec> {
    FIELDS.iter().find(|f| f.name == name)
}

/// A table file of a version: its role (the key in the version's files) and its columns in order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TableSpec {
    pub role: &'static str,
    pub columns: &'static [(&'static str, DType)],
}

pub const CALENDAR: TableSpec = TableSpec {
    role: "axis/calendar",
    columns: &[("date", DType::I32)],
};
pub const CODES: TableSpec = TableSpec {
    role: "axis/codes",
    columns: &[("code", DType::S16)],
};
pub const FACTORS: TableSpec = TableSpec {
    role: "meta/factors",
    columns: &[("col", DType::U32), ("ex_date", DType::I32), ("factor", DType::F64)],
};
pub const MEMBERS: TableSpec = TableSpec {
    role: "meta/members",
    columns: &[
        ("index", DType::S16),
        ("code", DType::S16),
        ("start", DType::I32),
        ("end", DType::I32),
    ],
};
pub const INDEX_BARS: TableSpec = TableSpec {
    role: "meta/index_bars",
    columns: &[
        ("code", DType::S16),
        ("date", DType::I32),
        ("open", DType::I32),
        ("high", DType::I32),
        ("low", DType::I32),
        ("close", DType::I32),
        ("volume", DType::I64),
        ("amount", DType::F64),
    ],
};
pub const TABLES: [TableSpec; 5] = [CALENDAR, CODES, FACTORS, MEMBERS, INDEX_BARS];

/// The JSON files of a version.
pub const SECURITIES: &str = "meta/securities";
pub const ISSUES: &str = "issues";

pub fn table_spec(role: &str) -> Option<&'static TableSpec> {
    TABLES.iter().find(|t| t.role == role)
}

/// The path a file of this role and content has: <role>.<sha256>.<ext>, issues/<sha256>.jsonl.
pub fn file_path(role: &str, sha256: &str) -> String {
    match role {
        ISSUES => format!("issues/{sha256}.jsonl"),
        SECURITIES => format!("{role}.{sha256}.json"),
        _ => format!("{role}.{sha256}.bin"),
    }
}

/// grid/<field>/<year>.<sha256>.bin
pub fn block_path(field: &str, year: i32, sha256: &str) -> String {
    format!("grid/{field}/{year}.{sha256}.bin")
}
