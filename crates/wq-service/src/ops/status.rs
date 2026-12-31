//! data status (wequant/service/status.py): a data version, every version kept, and the stocks the data holds.

use std::collections::HashSet;
use std::path::Path;

use indexmap::IndexMap;
use serde_json::Value;
use wq_data::merge::joining_since;
use wq_data::update::is_due;
use wq_rules::RULES_TOML;
use wq_rules::limits::LIMITS_FORMAT;
use wq_store::date::{days_from_civil, iso, parse_timestamp};
use wq_store::scope::{self, Layer, Scope};
use wq_store::version::{Reason, VersionDoc};
use wq_store::{Security, Store, TradingDays, sha256_hex};

use super::data::{day_of, open, reading, trading_range};
use super::folder_check::shown;
use super::homes::home;
use super::labels::reason_text;
use super::scopes::{latest_floor, member_floors, scope_label, scope_out};
use super::source::{absent_of, missing_of};
use super::versions::rolled_back_from;
use crate::Context;
use crate::auto_update::{self, Facts};
use crate::json::JsonValue;
use crate::models::{
    AutoUpdate, BackfillRequest, DataScope, DataStatus, ScopeCover, ScopeLayer, ScopeStatus, StatusRequest,
    StatusVersionInfo, UnreadableDataVersion,
};
use crate::operations::Answer;
use crate::types::{Date, Param};

/// Describe one data version, next to every version kept. The App has no version in use but the current one and no pinned
/// version yet, and its versions hold no tables. A kept version whose
/// file does not read is named in unreadable_versions; a trading calendar that does not, by folder_check.
pub fn data_status(request: StatusRequest, context: &Context) -> Answer<DataStatus> {
    let (home, _) = home(context)?;
    let store = open(&home, request.data_version)?;
    let current = store.manifest().current;
    let of_current = |store: &Store| (store.calendar().last().copied(), joining_since(store.doc()).is_some());
    let (last, joining) = match store.id() == current {
        true => of_current(&store),
        false => of_current(&open(&home, None)?),
    };
    let (mut kept, mut unreadable_versions) = (Vec::new(), Vec::new());
    for id in store.manifest().kept() {
        match wq_store::read_version(&home, id) {
            Ok(doc) => kept.push(doc),
            Err(_) => unreadable_versions.push(UnreadableDataVersion {
                id: id as i64,
                hint: format!(
                    "数据版本 {id} 的记录读不出来：当前数据不受影响，更新数据也照常，但在它不再保留之前，不会清理旧文件"
                ),
            }),
        }
    }
    let doc = store.doc();
    let mut status = DataStatus {
        data_version: doc.id as i64,
        data_version_name: doc.name.clone(),
        current_version: current as i64,
        version_in_use: current as i64,
        using_old_version: false,
        next_trading_day: last.and_then(|last| next_trading_day(&home, last)),
        update_due: last.map(|last| update_due(&home, last, joining, &(context.fresh.now)())),
        auto_update: AutoUpdate::default(),
        versions: kept.iter().map(|doc| doc.id as i64).collect(),
        version_list: kept.iter().rev().map(version_info).collect(),
        unreadable_versions,
        rolled_back_from: rolled_back_from(&home, store.manifest()),
        created_at: doc.created_at.clone(),
        last_trade_date: day(doc.calendar.last.as_deref()),
        limit_check_current: limit_check_current(&doc.derived),
        tables: Vec::new(),
        meta: IndexMap::from([
            ("source".to_string(), JsonValue::of(&doc.source)),
            ("derived".to_string(), JsonValue::of(&doc.derived)),
        ]),
        home: shown(&home),
        scope: reading(&home, &store, scope_status)?,
        missing: missing_of(&store),
        absent: absent_of(&store),
    };
    status.auto_update = auto_update::judge(&Facts::of(&status, context), context);
    Ok(status)
}

/// The published trading day after last; None where the calendar has none, is not there or does not read.
pub(super) fn next_trading_day(home: &Path, last: i32) -> Option<Date> {
    let calendar = TradingDays::read(home).ok().flatten()?;
    calendar.after(last).first().copied().map(day_of)
}

/// Whether an update has something to do, last being the data's last day: a trading day that has closed since, by the
/// calendar or, where it does not say, the weekdays; the history of new members that the data still lacks (joining); or
/// a calendar that does not read, which an update writes anew.
fn update_due(home: &Path, last: i32, joining: bool, now: &str) -> bool {
    let Ok(calendar) = TradingDays::read(home) else {
        return true;
    };
    joining || is_due(calendar.as_ref(), last, parse_timestamp(now).expect("now is a time"))
}

