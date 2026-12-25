//! data_issues rows as the Python writers make them (wequant.data.issues): the detail one JSON object with sorted
//! keys, dates as ISO text.

use wq_store::date::iso;
use wq_store::pytext::{Json, dumps};
use wq_store::roles::Issue;

use super::flags::{Check, MEMBER_COUNT, MEMBERS_DATE, MEMBERS_EMPTY};

/// One row; detail as dumps writes it.
pub fn issue(
    table: &str,
    code: &str,
    day: i32,
    kind: &str,
    action: &str,
    detail: Option<String>,
    source: &str,
) -> Issue {
    Issue {
        table: table.into(),
        code: code.into(),
        date: iso(day),
        kind: kind.into(),
        action: action.into(),
        detail,
        source: source.into(),
    }
}

/// The detail of a check that skips or flags: its name and the raw text of its fields, in the check's order.
pub fn quoted(check: &Check, texts: &[&str]) -> String {
    debug_assert_eq!(check.fields.len(), texts.len());
    let mut pairs = vec![("check", Json::Str(check.name.into()))];
    pairs.extend(
        check
            .fields
            .iter()
            .zip(texts)
            .map(|(f, t)| (*f, Json::Str((*t).into()))),
    );
    dumps(&pairs)
}

/// The detail of a check that counts rows (a malformed code, a repeated code): its name and the rows.
pub fn counted(check: &Check, rows: usize) -> String {
    dumps(&[
        ("check", Json::Str(check.name.into())),
        ("rows", Json::Int(rows as i64)),
    ])
}

/// The detail of [`MEMBER_COUNT`]: how many members a list has and how many the index has.
pub fn members_counted(members: usize, nominal: usize) -> String {
    dumps(&[
        ("check", Json::Str(MEMBER_COUNT.name.into())),
        ("members", Json::Int(members as i64)),
        ("nominal", Json::Int(nominal as i64)),
    ])
}

/// The detail of days without a usable member list up to last: the first list's date that is none, if it had one, and
/// whether the days have the members of an earlier list.
pub fn unlisted(date: Option<&str>, last: i32, kept: bool) -> String {
    let check = if date.is_some() { &MEMBERS_DATE } else { &MEMBERS_EMPTY };
    let mut pairs = vec![("check", Json::Str(check.name.into()))];
    pairs.extend(date.map(|text| ("updateDate", Json::Str(text.into()))));
    pairs.extend([("last", Json::Str(iso(last))), ("kept", Json::Bool(kept))]);
    dumps(&pairs)
}

/// A date for a detail: ISO text, null without one.
pub fn day(day: Option<i32>) -> Json {
    day.map_or(Json::Null, |d| Json::Str(iso(d)))
}

/// A price or other i32 for a detail, null for NA.
pub fn int(value: Option<i32>) -> Json {
    value.map_or(Json::Null, |v| Json::Int(i64::from(v)))
}
