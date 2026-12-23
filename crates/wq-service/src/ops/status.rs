//! data status (wequant/service/status.py): a data version, every version kept, and the stocks the data holds.

use std::path::Path;

use indexmap::IndexMap;
use serde_json::Value;
use wq_data::merge::joining_since;
use wq_data::update::is_due;
use wq_rules::RULES_TOML;
use wq_rules::limits::LIMITS_FORMAT;
use wq_store::date::parse_timestamp;
use wq_store::scope::{self, Layer};
use wq_store::version::{Reason, VersionDoc};
use wq_store::{Store, TradingDays, sha256_hex};

use super::data::{day_of, open, reading, trading_range};
use super::folder_check::shown;
use super::homes::home;
use super::labels::reason_text;
use super::scopes::{member_floors, scope_label};
use crate::Context;
use crate::json::JsonValue;
use crate::models::{
    DataStatus, OfferedIndex, ScopeCover, ScopeLayer, ScopeStatus, StatusRequest, StatusVersionInfo,
    UnreadableDataVersion,
};
use crate::operations::Answer;
use crate::types::{Code, Date, Param};

/// Describe one data version, next to every version kept. The App has no version in use but the current one and no pinned
/// version yet, and its versions hold no tables (app_only::DIFFERENT_FIELDS). A kept version whose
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
    Ok(DataStatus {
        data_version: doc.id as i64,
        data_version_name: doc.name.clone(),
        current_version: current as i64,
        version_in_use: current as i64,
        using_old_version: false,
        next_trading_day: last.and_then(|last| next_trading_day(&home, last)),
        update_due: last.map(|last| update_due(&home, last, joining, &(context.fresh.now)())),
        versions: kept.iter().map(|doc| doc.id as i64).collect(),
        version_list: kept.iter().rev().map(version_info).collect(),
        unreadable_versions,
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
    })
}

/// The published trading day after last; None where the calendar has none, is not there or does not read.
fn next_trading_day(home: &Path, last: i32) -> Option<Date> {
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
fn params(reason: &Reason) -> IndexMap<String, Option<Param>> {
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
    let floors = member_floors(&oldest.scope);
    let latest = floors.iter().rev().max_by_key(|floor| floor.date);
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
        backfill_floor: latest.filter(|floor| day_of(first) <= floor.date).cloned(),
        member_floors: floors,
    })
}

fn layer_out(layer: &Layer) -> ScopeLayer {
    let indexes = layer.scope.indexes.iter();
    ScopeLayer {
        all: layer.scope.all,
        indexes: indexes.filter_map(|index| OfferedIndex::parse(index)).collect(),
        stocks: layer.scope.stocks.iter().cloned().map(Code).collect(),
        label: scope_label(&layer.scope),
        since: day_of(layer.since),
    }
}

fn day(iso: Option<&str>) -> Option<Date> {
    iso.and_then(Date::parse)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
