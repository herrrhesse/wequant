//! What a strategy's stock list and scope meet in the data root (wequant/service/pools.py's scope_warnings, scopes.py).

use std::collections::HashSet;
use std::path::Path;

use wq_core::expr::vocab::{INDEXES, stored_as};
use wq_core::strategy::Strategy;
use wq_data::merge::MEMBERS_SINCE;
use wq_store::date::iso;
use wq_store::scope::{self, LEGACY, Layer, Scope};
use wq_store::{Store, views};

use crate::library::warning;
use crate::models::{BackfillFloor, DataScope, OfferedIndex, Warning};
use crate::ops::labels::{LEGACY_SCOPES, SCOPES};
use crate::types::{Code, Date, Param};

/// The codes a stocks_not_in_data warning names before "…".
pub(super) const SHOWN_MISSING: usize = 20;

/// index_not_in_data for an index the data has no member list of, which picks no stock; legacy_index for another one no
/// longer offered; stocks_not_in_data for listed codes the data lacks; scope_beyond_data for a scope the current
/// version's data does not cover. A data root whose current version does not read gives no data warning, as one without
/// data.
pub fn scope_warnings(strategy: &Strategy, home: &Path) -> Vec<Warning> {
    scope_warnings_on(strategy, Data::read(home).as_ref())
}

/// scope_warnings with the data read before, for a check of several strategies.
pub(crate) fn scope_warnings_on(strategy: &Strategy, data: Option<&Data>) -> Vec<Warning> {
    let pool = &strategy.pool;
    if let Some(index) = pool
        .index
        .filter(|index| data.is_some_and(|data| !data.indexes.contains(index)))
    {
        return vec![index_not_in_data(index)];
    }
    let mut found = Vec::new();
    if let Some(index) = pool.index.filter(|index| LEGACY.contains(index)) {
        let name = pool_name(index);
        let text = format!("the older scope option {name} is no longer offered to new strategies");
        found.push(warning("legacy_index", text, [("name", Param::Str(name.into()))]));
    }
    if let (Some(stocks), Some(data)) = (&pool.stocks, data) {
        found.extend(not_in_data(&stocks.codes, &data.stocks));
    }
    found.extend(data.and_then(|data| beyond(strategy, &data.layers, None)));
    found
}

/// The data has no list of the index's members, so no stock is one.
fn index_not_in_data(index: &str) -> Warning {
    let name = pool_name(index);
    let text = format!("the data has no member list of {name}: a strategy that picks among its members picks nothing");
    warning("index_not_in_data", text, [("name", Param::Str(name.into()))])
}

/// stocks_not_in_data for listed codes that are no stock of the data, the first 20 named; none when the data lists no
/// stock at all.
fn not_in_data(codes: &[String], stocks: &HashSet<String>) -> Option<Warning> {
    let missing: Vec<&str> = codes
        .iter()
        .map(String::as_str)
        .filter(|code| !stocks.contains(*code))
        .collect();
    if stocks.is_empty() || missing.is_empty() {
        return None;
    }
    let shown = missing[..missing.len().min(SHOWN_MISSING)].join("、");
    let shown = if missing.len() > SHOWN_MISSING {
        shown + "…"
    } else {
        shown
    };
    let count = missing.len();
    let text = format!("{count} listed codes are not stocks of the data: {shown}");
    let params = [("count", Param::Int(count as i64)), ("codes", Param::Str(shown))];
    Some(warning("stocks_not_in_data", text, params))
}

/// What a version of the data holds.
pub(crate) struct Data {
    /// Its trading days.
    pub days: usize,
    /// The stocks of its securities list.
    pub stocks: HashSet<String>,
    /// The indexes it has a member list of.
    indexes: HashSet<&'static str>,
    /// Its layers, widest first; never empty.
    layers: Vec<Layer>,
}

impl Data {
    /// The data root's current version; None without one, or when it does not read.
    // TODO: once data_use_version is ported, stocks_not_in_data reads the version in use (pools._stocks), as Python
    // does; with a test. Until then the version in use is always the current one.
    pub fn read(home: &Path) -> Option<Data> {
        Data::of(&Store::open(home).ok()?).ok()
    }

