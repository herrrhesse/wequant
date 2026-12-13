//! Index member spans from BaoStock's member lists (wequant.data.members.member_rows): a list dated L names the
//! members from L on, so a merge grows the spans current on the version's last day and starts spans for new members.
//! An empty list leaves the index's spans as they are. A code in the list that is no stock is left out
//! (invalid_member_code / span_dropped, once per code); a list with a date that is no date is not used
//! (members_unusable / spans_kept).

use std::collections::{BTreeSet, HashSet};

use wq_source::Table;
use wq_store::roles::Issue;
use wq_store::{Code, TableData, code_bytes, code_str};

use super::codes::{board, from_baostock};
use super::factors::ex_date;
use super::flags::{self, Check};
use super::issues::{issue, quoted};

/// The member queries' fields (query_hs300_stocks, query_zz500_stocks).
pub const FIELDS: [&str; 3] = ["updateDate", "code", "code_name"];

/// The index code an index's spans carry, where it differs (wequant.data.indexes.STORED_AS).
const STORED_AS: [(&str, &str); 1] = [("000300.SH", "399300.SZ")];

/// One span of meta/members: the index's code as stored, the member, its first and last day.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Span {
    pub index: String,
    pub code: String,
    pub start: i32,
    pub end: i32,
}

/// The spans after merging days (after the version's last day, before) with one index's member list; the issues of
/// the list. Spans of other indexes pass through.
pub fn merge(
    spans: Vec<Span>,
    index: &str,
    list: &Table,
    (before, days): (i32, &[i32]),
    seen: &mut HashSet<String>,
    source: &str,
) -> (Vec<Span>, Vec<Issue>) {
    let last = *days.last().expect("days to merge");
    let record = |check: &Check, code: &str, texts: &[&str]| {
        let action = if check.kind == "members_unusable" {
            "spans_kept"
        } else {
            "span_dropped"
        };
        let table = "index_members";
        issue(
            table,
            code,
            last,
            check.kind,
            action,
            Some(quoted(check, texts)),
            source,
        )
    };
    if list.rows.is_empty() {
        return (spans, Vec::new());
    }
    if let Some(row) = list.rows.iter().find(|row| ex_date(&row[0]).is_none()) {
        return (spans, vec![record(&flags::MEMBERS_DATE, index, &[&row[0]])]);
    }
    let listed = list
        .rows
        .iter()
        .filter_map(|row| ex_date(&row[0]))
        .max()
        .expect("a dated row");
    let mut issues = Vec::new();
    let mut members = BTreeSet::new();
    for text in list.rows.iter().map(|row| row[1].as_str()) {
        match from_baostock(text).filter(|code| board(code).is_some()) {
            Some(code) => {
                members.insert(code);
            }
            None if seen.insert(text.to_string()) => issues.push(record(&flags::MEMBER_CODE, text, &[text])),
            None => {}
        }
    }
    (grown(spans, stored_as(index), &members, listed, before, days), issues)
}

/// member_rows applied: a span of the index current on before grows to the last day while its code stays a member,
/// and to the last day before listed once it left; a new member's span starts on the first of the days on or after
/// listed.
fn grown(
    mut spans: Vec<Span>,
    index: &str,
    members: &BTreeSet<String>,
    listed: i32,
    before: i32,
    days: &[i32],
) -> Vec<Span> {
    let listed = listed.min(*days.last().expect("days to merge"));
    let last = days[days.len() - 1];
    let first = *days.iter().find(|&&d| d >= listed).expect("a day on or after listed");
    let left = days.iter().rev().find(|&&d| d < listed).copied().unwrap_or(before);
    let mut current = HashSet::new();
    for span in spans.iter_mut().filter(|s| s.index == index && s.end == before) {
        current.insert(span.code.clone());
        span.end = if members.contains(&span.code) { last } else { left };
    }
    let new = members.iter().filter(|code| !current.contains(*code));
    spans.extend(new.map(|code| Span {
        index: index.to_string(),
        code: code.clone(),
        start: first,
        end: last,
    }));
    spans.sort();
    spans
}

fn stored_as(index: &str) -> &str {
    STORED_AS
        .iter()
        .find(|(i, _)| *i == index)
        .map_or(index, |(_, stored)| stored)
}

/// The version's meta/members.
pub fn stored(store: &wq_store::Store) -> wq_store::Result<Vec<Span>> {
    let table = store.table(wq_store::fields::MEMBERS.role)?;
    let (index, code) = (table.column::<Code>("index")?, table.column::<Code>("code")?);
    let (start, end) = (table.column::<i32>("start")?, table.column::<i32>("end")?);
    Ok((0..table.rows())
        .map(|i| Span {
            index: code_str(&index[i]).to_string(),
            code: code_str(&code[i]).to_string(),
            start: start[i],
            end: end[i],
        })
        .collect())
}

/// meta/members of the spans, in their order.
pub fn table(spans: &[Span]) -> wq_store::Result<TableData> {
    let codes = |pick: fn(&Span) -> &str| -> wq_store::Result<Vec<Code>> {
        spans
            .iter()
            .map(|s| code_bytes(pick(s)).ok_or_else(|| wq_store::Error::Invalid(format!("member code {:?}", pick(s)))))
            .collect()
    };
    TableData::new(spans.len())
        .column("index", &codes(|s| &s.index)?)?
        .column("code", &codes(|s| &s.code)?)?
        .column("start", &spans.iter().map(|s| s.start).collect::<Vec<_>>())?
        .column("end", &spans.iter().map(|s| s.end).collect::<Vec<_>>())
}
