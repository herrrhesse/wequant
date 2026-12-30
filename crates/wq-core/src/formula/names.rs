//! The names a formula can use (wequant/formula/names.py): TDX's price and volume aliases, wequant's other fields, the
//! functions mapped onto the expression operators, and the TDX names it refuses with the reason (S4.1).

use crate::expr::vocab::{DESCRIPTIVE, OPERATORS};
use crate::expr::{Expr, Input};

/// Shares in a lot: TDX's VOL counts lots.
pub const LOT: f64 = 100.0;

/// What a text name reads: a field, or volume in lots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reads {
    Field(&'static str),
    Lots,
}

impl Reads {
    pub fn field(self) -> Option<&'static str> {
        match self {
            Reads::Field(name) => Some(name),
            Reads::Lots => None,
        }
    }

    /// The tree it reads: the field, or DIV(volume, LOT).
    pub fn expr(self) -> Expr {
        match self {
            Reads::Field(name) => Expr::field(name).expect("a formula name reads a field"),
            Reads::Lots => {
                let volume = Expr::field("volume").expect("volume is a field");
                Expr::op("DIV", vec![Input::Expr(volume), Input::from(LOT)]).expect("VOL is a tree")
            }
        }
    }
}

/// Every name a formula reads a field by, in names.py's order: C/O/H/L/PRECLOSE back-adjusted, RAW_ the unadjusted, VOL
/// in lots, AMOUNT in yuan, RAW_VOLUME in shares, HSL the turnover rate in percent (TDX has no name for it: formulas
/// there work out an HSL of their own), every other field by its own name, then the short names.
pub const FIELD_NAMES: &[(&str, Reads)] = &[
    ("OPEN", Reads::Field("adj_open")),
    ("HIGH", Reads::Field("adj_high")),
    ("LOW", Reads::Field("adj_low")),
    ("CLOSE", Reads::Field("adj_close")),
    ("PRECLOSE", Reads::Field("adj_preclose")),
    ("RAW_OPEN", Reads::Field("open")),
    ("RAW_HIGH", Reads::Field("high")),
    ("RAW_LOW", Reads::Field("low")),
    ("RAW_CLOSE", Reads::Field("close")),
    ("RAW_PRECLOSE", Reads::Field("preclose")),
    ("VOL", Reads::Lots),
    ("RAW_VOLUME", Reads::Field("volume")),
    ("AMOUNT", Reads::Field("amount")),
    ("HSL", Reads::Field("turn")),
    ("ADJ_OPEN", Reads::Field("adj_open")),
    ("ADJ_HIGH", Reads::Field("adj_high")),
    ("ADJ_LOW", Reads::Field("adj_low")),
    ("ADJ_CLOSE", Reads::Field("adj_close")),
    ("ADJ_PRECLOSE", Reads::Field("adj_preclose")),
    ("FACTOR", Reads::Field("factor")),
    ("LIMIT_UP_PRICE", Reads::Field("limit_up_price")),
    ("LIMIT_DOWN_PRICE", Reads::Field("limit_down_price")),
    ("LIMIT_UP", Reads::Field("limit_up")),
    ("LIMIT_DOWN", Reads::Field("limit_down")),
    ("LIMIT_LOCKED", Reads::Field("limit_locked")),
    ("LIMIT_KNOWN", Reads::Field("limit_known")),
    ("ST", Reads::Field("st")),
    ("ST_KNOWN", Reads::Field("st_known")),
    ("LIST_DAYS", Reads::Field("list_days")),
    ("DELISTING", Reads::Field("delisting")),
    ("O", Reads::Field("adj_open")),
    ("H", Reads::Field("adj_high")),
    ("L", Reads::Field("adj_low")),
    ("C", Reads::Field("adj_close")),
    ("V", Reads::Lots),
    ("VOLUME", Reads::Lots),
    ("AMO", Reads::Field("amount")),
];

/// The field a text name reads, if it is one.
pub fn field_name(name: &str) -> Option<Reads> {
    FIELD_NAMES.iter().find(|(n, _)| *n == name).map(|&(_, reads)| reads)
}

/// The descriptive field a refused text name stands for: reading it says why it is refused.
pub fn refused_field(name: &str) -> Option<&'static str> {
    let mut refused = DESCRIPTIVE.iter().copied();
    refused.find(|field| field.to_uppercase() == name)
}

/// The operators written as operators in text, not called.
pub const INTERNAL: &[&str] = &["ADD", "SUB", "MUL", "DIV", "GT", "GE", "LT", "LE", "EQ", "AND", "OR"];

/// alias -> function.
pub const ALIASES: &[(&str, &str)] = &[("EXPMA", "EMA"), ("IFF", "IF")];

/// The operator a function name calls: the operators not written as operators, and the aliases.
pub fn function(name: &str) -> Option<&'static str> {
    let own = OPERATORS
        .iter()
        .map(|&(op, _, _)| (op, op))
        .filter(|(op, _)| !INTERNAL.contains(op));
    own.chain(ALIASES.iter().copied())
        .find(|(n, _)| *n == name)
        .map(|(_, op)| op)
}

/// name -> the family it reads, as in MEMBER('000300.SH').
pub const FAMILY_FUNCTIONS: &[(&str, &str)] = &[("MEMBER", "member"), ("BOARD", "board"), ("EXCHANGE", "exchange")];

/// name -> the period of the bars its argument is computed on.
pub const PERIOD_FUNCTIONS: &[(&str, &str)] = &[("WEEK", "week"), ("MONTH", "month")];