    pub fn of(store: &Store) -> wq_store::Result<Data> {
        let securities = store.securities()?;
        let layers = scope::held(store.doc()).map_err(wq_store::Error::Invalid)?;
        if layers.is_empty() {
            return Err(wq_store::Error::Invalid("the version's scope has no layer".into()));
        }
        let mut indexes = HashSet::new();
        for &index in INDEXES {
            if views::index_span(store, stored_as(index))?.is_some() {
                indexes.insert(index);
            }
        }
        Ok(Data {
            indexes,
            days: store.calendar().len(),
            stocks: securities.iter().flatten().map(|s| s.code.clone()).collect(),
            layers,
        })
    }
}

/// index_not_in_data when the data has no member list of the strategy's index; scope_beyond_data when the data covers
/// its scope on no day; scope_beyond_data_before when only from a day after start, a screen's day or a run's first.
pub(crate) fn beyond_data(strategy: &Strategy, store: &Store, start: Option<i32>) -> Option<Warning> {
    let unlisted = |index: &&str| views::index_span(store, stored_as(index)).is_ok_and(|span| span.is_none());
    if let Some(index) = strategy.pool.index.filter(unlisted) {
        return Some(index_not_in_data(index));
    }
    let layers = scope::held(store.doc()).ok()?; // one that does not read says nothing of what it covers
    beyond(strategy, &layers, start)
}

fn beyond(strategy: &Strategy, layers: &[Layer], start: Option<i32>) -> Option<Warning> {
    if strategy.pool.stocks.is_some() {
        return None;
    }
    let code = strategy.pool.index.unwrap_or("all");
    let name = pool_name(code);
    let params = |data: String| [("scope", Param::Str(name.into())), ("data", Param::Str(data))];
    let covered = scope::covers(layers).into_iter().find(|(covered, _)| *covered == code);
    let Some((_, since)) = covered else {
        let data = scope_label(&layers.first()?.scope);
        let text = format!("the data holds only {data}; {name} picks among those stocks alone");
        return Some(warning("scope_beyond_data", text, params(data)));
    };
    if start.is_none_or(|start| start >= since) {
        return None;
    }
    let before = layers.iter().find(|layer| layer.since < since).or(layers.last())?;
    let (data, since) = (scope_label(&before.scope), iso(since));
    let text = format!("before {since} the data holds only {data}; {name} picks among those stocks alone there");
    let mut found = warning("scope_beyond_data_before", text, params(data));
    found.params.insert("since".into(), Some(Param::Str(since)));
    Some(found)
}

/// A data scope as requests and answers write it.
pub(crate) fn scope_out(scope: &Scope) -> DataScope {
    DataScope {
        all: scope.all,
        indexes: scope
            .indexes
            .iter()
            .filter_map(|index| OfferedIndex::parse(index))
            .collect(),
        stocks: scope.stocks.iter().cloned().map(Code).collect(),
    }
}

/// The Chinese name of a data scope; the same in layers, warnings and job params.
pub fn scope_label(scope: &Scope) -> String {
    if scope.all {
        return scope_name("all").to_string();
    }
    let mut names: Vec<String> = scope
        .indexes
        .iter()
        .map(|index| scope_name(index).to_string())
        .collect();
    if !scope.stocks.is_empty() {
        names.push(format!("{} {} 只", scope_name("stocks"), scope.stocks.len()));
    }
    names.join(" + ")
}

/// The first member-list day of each index a scope names.
pub(crate) fn member_floors(scope: &Scope) -> Vec<BackfillFloor> {
    let since = |index: &str| {
        MEMBERS_SINCE
            .iter()
            .find(|(code, _)| *code == index)
            .expect("an offered index")
            .1
    };
    let floor = |index: &String| BackfillFloor {
        index: index.clone(),
        name: scope_name(index).into(),
        date: Date::parse(since(index)).expect("a date"),
    };
    scope.indexes.iter().map(floor).collect()
}

/// The latest of them: no history before it has the scope's members.
pub(crate) fn latest_floor(scope: &Scope) -> Option<BackfillFloor> {
    member_floors(scope).into_iter().rev().max_by_key(|floor| floor.date)
}

