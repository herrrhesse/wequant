//! The data version a request reads (base.py's read_version and manifest), and what the App says when it does not read
//! (app_only::DIFFERENT_ANSWERS, data_root_incomplete).

use std::path::Path;

use wq_store::{Store, date};

use super::folder_check::{shown, unreadable};
use super::homes::refusal;
use crate::Exit;
use crate::folders::{self, Holds, Incomplete};
use crate::models::{ErrorBody, ErrorDetail};
use crate::operations::Answer;
use crate::types::{Date, Loc};

/// The version a request names, else the current one, opened. Where neither the one named nor the current one reads,
/// the refusal is the current one's: it is no way out.
// TODO: once data_use_version is ported, None reads the version in use while it is kept, as Python does; with a test.
pub fn open(home: &Path, version: Option<i64>) -> Answer<Store> {
    let manifest = match wq_store::read_manifest(home) {
        Ok(Some(manifest)) => manifest,
        Ok(None) => return Err(not_found("no_store", format!("no store at {}", shown(home)), vec![])),
        Err(error) => return Err(damaged(home, &error)),
    };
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

/// data_root_incomplete for data whose manifest or current version does not read, folder_check's why its hint.
pub(crate) fn damaged(home: &Path, error: &wq_store::Error) -> ErrorBody {
    match folders::holds(home) {
        Ok(Holds::AppData) => {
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
            failure
        }
        Err(error) => unreadable(home, &error),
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

/// data_root_incomplete for an older version a request names.
fn damaged_version(home: &Path, id: u64, error: &wq_store::Error) -> ErrorBody {
    let hint = format!("数据版本 {id} 读不出来，打不开：请改用当前版本");
    incomplete(
        format!("{}: version {id} cannot be read: {error}", shown(home)),
        Some(hint),
        vec!["data_version".into()],
    )
}

fn incomplete(message: String, hint: Option<String>, loc: Vec<Loc>) -> ErrorBody {
    let mut detail = ErrorDetail::new("data_root_incomplete", message.clone(), loc);
    detail.hint = hint;
    ErrorBody::new(Exit::Usage, message, vec![detail], true)
}

fn not_found(code: &str, message: String, loc: Vec<Loc>) -> ErrorBody {
    let detail = ErrorDetail::new(code, message.clone(), loc);
    ErrorBody::new(Exit::NotFound, message, vec![detail], true)
}