fn version_info(doc: &VersionDoc) -> StatusVersionInfo {
    StatusVersionInfo {
        id: doc.id as i64,
        name: doc.name.clone(),
        reason: reason_text(&doc.reason),
        reason_code: doc.reason.code.clone(),
        reason_params: params(&doc.reason),
        last_trade_date: day(doc.calendar.last.as_deref()),
        created_at: doc.created_at.clone(),
        pinned: false,
    }
}

/// A reason's params but the lists and objects, which no answer carries (an export's subset, a developer's option).
pub(super) fn params(reason: &Reason) -> IndexMap<String, Option<Param>> {
    let params = reason.params.as_object().into_iter().flatten();
    params
        .filter_map(|(name, value)| {
            let param = match value {
                Value::Null => None,
                Value::String(text) => Some(Param::Str(text.clone())),
                Value::Number(n) => Some(
                    n.as_i64()
                        .map_or_else(|| Param::Float(n.as_f64().unwrap_or(0.0)), Param::Int),
                ),
                Value::Bool(_) | Value::Array(_) | Value::Object(_) => return None,
            };
            Some((name.clone(), param))
        })
        .collect()
}

/// The version's price limits were computed and checked with the rules and the limit format of today: every write
/// records both.
fn limit_check_current(derived: &Value) -> bool {
    derived["rules"].as_str() == Some(sha256_hex(RULES_TOML.as_bytes()).as_str())
        && derived["limits_format"].as_i64() == Some(LIMITS_FORMAT)
}

/// The stocks a version holds bars for, in layers, and what they cover (scopes.scope_status).
fn scope_status(store: &Store) -> wq_store::Result<ScopeStatus> {
    let unusable = |message: String| wq_store::Error::Invalid(message);
    let (first, _) = trading_range(store)?;
    let layers = scope::held(store.doc()).map_err(unusable)?;
    let oldest = layers
        .last()
        .ok_or_else(|| unusable("the version has no scope".into()))?;
    let backfill_floor = latest_floor(&oldest.scope).filter(|floor| day_of(first) <= floor.date);
    let no_earlier = backfill_floor.is_some()
        || goes_back_to_oldest(store.root(), first)
        || newer(&oldest.scope, store.securities()?, first);
    Ok(ScopeStatus {
        layers: layers.iter().map(layer_out).collect(),
        covers: scope::covers(&layers)
            .into_iter()
            .map(|(code, since)| ScopeCover {
                code: code.into(),
                since: day_of(since),
            })
            .collect(),
        stock_count: store.securities()?.iter().flatten().count() as i64,
        first_date: day_of(first),
        backfill_floor,
        member_floors: member_floors(&oldest.scope),
        no_earlier: no_earlier.then_some(true),
    })
}

/// Whether first is the first trading day of the oldest year a backfill adds unless it is asked for more, as far as the
/// trading calendar knows. One that has no day of that January begins later, perhaps with the data, and does not tell.
fn goes_back_to_oldest(root: &Path, first: i32) -> bool {
    let year = BackfillRequest::default_oldest() as i32;
    let calendar = TradingDays::read(root).ok().flatten();
    let known = calendar.and_then(|days| days.after(days_from_civil(year, 1, 1) - 1).first().copied());
    known.is_some_and(|day| day < days_from_civil(year, 2, 1) && first <= day)
}

/// Whether the scope is a list of stocks and each is known to have been listed on the data's first day or after it.
fn newer(scope: &Scope, securities: &[Option<Security>], first: i32) -> bool {
    let first = iso(first);
    let newer: HashSet<&str> = securities
        .iter()
        .flatten()
        .filter(|stock| stock.list_date.as_ref().is_some_and(|day| *day >= first))
        .map(|stock| stock.code.as_str())
        .collect();
    let a_list = !scope.all && scope.indexes.is_empty();
    a_list && scope.stocks.iter().all(|code| newer.contains(code.as_str()))
}

pub(super) fn layer_out(layer: &Layer) -> ScopeLayer {
    let DataScope { all, indexes, stocks } = scope_out(&layer.scope);
    ScopeLayer {
        all,
        indexes,
        stocks,
        label: scope_label(&layer.scope),
        since: day_of(layer.since),
    }
}