/// The Chinese name of every stock or an index a strategy may pick among, older ones too.
fn pool_name(code: &str) -> &'static str {
    let older = LEGACY_SCOPES.iter().find(|(c, ..)| *c == code);
    older.map_or_else(|| scope_name(code), |(_, name, _)| name)
}

/// The Chinese name of an offered scope (labels.scopes).
fn scope_name(code: &str) -> &'static str {
    SCOPES.iter().find(|(c, ..)| *c == code).expect("an offered scope").1
}

#[cfg(test)]
mod tests {
    use super::*;
    use wq_core::expr::Value;

    fn scope(all: bool, indexes: &[&str], stocks: &[&str]) -> Scope {
        let owned = |codes: &[&str]| codes.iter().map(|c| c.to_string()).collect::<Vec<_>>();
        Scope::new(all, &owned(indexes), &owned(stocks)).unwrap()
    }

    #[test]
    fn a_data_scope_is_named_by_its_indexes_then_its_count_of_stocks() {
        assert_eq!(scope_label(&scope(true, &[], &[])), "沪深全部");
        assert_eq!(
            scope_label(&scope(false, &["000905.SH", "000300.SH"], &[])),
            "沪深300 + 中证500"
        );
        let listed = scope(false, &["000300.SH"], &["600000.SH", "000001.SZ", "600519.SH"]);
        assert_eq!(scope_label(&listed), "沪深300 + 自定义名单 3 只");
        assert_eq!(scope_label(&scope(false, &[], &["600000.SH"])), "自定义名单 1 只");
    }

    #[test]
    fn each_index_a_scope_names_has_its_first_member_day() {
        let floors = |scope: Scope| -> Vec<(String, String, String)> {
            let found = member_floors(&scope).into_iter();
            found.map(|f| (f.index, f.name, f.date.to_string())).collect()
        };
        let row = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
        let (csi300, csi500) = (
            row("000300.SH", "沪深300", "2006-01-04"),
            row("000905.SH", "中证500", "2007-01-15"),
        );
        assert_eq!(
            floors(scope(false, &["000905.SH", "000300.SH"], &["600000.SH"])),
            [csi300, csi500]
        );
        assert_eq!(floors(scope(false, &[], &["600000.SH"])), []);
        assert_eq!(floors(scope(true, &[], &[])), []);
    }

    #[test]
    fn data_that_lists_no_stock_misses_none() {
        let codes = vec!["600000.SH".to_string()];
        assert_eq!(not_in_data(&codes, &HashSet::new()), None);
        let other = HashSet::from(["000001.SZ".to_string()]);
        assert_eq!(
            not_in_data(&codes, &other).map(|w| w.params["count"].clone()),
            Some(Some(Param::Int(1)))
        );
    }

    #[test]
    fn data_short_of_a_scope_is_named_by_its_first_layer() {
        let every = Strategy::from_form(&Value::Dict(Vec::new())).unwrap();
        let layers = [
            Layer {
                scope: scope(false, &["000300.SH", "000905.SH"], &[]),
                since: 200,
            },
            Layer {
                scope: scope(false, &["000300.SH"], &[]),
                since: 100,
            },
        ];
        let found = beyond(&every, &layers, None).expect("every stock is beyond two indexes");
        assert_eq!(found.params["data"], Some(Param::Str("沪深300 + 中证500".into())));
        assert_eq!(found.params["scope"], Some(Param::Str("沪深全部".into())));
    }

    /// Every stock from day 200 on, the CSI 300 alone from day 100: a run from 150 is told, one from 200 is not.
    #[test]
    fn data_that_covers_a_scope_only_later_says_from_when() {
        let every = Strategy::from_form(&Value::Dict(Vec::new())).unwrap();
        let layers = [(scope(true, &[], &[]), 200), (scope(false, &["000300.SH"], &[]), 100)];
        let layers = layers.map(|(scope, since)| Layer { scope, since });
        let found = beyond(&every, &layers, Some(150)).expect("not all of the days");
        assert_eq!(found.code, "scope_beyond_data_before");
        assert_eq!(found.params["data"], Some(Param::Str("沪深300".into())));
        assert_eq!(found.params["since"], Some(Param::Str("1970-07-20".into())));
        assert_eq!(beyond(&every, &layers, Some(200)), None);
    }
}
