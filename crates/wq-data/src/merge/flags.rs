//! The data_issues rows only the App's merge writes: a row or a stock it skips, and a bar it keeps but flags where the
//! Python merge stops for a decision. The same table as tools/app_merge/flags.py; the merge fixtures carry that one
//! as flags.json and a test holds the two equal.

/// (kind, table, action) of every row the App's merge adds to data_issues.
pub const KINDS: [(&str, &str, &str); 24] = [
    ("code_malformed", "bars", "row_dropped"),
    ("duplicate_row", "bars", "duplicate_dropped"),
    ("duplicate_row", "bars", "row_dropped"),
    ("status_malformed", "daily_status", "status_dropped"),
    ("row_malformed", "bars", "row_dropped"),
    ("price_missing", "bars", "row_dropped"),
    ("price_order", "bars", "flagged"),
    ("turn_malformed", "bars", "value_dropped"),
    ("preclose_odd", "bars", "flagged"),
    ("stale_volume", "bars", "flagged"),
    ("amount_carried", "bars", "flagged"),
    ("average_price", "bars", "flagged"),
    ("factor_unusable", "adj_factor", "stored_kept"),
    ("basic_malformed", "securities", "stored_kept"),
    ("index_row_malformed", "index_bars", "row_dropped"),
    ("invalid_member_code", "index_members", "span_dropped"),
    ("members_unusable", "index_members", "spans_kept"),
    ("member_count_off", "index_members", "flagged"),
    ("price_differs", "bars", "flagged"),
    ("volume_differs", "bars", "flagged"),
    ("amount_differs", "bars", "flagged"),
    ("source_differs", "bars", "flagged"),
    ("outside_span", "bars", "row_dropped"),
    ("bar_added", "bars", "row_added"),
];

/// A check that skips or flags, with the raw fields its detail quotes beside the check's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Check {
    pub kind: &'static str,
    pub name: &'static str,
    pub fields: &'static [&'static str],
}

const fn check(kind: &'static str, name: &'static str, fields: &'static [&'static str]) -> Check {
    Check { kind, name, fields }
}

pub const CODE: Check = check("code_malformed", "code", &[]);
pub const STOCK: Check = check("code_malformed", "stock", &[]);
pub const UNIQUE: Check = check("duplicate_row", "unique", &[]);
pub const STATUS: Check = check("status_malformed", "status", &["tradestatus", "isST"]);
pub const ROW_DATE: Check = check("row_malformed", "date", &["date"]);
pub const ROW_CODE: Check = check("row_malformed", "code", &["code"]);
pub const VOLUME: Check = check("row_malformed", "volume", &["volume"]);
pub const PRICE: Check = check("row_malformed", "price", &["open", "high", "low", "close"]);
pub const PRECLOSE: Check = check("row_malformed", "preclose", &["preclose"]);
pub const AMOUNT: Check = check("row_malformed", "amount", &["amount"]);
pub const PRICE_MISSING: Check = check(
    "price_missing",
    "price_missing",
    &["open", "high", "low", "close", "amount"],
);
pub const PRICE_ORDER: Check = check("price_order", "price_order", &["open", "high", "low", "close"]);
pub const TURN: Check = check("turn_malformed", "turn", &["turn"]);
pub const FACTOR_BEIJING: Check = check("factor_unusable", "beijing", &[]);
pub const FACTOR_MISSING: Check = check("factor_unusable", "missing", &[]);
pub const FACTOR_CODE: Check = check("factor_unusable", "code", &["code"]);
pub const FACTOR_EX_DATE: Check = check("factor_unusable", "ex_date", &["dividOperateDate"]);
pub const FACTOR_VALUE: Check = check("factor_unusable", "factor", &["dividOperateDate", "backAdjustFactor"]);
pub const FACTOR_CLASH: Check = check("factor_unusable", "clash", &["dividOperateDate"]);
pub const BASIC_DATE: Check = check("basic_malformed", "date", &["ipoDate", "outDate"]);
pub const BASIC_UNIQUE: Check = check("basic_malformed", "unique", &[]);
pub const INDEX_DATE: Check = check("index_row_malformed", "date", &["date"]);
pub const INDEX_CODE: Check = check("index_row_malformed", "code", &["code"]);
pub const INDEX_UNIQUE: Check = check("index_row_malformed", "unique", &[]);
pub const INDEX_NUMBER: Check = check(
    "index_row_malformed",
    "number",
    &["open", "high", "low", "close", "volume", "amount"],
);
pub const MEMBER_CODE: Check = check("invalid_member_code", "code", &["code"]);
pub const MEMBERS_DATE: Check = check("members_unusable", "date", &["updateDate", "last", "kept"]);
pub const MEMBERS_EMPTY: Check = check("members_unusable", "empty", &["last", "kept"]);
pub const MEMBER_COUNT: Check = check("member_count_off", "count", &["members", "nominal"]);

/// Every check, in the order flags.json lists them.
pub const CHECKS: [Check; 29] = [
    CODE,
    STOCK,
    UNIQUE,
    STATUS,
    ROW_DATE,
    ROW_CODE,
    VOLUME,
    PRICE,
    PRECLOSE,
    AMOUNT,
    PRICE_MISSING,
    PRICE_ORDER,
    TURN,
    FACTOR_BEIJING,
    FACTOR_MISSING,
    FACTOR_CODE,
    FACTOR_EX_DATE,
    FACTOR_VALUE,
    FACTOR_CLASH,
    BASIC_DATE,
    BASIC_UNIQUE,
    INDEX_DATE,
    INDEX_CODE,
    INDEX_UNIQUE,
    INDEX_NUMBER,
    MEMBER_CODE,
    MEMBERS_DATE,
    MEMBERS_EMPTY,
    MEMBER_COUNT,
];

/// The table and action a kind's rows carry; the first entry for a kind with two actions.
pub fn table_of(kind: &str) -> &'static str {
    KINDS
        .iter()
        .find(|k| k.0 == kind)
        .map(|k| k.1)
        .expect("a kind of the flag table")
}

/// The Python merge's conflicts the App flags instead, with the parsed values their detail holds.
pub const CONFLICTS: [(&str, &[&str]); 4] = [
    ("preclose_odd", &["preclose"]),
    ("stale_volume", &["volume", "amount"]),
    ("amount_carried", &["volume", "amount"]),
    ("average_price", &["low", "high", "volume", "amount"]),
];