pub(super) fn day(iso: Option<&str>) -> Option<Date> {
    iso.and_then(Date::parse)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wq_store::Published;

    /// With the calendar of a backfill, whose first trading days are the 4th and the 5th, one that begins with the data
    /// in June, one of later years alone, and none.
    #[test]
    fn data_goes_back_to_2000_only_from_the_first_trading_day_the_calendar_has_of_it() {
        let day = |iso: &str| wq_store::date::parse_iso(iso).unwrap();
        let root = |name: &str, from: &str, days: &[&str]| {
            let root = crate::files::tests::folder(name);
            let published = Published {
                from: day(from),
                until: day("2026-12-31"),
                days: days.iter().map(|iso| day(iso)).collect(),
            };
            TradingDays::publish(&root, published, &[], "test", "2026-12-24T00:00:00+00:00").unwrap();
            root
        };
        let whole = root("oldest-whole", "2000-01-01", &["2000-01-04", "2000-01-05"]);
        let june = root("oldest-june", "2000-06-01", &["2000-06-01", "2000-06-02"]);
        let later = root("oldest-later", "2001-01-01", &["2001-01-02", "2001-01-03"]);
        let none = crate::files::tests::folder("oldest-none");
        for (root, first, expected) in [
            (&whole, "2000-01-04", true),
            (&whole, "2000-01-05", false),
            (&june, "2000-06-01", false),
            (&later, "2001-01-02", false),
            (&none, "2000-01-04", false),
        ] {
            assert_eq!(goes_back_to_oldest(root, day(first)), expected, "{first}");
        }
    }

    /// 600001.SH was listed on the data's first day, 600002.SH the day before, 600003.SH on a day nobody knows, and the
    /// data has no 600004.SH.
    #[test]
    fn nothing_is_earlier_than_a_list_of_stocks_all_known_to_be_newer() {
        let security = |code: &str, listed: Option<&str>| {
            let known = json!({"code": code, "exchange": "SH", "board": "main", "first_date": "2024-01-02",
                "last_date": "2024-01-31", "list_date": listed, "delist_date": null, "name": null, "source": "test",
                "delisting_days": 0, "list_days_bound": listed.is_none(), "delisting": null});
            Some(serde_json::from_value(known).unwrap())
        };
        let securities = [
            security("600001.SH", Some("2024-01-02")),
            security("600002.SH", Some("2024-01-01")),
            security("600003.SH", None),
            None,
        ];
        let scope = |indexes: &[&str], stocks: &[&str]| {
            let owned = |codes: &[&str]| codes.iter().map(|code| code.to_string()).collect::<Vec<_>>();
            Scope::new(false, &owned(indexes), &owned(stocks)).unwrap()
        };
        let first = wq_store::date::parse_iso("2024-01-02").unwrap();
        for (scope, expected) in [
            (scope(&[], &["600001.SH"]), true),
            (scope(&[], &["600001.SH", "600002.SH"]), false),
            (scope(&[], &["600001.SH", "600003.SH"]), false),
            (scope(&[], &["600001.SH", "600004.SH"]), false),
            (scope(&["000300.SH"], &["600001.SH"]), false),
            (scope(&["000300.SH"], &[]), false),
            (Scope::every_stock(), false),
        ] {
            assert_eq!(newer(&scope, &securities, first), expected, "{scope:?}");
        }
    }

    #[test]
    fn a_limit_check_is_current_with_today_s_rules_and_limit_format_only() {
        let rules = sha256_hex(RULES_TOML.as_bytes());
        assert!(limit_check_current(
            &json!({"rules": rules, "limits_format": LIMITS_FORMAT})
        ));
        assert!(!limit_check_current(
            &json!({"rules": "0".repeat(64), "limits_format": LIMITS_FORMAT})
        ));
        assert!(!limit_check_current(
            &json!({"rules": rules, "limits_format": LIMITS_FORMAT + 1})
        ));
        assert!(!limit_check_current(&json!({"rules": rules})));
        assert!(!limit_check_current(&Value::Null));
    }

    #[test]
    fn a_reason_s_lists_and_objects_are_no_params() {
        let reason = Reason {
            code: "pipeline_export".into(),
            params: json!({"store_version": 4, "subset": {"end": "2026-11-06"}, "note": null, "name": "x", "share": 0.5}),
        };
        let expected = [
            ("name", Some(Param::Str("x".into()))),
            ("note", None),
            ("share", Some(Param::Float(0.5))),
            ("store_version", Some(Param::Int(4))),
        ];
        assert_eq!(
            params(&reason),
            expected.map(|(name, value)| (name.to_string(), value)).into()
        );
    }
}
