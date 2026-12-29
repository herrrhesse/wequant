//! The data version a request reads (base.py's read_version and manifest), and what the App says when it does not read.

use std::path::Path;

use indexmap::IndexMap;
use wq_store::version::Manifest;
use wq_store::{Store, date};

use super::folder_check::{shown, unreadable};
use super::homes::refusal;
use super::versions::way_out;
use crate::Exit;
use crate::folders::{self, Holds, Incomplete};
use crate::models::{ErrorBody, ErrorDetail};
use crate::operations::Answer;
use crate::types::{Date, Loc};

/// Which versions are kept and what for.
pub(super) fn manifest(home: &Path) -> Answer<Manifest> {
    match wq_store::read_manifest(home) {
        Ok(Some(manifest)) => Ok(manifest),
        Ok(None) if wq_store::has_versions(home) => {
            let root = home.to_path_buf();
            Err(damaged(home, &wq_store::Error::NoManifest { root }))
        }
        Ok(None) => Err(not_found("no_store", format!("no store at {}", shown(home)), vec![])),
        Err(error) => Err(damaged(home, &error)),
    }
}

/// The version a request names, else the current one, opened. Where neither the one named nor the current one reads,
/// the refusal is the current one's: it is no way out.
// TODO: once data_use_version is ported, None reads the version in use while it is kept, as Python does; with a test.
pub fn open(home: &Path, version: Option<i64>) -> Answer<Store> {
    let manifest = manifest(home)?;
    let Some(named) = version else {
        return Store::open(home).map_err(|error| damaged(home, &error));
    };
    let kept = manifest.kept();
    let id = named.unsigned_abs();
    if !kept.contains(&id) {
        let kept: Vec<String> = kept.iter().map(u64::to_string).collect();
        let message = format!("store version {named} is not kept; kept: [{}]", kept.join(", "));
        return Err(not_found("version_not_kept", message, vec!["data_version".into()]));
    }
    Store::open_version(home, id).map_err(|error| match Store::open(home) {
        Err(current) => damaged(home, &current),
        Ok(_) => damaged_version(home, id, &error),
    })
}

/// The version a request names, else the current one, opened; None without data and for a version that is not kept.
pub(crate) fn kept(home: &Path, version: Option<i64>) -> Answer<Option<Store>> {
    match wq_store::read_manifest(home) {
        Ok(None) if !wq_store::has_versions(home) => Ok(None),
        Ok(Some(manifest)) if version.is_some_and(|id| !manifest.kept().contains(&id.unsigned_abs())) => Ok(None),
        _ => open(home, version).map(Some),
    }
}

/// Each code's stock name as the current version has it, None where it has none (base.names_of): today's name, not
/// the one of store's version.
pub(crate) fn names_of(home: &Path, store: &Store, codes: &[String]) -> Answer<IndexMap<String, Option<String>>> {
    let current;
    let store = if store.id() == store.manifest().current {
        store
    } else {
        current = open(home, None)?;
        &current
    };
    reading(home, store, |store| {
        let securities = store.securities()?;
        let security = |code: &String| store.column_of(code).and_then(|col| securities[col].as_ref());
        let named = |code: &String| (code.clone(), security(code).and_then(|security| security.name.clone()));
        Ok(codes.iter().map(named).collect())
    })
}

/// data_root_incomplete for data whose manifest or current version does not read: its hint names the file and the way
/// out, or is folder_check's why where the manifest is what does not read.
pub(crate) fn damaged(home: &Path, error: &wq_store::Error) -> ErrorBody {
    let mut failure = unusable(home, error);
    if let ("data_root_incomplete", Some(hint)) = (failure.detail[0].code.as_str(), way_out(home)) {
        failure.detail[0].hint = Some(hint);
    }
    failure
}

