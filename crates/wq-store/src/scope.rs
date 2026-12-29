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

    /// The stocks of both.
    pub fn union(&self, other: &Scope) -> Scope {
        if self.all || other.all {
            return Scope::every_stock();
        }
        let both = |a: &[String], b: &[String]| [a, b].concat();
        Scope::new(
            false,
            &both(&self.indexes, &other.indexes),
            &both(&self.stocks, &other.stocks),
        )
        .expect("two scopes the App has")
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

/// The first day from which the layers hold added's stocks; None when no layer does.
pub fn reach(found: &[Layer], added: &Scope) -> Option<i32> {
    let holding = found.iter().filter(|layer| added.within(&layer.scope));
    holding.map(|layer| layer.since).min()
}

/// The layers once added's stocks have bars from since on, a day the layers hold: every layer from since on holds them
/// too (one starts there if none does), and of layers with the same scope only the one reaching back furthest stays.
pub fn widen(found: &[Layer], added: &Scope, since: i32) -> Vec<Layer> {
    let mut days: Vec<i32> = found.iter().map(|layer| layer.since).chain([since]).collect();
    days.sort_unstable_by(|a, b| b.cmp(a)); // widest first
    let mut layers: Vec<Layer> = Vec::new();
    for day in days {
        let held = found.iter().find(|layer| layer.since <= day);
        let held = &held.expect("a day the layers hold").scope;
        let scope = if day >= since { held.union(added) } else { held.clone() };
        layers.pop_if(|last| last.scope == scope);
        layers.push(Layer { scope, since: day });
    }
    layers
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const CSI300: &str = "000300.SH";
    const CSI500: &str = "000905.SH";

    fn of(indexes: &[&str], stocks: &[&str]) -> Scope {
        let owned = |codes: &[&str]| codes.iter().map(|code| code.to_string()).collect::<Vec<_>>();
        Scope::new(false, &owned(indexes), &owned(stocks)).unwrap()
    }

    fn layer(scope: Scope, since: i32) -> Layer {
        Layer { scope, since }
    }

    #[test]
    fn a_union_holds_each_stock_of_either_once_and_every_stock_with_every_stock() {
        let (one, other) = (
            of(&[CSI300], &["600001.SH", "000002.SZ"]),
            of(&[CSI500], &["600001.SH"]),
        );
        assert_eq!(one.union(&other), of(&[CSI300, CSI500], &["600001.SH", "000002.SZ"]));
        assert_eq!(other.union(&Scope::every_stock()), Scope::every_stock());
        assert_eq!(Scope::every_stock().union(&one), Scope::every_stock());
    }

    /// wequant's tests/test_scope.py, with the days 1 to 3.
    #[test]
    fn a_wider_layer_reaching_the_next_ones_first_day_becomes_one_with_it() {
        let (csi300, both) = (of(&[CSI300], &[]), of(&[CSI300, CSI500], &[]));
        let held = [layer(both.clone(), 3), layer(csi300.clone(), 1)];
        let wider = [layer(both.clone(), 2), layer(csi300, 1)];
        assert_eq!(widen(&held, &both, 2), wider);
        assert_eq!(widen(&wider, &both, 1), [layer(both, 1)]);
    }

    #[test]
    fn stocks_added_from_a_day_inside_a_layer_split_it_there_and_join_the_later_layers() {
        let (csi300, list) = (of(&[CSI300], &[]), of(&[], &["600001.SH"]));
        let held = [layer(Scope::every_stock(), 9), layer(csi300.clone(), 1)];
        let widened = [
            layer(Scope::every_stock(), 9),
            layer(csi300.union(&list), 5),
            layer(csi300, 1),
        ];
        assert_eq!(widen(&held, &list, 5), widened);
    }

    /// The layers of a version file whose scope key is this JSON and whose first trading day is 2023-12-11.
    fn read(key: serde_json::Value) -> Result<Vec<Layer>, String> {
        #[derive(Deserialize)]
        struct Keys {
            #[serde(default, deserialize_with = "read_key")]
            scope: Option<DataScope>,
        }
        let keys: Keys = serde_json::from_value(key).unwrap();
        layers(keys.scope.as_ref(), date::parse_iso("2023-12-11").unwrap())
    }

    #[test]
    fn a_scope_key_reads_whole_and_in_order_and_an_empty_or_missing_one_is_every_stock() {
        let (first, later) = (
            date::parse_iso("2023-12-11").unwrap(),
            date::parse_iso("2025-07-01").unwrap(),
        );
        let every = [layer(Scope::every_stock(), first)];
        assert_eq!(read(json!({})).unwrap(), every);
        for empty in [json!(null), json!({}), json!([]), json!(false), json!(0), json!("")] {
            assert_eq!(read(json!({ "scope": empty })).unwrap(), every);
        }
        let written = json!({"scope": {"layers": [
            {"all": true, "since": "2025-07-01"},
            {"indexes": [CSI500, CSI300, CSI500], "stocks": ["600030.SH", "000001.SZ", "600030.SH"], "since": "2023-12-11"},
        ]}});
        let found = read(written).unwrap();
        let older = layer(of(&[CSI300, CSI500], &["000001.SZ", "600030.SH"]), first);
        assert_eq!(found, [layer(Scope::every_stock(), later), older]);
        assert_eq!(covers(&found)[..3], [("all", later), (CSI300, first), (CSI500, first)]);
    }

    #[test]
    fn a_layer_no_scope_can_be_is_refused_with_what_is_wrong() {
        for (layer, wrong) in [
            (
                json!({"all": true, "indexes": [CSI300]}),
                "a scope of every stock names no index and no stock",
            ),
            (json!({}), "a scope needs every stock, an index or a stock"),
            (
                json!({"indexes": [CSI300, "000906.SH"]}),
                "not an offered index: 000906.SH",
            ),
            (json!({"stocks": ["600000", "600000.SH"]}), "not a stock code: 600000"),
        ] {
            let mut layer = layer;
            layer["since"] = json!("2023-12-11");
            assert_eq!(read(json!({"scope": {"layers": [layer]}})), Err(wrong.to_string()));
        }
    }

    #[test]
    fn a_scope_reaches_back_to_the_oldest_layer_holding_it() {
        let (csi300, both) = (of(&[CSI300], &[]), of(&[CSI300, CSI500], &[]));
        let held = [
            layer(Scope::every_stock(), 9),
            layer(both.clone(), 5),
            layer(csi300.clone(), 1),
        ];
        let reaches = [&csi300, &both, &of(&[], &["600001.SH"])].map(|scope| reach(&held, scope));
        assert_eq!(reaches, [Some(1), Some(5), Some(9)]);
        assert_eq!(reach(&held[1..], &of(&[], &["600001.SH"])), None);
    }
}
