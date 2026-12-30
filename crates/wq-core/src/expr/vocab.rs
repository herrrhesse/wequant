//! What an expression may name (wequant/expr/vocab.py): panel fields known at day t's close, and the operators of
//! wequant.ops, each with the role of its arguments and the kind of its result.

/// Bumped when an operator, a field or the canonical form changes meaning (not when one is added).
pub const EXPR_VERSION: u32 = 1;

/// What a node computes: a number, or a condition (1.0/0.0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Num,
    Bool,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Num => "num",
            Kind::Bool => "bool",
        }
    }
}

/// An operator's result: a number, a condition, or the kind of its value and series arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Returns {
    Num,
    Bool,
    Same,
}

/// What an argument must be: x a value (a series, a finite number or None), s a series, c a condition, w a weight
/// from 1 to the count before it, Count(m) an integer constant of at least m bars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    X,
    S,
    C,
    W,
    Count(u8),
}

use Kind::{Bool, Num};

/// The panel fields, in vocab.py's order, with their kinds.
pub const FIELDS: &[(&str, Kind)] = &[
    ("open", Num),
    ("high", Num),
    ("low", Num),
    ("close", Num),
    ("preclose", Num),
    ("volume", Num),
    ("amount", Num),
    ("turn", Num),
    ("adj_open", Num),
    ("adj_high", Num),
    ("adj_low", Num),
    ("adj_close", Num),
    ("adj_preclose", Num),
    ("factor", Num),
    ("limit_up_price", Num),
    ("limit_down_price", Num),
    ("limit_up", Bool),
    ("limit_down", Bool),
    ("limit_locked", Bool),
    ("limit_known", Bool),
    ("st", Bool),
    ("st_known", Bool),
    ("list_days", Num),
    ("delisting", Bool),
];

pub const BOARDS: &[&str] = &["main", "chinext", "star", "bse"];
pub const EXCHANGES: &[&str] = &["SH", "SZ", "BJ"];
/// The codes member@ takes: the offered indexes (CSI 300, CSI 500), then the legacy ones.
pub const INDEXES: &[&str] = &["000300.SH", "000905.SH", "000906.SH", "000852.SH", "000985.SH"];

/// The indexes whose members the store keeps under another code (wequant.data.indexes.STORED_AS).
const STORED_AS: &[(&str, &str)] = &[("000300.SH", "399300.SZ")];

/// The code the store keeps an index's members under (wequant.data.indexes.stored_as).
pub fn stored_as(index: &str) -> &str {
    let stored = STORED_AS.iter().find(|(code, _)| *code == index);
    stored.map_or(index, |&(_, code)| code)
}

/// The parameterised fields name@param: their kind and parameters.
pub const FAMILIES: &[(&str, Kind, &[&str])] = &[
    ("board", Bool, BOARDS),
    ("exchange", Bool, EXCHANGES),
    ("member", Bool, INDEXES),
];

/// Day statuses a later bar can change: never readable.
pub const DESCRIPTIVE: &[&str] = &["status", "listed", "suspended", "missing"];

/// TDX functions that read bars after day t (a set: sorted).
pub const FUTURE: &[&str] = &[
    "BACKSET",
    "BARSNEXT",
    "CONST",
    "CURRBARSCOUNT",
    "DRAWLINE",
    "FILTERX",
    "ISLASTBAR",
    "PEAK",
    "PEAKBARS",
    "REFX",
    "REFXV",
    "TOTALBARSCOUNT",
    "TROUGH",
    "TROUGHBARS",
    "XMA",
    "ZIG",
];

/// Operator -> the period of its subtree's bars (S4.8).
pub const PERIODS: &[(&str, &str)] = &[("WEEK", "week"), ("MONTH", "month")];

/// What a period's bars have: prices, volume, amount and turnover rate (a set: sorted).
pub const PERIOD_FIELDS: &[&str] = &[
    "adj_close",
    "adj_high",
    "adj_low",
    "adj_open",
    "adj_preclose",
    "amount",
    "close",
    "high",
    "low",
    "open",
    "preclose",
    "turn",
    "volume",
];

/// The field is one of an index's bars, which are a period's but for the turnover rate.
pub fn of_index_bars(field: &str) -> bool {
    field != "turn" && PERIOD_FIELDS.contains(&field)
}

/// The operators whose value on a day reads their arguments on that day alone.
pub const SAME_DAY: &[&str] = &[
    "GT", "GE", "LT", "LE", "EQ", "AND", "OR", "NOT", "IF", "BETWEEN", "MAX", "MIN", "ABS", "DIV", "LN", "ADD", "SUB",
    "MUL",
];
/// The operators that rank within a day's pool (a set: sorted).
pub const CROSS_SECTIONAL: &[&str] = &["CS_DEMEAN", "CS_PCT", "CS_RANK", "CS_ZSCORE"];

