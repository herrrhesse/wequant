//! A version's data scope (docs/app-format.md): the stocks it holds bars for, in layers, widest first, each from its
//! own first day. Read as wequant.data.scope reads a manifest's scope key; without one (or with a falsy one), every
//! stock from the first day.

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::date;
use crate::version::VersionDoc;

/// The indexes a data scope may name: CSI 300 and CSI 500, whose members BaoStock lists.
pub const OFFERED: [&str; 2] = ["000300.SH", "000905.SH"];
/// The indexes existing strategies still name: covered only by a layer of every stock.
pub const LEGACY: [&str; 3] = ["000906.SH", "000852.SH", "000985.SH"];

/// A version file's scope key, as Python's manifest writes it: {"layers": [...]}.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DataScope {
    pub layers: Vec<ScopeLayer>,
}

/// The scope key of a version file as Python's layers reads a manifest's: a falsy one (null, false, 0, "", [] or {})
/// is none, every stock.
pub fn read_key<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<DataScope>, D::Error> {
    let found = Value::deserialize(deserializer)?;
    let falsy = match &found {
        Value::Null => true,
        Value::Bool(b) => !b,
        Value::Number(n) => n.as_f64() == Some(0.0),
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
    };
    if falsy {
        return Ok(None);
    }
    DataScope::deserialize(found).map(Some).map_err(D::Error::custom)
}

/// One layer as written: a missing all, indexes or stocks reads as Python's .get default.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScopeLayer {
    #[serde(default)]
    pub all: bool,
    #[serde(default)]
    pub indexes: Vec<String>,
    #[serde(default)]
    pub stocks: Vec<String>,
    pub since: String,
}

/// Every SH/SZ stock, or the members of some offered indexes at any time and a list of stocks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub all: bool,
    /// In OFFERED's order, each once.
    pub indexes: Vec<String>,
    /// Sorted, each once.
    pub stocks: Vec<String>,
}

impl Scope {
    /// The scope, ordered as Python's Scope orders it; Python's ValueError message for one it refuses.
    pub fn new(all: bool, indexes: &[String], stocks: &[String]) -> Result<Scope, String> {
        if all && !(indexes.is_empty() && stocks.is_empty()) {
            return Err("a scope of every stock names no index and no stock".into());
        }
        if !all && indexes.is_empty() && stocks.is_empty() {
            return Err("a scope needs every stock, an index or a stock".into());
        }
        let unknown: Vec<&str> = indexes
            .iter()
            .map(String::as_str)
            .filter(|i| !OFFERED.contains(i))
            .collect();
        if !unknown.is_empty() {
            return Err(format!("not an offered index: {}", unknown.join(", ")));
        }
        let bad: Vec<&str> = stocks.iter().map(String::as_str).filter(|c| !is_code(c)).collect();
        if !bad.is_empty() {
            return Err(format!("not a stock code: {}", bad[..bad.len().min(5)].join(", ")));
        }
        let mut sorted = stocks.to_vec();
        sorted.sort();
        sorted.dedup();
        Ok(Scope {
            all,
            indexes: OFFERED
                .iter()
                .filter(|i| indexes.iter().any(|given| given == *i))
                .map(|i| i.to_string())
                .collect(),
            stocks: sorted,
        })
    }

    /// Every SH/SZ stock.
    pub fn every_stock() -> Scope {
        Scope {
            all: true,
            indexes: Vec::new(),
            stocks: Vec::new(),
        }
    }

    /// The scope holds every stock the strategy scope code (all, an index) can pick: a legacy index only when it holds
    /// every stock, since a scope names offered indexes only.
    pub fn covers(&self, code: &str) -> bool {
        self.all || self.indexes.iter().any(|i| i == code)
    }

    /// The scope as a version file's layer, its stocks held from since on.
    pub fn layer(&self, since: i32) -> ScopeLayer {
        ScopeLayer {
            all: self.all,
            indexes: self.indexes.clone(),
            stocks: self.stocks.clone(),
            since: date::iso(since),
        }
    }

    /// Every stock of self is in other's.
    pub fn within(&self, other: &Scope) -> bool {
        let subset = |a: &[String], b: &[String]| a.iter().all(|x| b.contains(x));
        other.all || (!self.all && subset(&self.indexes, &other.indexes) && subset(&self.stocks, &other.stocks))
    }
}

/// A scope whose stocks have bars from since on (days since 1970-01-01).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layer {
    pub scope: Scope,
    pub since: i32,
}

/// The layers of a scope key, widest first; without one, every stock from first (the version's first trading day).
pub fn layers(scope: Option<&DataScope>, first: i32) -> Result<Vec<Layer>, String> {
    let Some(scope) = scope else {
        return Ok(vec![Layer {
            scope: Scope::every_stock(),
            since: first,
        }]);
    };
    scope
        .layers
        .iter()
        .map(|layer| {
            let since =
                date::parse_iso(&layer.since).ok_or_else(|| format!("since {:?} is not a date", layer.since))?;
            Ok(Layer {
                scope: Scope::new(layer.all, &layer.indexes, &layer.stocks)?,
                since,
            })
        })
        .collect()
}

/// The layers of a version; Err for a version without a trading day or with a scope key it cannot read.
pub fn held(doc: &VersionDoc) -> Result<Vec<Layer>, String> {
    let first = doc.calendar.first.as_deref().and_then(date::parse_iso);
    match (&doc.scope, first) {
        (None, None) => Err("the version has no trading day".into()),
        (scope, first) => layers(scope.as_ref(), first.unwrap_or(0)),
    }
}

/// For each strategy scope code the layers cover (all, the offered indexes, the legacy ones, in that order), the first
/// day from which they hold every stock the code can pick.
pub fn covers(found: &[Layer]) -> Vec<(&'static str, i32)> {
    let codes = ["all"].into_iter().chain(OFFERED).chain(LEGACY);
    codes
        .filter_map(|code| {
            found
                .iter()
                .filter(|layer| layer.scope.covers(code))
                .map(|layer| layer.since)
                .min()
                .map(|since| (code, since))
        })
        .collect()
}

/// Why a scope key cannot be the App's: a problem per sentence, empty for a good one. Beyond what Python reads, the
/// App asks for at least one layer, each since a later day than the next one's, and each layer within the one before.
pub fn problems(scope: &DataScope) -> Vec<String> {
    if scope.layers.is_empty() {
        return vec!["the scope has no layer".into()];
    }
    let found = match layers(Some(scope), 0) {
        Ok(found) => found,
        Err(error) => return vec![format!("scope layer: {error}")],
    };
    let mut problems = Vec::new();
    for (k, pair) in found.windows(2).enumerate() {
        if pair[0].since <= pair[1].since {
            problems.push(format!("scope layer {k} starts no later than layer {}", k + 1));
        }
        if !pair[1].scope.within(&pair[0].scope) {
            problems.push(format!("scope layer {} holds stocks layer {k} does not", k + 1));
        }
    }
    problems
}

/// Python's is_code: six ASCII digits, a dot and SH, SZ or BJ.
fn is_code(code: &str) -> bool {
    let bytes = code.as_bytes();
    bytes.len() == 9
        && bytes[..6].iter().all(u8::is_ascii_digit)
        && bytes[6] == b'.'
        && matches!(&bytes[7..], b"SH" | b"SZ" | b"BJ")
}