/// The way out for the data in use where only manifest.json is gone or damaged: data_rebuild_manifest. None otherwise.
pub(super) fn rebuildable(holds: &Holds) -> Option<&'static str> {
    match holds {
        Holds::Incomplete(Incomplete::NoManifest) => Some(
            "manifest.json 不见了，打不开数据：有备份的话，请先恢复 manifest.json；没有备份，可以在「数据」页根据留着的数据版本重建它",
        ),
        Holds::Incomplete(Incomplete::DamagedManifest) => Some(
            "manifest.json 坏了，打不开数据：有备份的话，请先恢复 manifest.json；没有备份，可以在「数据」页根据留着的数据版本重建它",
        ),
        _ => None,
    }
}

fn unusable(home: &Path, error: &wq_store::Error) -> ErrorBody {
    let no_manifest = matches!(error, wq_store::Error::NoManifest { .. });
    match folders::holds(home) {
        Ok(holds) if holds == Holds::AppData || (matches!(holds, Holds::UnfinishedBuild(_)) && !no_manifest) => {
            let hint = Holds::Incomplete(Incomplete::Unreadable).why();
            incomplete(
                format!("{}: the current version cannot be read: {error}", shown(home)),
                hint,
                vec![],
            )
        }
        Ok(holds) => {
            let mut failure = refusal(home, &holds, false);
            failure.detail[0].loc.clear();
            if let Some(hint) = rebuildable(&holds) {
                failure.detail[0].hint = Some(hint.into());
            }
            failure
        }
        Err(why) => unreadable(home, why),
    }
}

/// What read gives of store, the version opened; where it fails for the current version too, the refusal is the
/// current one's, as open's.
pub(crate) fn reading<T>(home: &Path, store: &Store, read: impl Fn(&Store) -> wq_store::Result<T>) -> Answer<T> {
    read(store).map_err(|error| match Store::open(home).and_then(|current| read(&current)) {
        Err(current) => damaged(home, &current),
        Ok(_) => damaged_version(home, store.id(), &error),
    })
}

/// Why a version that was opened does not read after all.
pub(crate) fn not_readable(home: &Path, store: &Store, error: &wq_store::Error) -> ErrorBody {
    match Store::open(home) {
        Ok(current) if current.id() != store.id() => damaged_version(home, store.id(), error),
        Ok(_) => damaged(home, error),
        Err(current) => damaged(home, &current),
    }
}

/// The version's first and last trading day.
pub(crate) fn trading_range(store: &Store) -> wq_store::Result<(i32, i32)> {
    let days = store.calendar();
    let range = days.first().copied().zip(days.last().copied());
    range.ok_or_else(|| wq_store::Error::Invalid("the version has no trading day".into()))
}

/// day is in [start, end], either end open when None.
pub(crate) fn within(day: Date, start: Option<Date>, end: Option<Date>) -> bool {
    start.is_none_or(|start| start <= day) && end.is_none_or(|end| day <= end)
}

/// A trading day of the store.
pub(crate) fn day_of(days: i32) -> Date {
    Date::parse(&date::iso(days)).expect("a trading day is a date")
}

/// A request's day as the store counts days: since 1970-01-01.
pub(crate) fn epoch_days(day: Date) -> i32 {
    date::parse_iso(&day.to_string()).expect("a date is written as one")
}

/// data_root_incomplete for an older version a request names.
fn damaged_version(home: &Path, id: u64, error: &wq_store::Error) -> ErrorBody {
    let hint = format!("数据版本 {id} 读不出来，打不开：请改用当前版本");
    incomplete(
        format!("{}: version {id} cannot be read: {error}", shown(home)),
        Some(hint),
        vec!["data_version".into()],
    )
}

pub(crate) fn incomplete(message: String, hint: Option<String>, loc: Vec<Loc>) -> ErrorBody {
    let mut detail = ErrorDetail::new("data_root_incomplete", message.clone(), loc);
    detail.hint = hint;
    ErrorBody::new(Exit::Usage, message, vec![detail], true)
}

pub(crate) fn not_found(code: &str, message: String, loc: Vec<Loc>) -> ErrorBody {
    let detail = ErrorDetail::new(code, message.clone(), loc);
    ErrorBody::new(Exit::NotFound, message, vec![detail], true)
}