/// The future functions TDX lists: wequant.expr's and DHIGH, DOPEN, DLOW, DCLOSE, DVOL, ZIGA (a set: sorted).
pub const FUTURE_NAMES: &[&str] = &[
    "BACKSET",
    "BARSNEXT",
    "CONST",
    "CURRBARSCOUNT",
    "DCLOSE",
    "DHIGH",
    "DLOW",
    "DOPEN",
    "DRAWLINE",
    "DVOL",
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
    "ZIGA",
];

/// TDX functions whose data the store does not have -> what is missing (wq-service's hints say it in Chinese).
pub const NO_DATA: &[(&str, &str)] = &[
    ("FINANCE", "financial statements"),
    ("FINVALUE", "financial statements"),
    ("FINONE", "financial statements"),
    ("GPJYVALUE", "financial statements"),
    ("GPJYONE", "financial statements"),
    ("DYNAINFO", "real-time quotes"),
    ("CAPITAL", "share capital"),
    ("TOTALCAPITAL", "share capital"),
    ("INDEXC", "market index bars"),
    ("INDEXO", "market index bars"),
    ("INDEXH", "market index bars"),
    ("INDEXL", "market index bars"),
    ("INDEXV", "market index bars"),
    ("INDEXA", "market index bars"),
    ("INDEXADV", "market index bars"),
    ("INDEXDEC", "market index bars"),
    ("ADVANCE", "advancing and declining counts"),
    ("DECLINE", "advancing and declining counts"),
    ("BUYVOL", "tick trades"),
    ("SELLVOL", "tick trades"),
    ("ISBUYORDER", "tick trades"),
    ("WINNER", "chip distribution"),
    ("LWINNER", "chip distribution"),
    ("PWINNER", "chip distribution"),
    ("COST", "chip distribution"),
    ("COSTEX", "chip distribution"),
    ("PPART", "chip distribution"),
    ("HYZSCODE", "industries and sectors"),
    ("HYBLOCK", "industries and sectors"),
    ("GNBLOCK", "industries and sectors"),
    ("INBLOCK", "industries and sectors"),
    ("BLOCKSETNUM", "industries and sectors"),
    ("DATE", "dates and times"),
    ("TIME", "dates and times"),
    ("YEAR", "dates and times"),
    ("MONTH", "dates and times"),
    ("DAY", "dates and times"),
    ("WEEKDAY", "dates and times"),
    ("HOUR", "dates and times"),
    ("MINUTE", "dates and times"),
    ("PERIOD", "dates and times"),
    ("CODE", "codes and names"),
    ("SETCODE", "codes and names"),
    ("STKNAME", "codes and names"),
    ("STKINDI", "codes and names"),
];

pub const UNSUPPORTED: &[&str] = &[
    "SQRT",
    "POW",
    "EXP",
    "LOG",
    "MOD",
    "INTPART",
    "ROUND",
    "FLOOR",
    "CEILING",
    "SIN",
    "COS",
    "TAN",
    "ASIN",
    "ACOS",
    "ATAN",
    "SIGN",
    "REVERSE",
    "MEMA",
    "DMA",
    "TMA",
    "AMA",
    "TRMA",
    "FORCAST",
    "DEVSQ",
    "VAR",
    "VARP",
    "COVAR",
    "RELATE",
    "BETA",
    "RANGE",
    "LONGCROSS",
    "UPNDAY",
    "DOWNNDAY",
    "NDAY",
    "LAST",
    "TFILTER",
    "FILTER",
    "SAR",
    "SARTURN",
    "HOD",
    "LOD",
    "SUMBARS",
    "BARSSINCE",
    "BARSSINCEN",
    "ISUP",
    "ISDOWN",
    "ISEQUAL",
    "CONST2",
    "ZTPRICE",
    "DTPRICE",
];

pub const DRAWING: &[&str] = &[
    "DRAWTEXT",
    "DRAWTEXT_FIX",
    "DRAWICON",
    "DRAWKLINE",
    "DRAWBAND",
    "DRAWNUMBER",
    "DRAWNUMBER_FIX",
    "DRAWSL",
    "DRAWGBK",
    "STICKLINE",
    "POLYLINE",
    "PLOYLINE",
    "PARTLINE",
    "FILLRGN",
    "BUY",
    "SELL",
    "BUYSHORT",
    "SELLSHORT",
    "TIPS",
    "DRAWNULL",
];

/// TDX indicators: names of formulas, not functions.
pub const INDICATORS: &[&str] = &[
    "MACD", "KDJ", "KD", "RSI", "BOLL", "WR", "CCI", "DMI", "OBV", "ASI", "BIAS", "ROC", "MTM", "PSY", "VR", "ARBR",
    "CR", "TRIX", "DMA", "EMV",
];

/// Every name a formula can use, sorted, for suggestions.
pub fn known() -> Vec<&'static str> {
    let mut names: Vec<&str> = FIELD_NAMES.iter().map(|&(name, _)| name).collect();
    names.extend(
        OPERATORS
            .iter()
            .map(|&(op, _, _)| op)
            .filter(|op| !INTERNAL.contains(op)),
    );
    names.extend(ALIASES.iter().map(|&(alias, _)| alias));
    names.extend(FAMILY_FUNCTIONS.iter().map(|&(name, _)| name));
    names.extend(PERIOD_FUNCTIONS.iter().map(|&(name, _)| name));
    names.extend(["CODES", "NOT", "AND", "OR"]);
    names.sort_unstable();
    names.dedup();
    names
}
