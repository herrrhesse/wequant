//! Reading a pasted list or an uploaded CSV or TXT file of stocks (wequant/pools/parse.py): each item is a code in a
//! common form or a stock's current name, resolved against the data's stocks; one that names no stock says why.

use std::collections::{BTreeMap, HashSet};

use wq_rules::codes::{SecurityType, security_type};
use wq_store::pyunicode::is_space;

use crate::models::ParseReason;

/// code -> name of the stocks a list is read against.
pub type Stocks = BTreeMap<String, Option<String>>;

const HEADERS: [&str; 11] = [
    "代码",
    "名称",
    "股票代码",
    "股票名称",
    "证券代码",
    "证券简称",
    "证券名称",
    "简称",
    "code",
    "name",
    "symbol",
];

/// An item that names no one stock, and the stocks it could mean when ambiguous.
#[derive(Clone, Debug, PartialEq)]
pub struct Unparsed {
    pub item: String,
    pub reason: ParseReason,
    pub candidates: Vec<String>,
}

/// The stocks found, in the order first named; the items that named none; the items naming one already found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parsed {
    pub codes: Vec<String>,
    pub unparsed: Vec<Unparsed>,
    pub duplicates: Vec<String>,
}

/// The items of text, split at white space and separators, byte order marks left out.
pub fn parse(text: &str, stocks: &Stocks) -> Parsed {
    let mut names: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (code, name) in stocks {
        if let Some(name) = name {
            names.entry(name).or_default().push(code); // in the codes' order
        }
    }
    let (mut parsed, mut found) = (Parsed::default(), HashSet::new());
    let text = text.replace('\u{feff}', "");
    for item in text.split(is_separator).filter(|item| !item.is_empty()) {
        match resolve(item, stocks, &names) {
            Ok(code) if found.insert(code.clone()) => parsed.codes.push(code),
            Ok(_) => parsed.duplicates.push(item.to_string()),
            Err((reason, candidates)) => parsed.unparsed.push(Unparsed {
                item: item.to_string(),
                reason,
                candidates,
            }),
        }
    }
    parsed
}

fn is_separator(c: char) -> bool {
    is_space(c) || matches!(c, ',' | '，' | ';' | '；' | '、' | '|')
}

type Resolved = Result<String, (ParseReason, Vec<String>)>;

fn resolve(item: &str, stocks: &Stocks, names: &BTreeMap<&str, Vec<&str>>) -> Resolved {
    if HEADERS.contains(&item.to_lowercase().as_str()) {
        return Err((ParseReason::Header, Vec::new()));
    }
    if let Some((digits, exchanges)) = code_shaped(item) {
        return resolve_code(digits, &exchanges, stocks);
    }
    match names.get(item).map(Vec::as_slice) {
        None => Err((ParseReason::NotFound, Vec::new())),
        Some([code]) => Ok(code.to_string()),
        Some(codes) => {
            let codes = codes.iter().map(ToString::to_string).collect();
            Err((ParseReason::Ambiguous, codes))
        }
    }
}

/// The six digits and the exchanges, each once, of 600519, sh600519, sh.600519 or 600519.SH in any case.
fn code_shaped(item: &str) -> Option<(&str, Vec<&'static str>)> {
    let (prefix, rest) = match exchange(item) {
        Some((prefix, rest)) => (Some(prefix), rest.strip_prefix('.').unwrap_or(rest)),
        None => (None, item),
    };
    let digits = rest.get(..6).filter(|d| d.bytes().all(|b| b.is_ascii_digit()))?;
    let suffix = match &rest[6..] {
        "" => None,
        rest => match exchange(rest.strip_prefix('.')?)? {
            (suffix, "") => Some(suffix),
            _ => return None,
        },
    };
    let mut exchanges: Vec<&str> = prefix.into_iter().chain(suffix).collect();
    exchanges.dedup();
    Some((digits, exchanges))
}

/// The exchange text starts with, and what follows it. Python's re.IGNORECASE takes ſ (U+017F) for an s, and its
/// upper() makes it an S.
fn exchange(text: &str) -> Option<(&'static str, &str)> {
    let mut chars = text.chars();
    let mut letter = || {
        chars
            .next()
            .map(|c| if c == 'ſ' { 'S' } else { c.to_ascii_uppercase() })
    };
    let found = match (letter()?, letter()?) {
        ('S', 'H') => "SH",
        ('S', 'Z') => "SZ",
        ('B', 'J') => "BJ",
        _ => return None,
    };
    Some((found, chars.as_str()))
}

/// A code-shaped item: its exchange as written, else whichever of SH and SZ the data has.
fn resolve_code(digits: &str, exchanges: &[&str], stocks: &Stocks) -> Resolved {
    let asked = if exchanges.is_empty() { &["SH", "SZ"] } else { exchanges };
    let candidates: Vec<String> = asked.iter().map(|exchange| format!("{digits}.{exchange}")).collect();
    let mut known: Vec<String> = candidates.iter().filter(|c| stocks.contains_key(*c)).cloned().collect();
    if known.len() == 1 && exchanges.len() < 2 {
        return Ok(known.remove(0));
    }
    if known.len() > 1 {
        return Err((ParseReason::Ambiguous, known));
    }
    let of_beijing = exchanges.is_empty() && (digits.starts_with(['4', '8']) || digits.starts_with("92"));
    if exchanges.contains(&"BJ") || of_beijing {
        return Err((ParseReason::Beijing, Vec::new()));
    }
    let kinds: Vec<SecurityType> = candidates.iter().filter_map(|code| security_type(code)).collect();
    let is_stock = |kind: &SecurityType| matches!(kind, SecurityType::Stock(_));
    if !kinds.is_empty() && !kinds.iter().any(is_stock) {
        return Err((ParseReason::NotAStock, Vec::new()));
    }
    Err((ParseReason::NotFound, Vec::new()))
}