use Role::{C, Count, S, W, X};

/// The operators, in vocab.py's order: the role of each argument and the kind of the result.
pub const OPERATORS: &[(&str, &[Role], Returns)] = &[
    ("REF", &[S, Count(0)], Returns::Same),
    ("MA", &[S, Count(1)], Returns::Num),
    ("EMA", &[S, Count(1)], Returns::Num),
    ("SMA", &[S, Count(1), W], Returns::Num),
    ("WMA", &[S, Count(1)], Returns::Num),
    ("SUM", &[S, Count(0)], Returns::Num),
    ("HHV", &[S, Count(0)], Returns::Num),
    ("LLV", &[S, Count(0)], Returns::Num),
    ("HHVBARS", &[S, Count(0)], Returns::Num),
    ("LLVBARS", &[S, Count(0)], Returns::Num),
    ("STD", &[S, Count(2)], Returns::Num),
    ("STDP", &[S, Count(1)], Returns::Num),
    ("AVEDEV", &[S, Count(1)], Returns::Num),
    ("SLOPE", &[S, Count(2)], Returns::Num),
    ("COUNT", &[C, Count(0)], Returns::Num),
    ("EVERY", &[C, Count(1)], Returns::Bool),
    ("EXIST", &[C, Count(1)], Returns::Bool),
    ("TS_RANK", &[S, Count(1)], Returns::Num),
    ("CORR", &[S, S, Count(2)], Returns::Num),
    ("CROSS", &[S, X], Returns::Bool),
    ("BARSLAST", &[C], Returns::Num),
    ("BARSCOUNT", &[S], Returns::Num),
    ("VALUEWHEN", &[C, S], Returns::Same),
    ("CS_RANK", &[S], Returns::Num),
    ("CS_PCT", &[S], Returns::Num),
    ("CS_ZSCORE", &[S], Returns::Num),
    ("CS_DEMEAN", &[S], Returns::Num),
    ("GT", &[X, X], Returns::Bool),
    ("GE", &[X, X], Returns::Bool),
    ("LT", &[X, X], Returns::Bool),
    ("LE", &[X, X], Returns::Bool),
    ("EQ", &[X, X], Returns::Bool),
    ("AND", &[C, C], Returns::Bool),
    ("OR", &[C, C], Returns::Bool),
    ("NOT", &[C], Returns::Bool),
    ("IF", &[C, X, X], Returns::Same),
    ("BETWEEN", &[X, X, X], Returns::Bool),
    ("MAX", &[X, X], Returns::Num),
    ("MIN", &[X, X], Returns::Num),
    ("ABS", &[X], Returns::Num),
    ("DIV", &[X, X], Returns::Num),
    ("LN", &[X], Returns::Num),
    ("ADD", &[X, X], Returns::Num),
    ("SUB", &[X, X], Returns::Num),
    ("MUL", &[X, X], Returns::Num),
];

/// WEEK's and MONTH's signature: one series, its own kind.
pub const PERIOD_SIGNATURE: (&[Role], Returns) = (&[S], Returns::Same);

/// A field's kind, or None for a name that is not a field.
pub fn field_kind(name: &str) -> Option<Kind> {
    if let Some(&(_, kind)) = FIELDS.iter().find(|(n, _)| *n == name) {
        return Some(kind);
    }
    let (family, param) = name.split_once('@')?;
    FAMILIES
        .iter()
        .find(|(f, _, params)| *f == family && params.contains(&param))
        .map(|&(_, kind, _)| kind)
}

/// Every name an expression can read as a field: the fields, then each family's family@param.
pub fn field_names() -> Vec<String> {
    let fields = FIELDS.iter().map(|(name, _)| (*name).to_string());
    let families = FAMILIES
        .iter()
        .flat_map(|(family, _, params)| params.iter().map(move |p| format!("{family}@{p}")));
    fields.chain(families).collect()
}

/// An operator's own name, roles and result, WEEK's and MONTH's included.
pub fn signature(name: &str) -> Option<(&'static str, &'static [Role], Returns)> {
    if let Some(&(period, _)) = PERIODS.iter().find(|(p, _)| *p == name) {
        return Some((period, PERIOD_SIGNATURE.0, PERIOD_SIGNATURE.1));
    }
    OPERATORS.iter().find(|(n, _, _)| *n == name).copied()
}

/// The period of WEEK or MONTH ("week", "month").
pub fn period_of(op: &str) -> Option<&'static str> {
    PERIODS.iter().find(|(p, _)| *p == op).map(|&(_, period)| period)
}
