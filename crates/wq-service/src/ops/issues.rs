//! data issues (wequant/service/issues.py): the rows the imports dropped, changed or flagged, as the version records
//! them.

use std::collections::BTreeMap;

use wq_store::roles::Issue;

use super::data::{open, reading, within};
use super::homes::home;
use crate::Context;
use crate::models::{IssueCount, IssueRow, Issues, IssuesRequest};
use crate::operations::Answer;
use crate::types::Date;

/// The version's rows that match every given filter, in the order it keeps them: by table, code, date and kind.
pub fn data_issues(request: IssuesRequest, context: &Context) -> Answer<Issues> {
    let (home, _) = home(context)?;
    let store = open(&home, request.data_version)?;
    let is_asked = |row: &IssueRow| {
        request.table.as_ref().is_none_or(|table| *table == row.table)
            && request.kind.as_ref().is_none_or(|kind| *kind == row.kind)
            && request.codes.as_ref().is_none_or(|codes| codes.contains(&row.code))
            && within(row.date, request.start, request.end)
    };
    let rows = reading(&home, &store, |store| {
        store
            .issues()?
            .into_iter()
            .map(row)
            .collect::<wq_store::Result<Vec<_>>>()
    })?;
    let mut rows: Vec<IssueRow> = rows.into_iter().filter(is_asked).collect();
    let (total, counts) = (rows.len() as i64, counts(&rows));
    rows.truncate(usize::try_from(request.limit).unwrap_or(usize::MAX));
    Ok(Issues {
        data_version: store.id() as i64,
        data_version_name: store.doc().name.clone(),
        total,
        counts,
        rows,
    })
}

/// The rows of each table, kind and action, in that order.
fn counts(rows: &[IssueRow]) -> Vec<IssueCount> {
    let mut found: BTreeMap<(&str, &str, &str), i64> = BTreeMap::new();
    for row in rows {
        *found.entry((&row.table, &row.kind, &row.action)).or_default() += 1;
    }
    let counts = found.into_iter().map(|((table, kind, action), rows)| IssueCount {
        table: table.to_string(),
        kind: kind.to_string(),
        action: action.to_string(),
        rows,
    });
    counts.collect()
}

fn row(issue: Issue) -> wq_store::Result<IssueRow> {
    let invalid = || wq_store::Error::Invalid(format!("data_issues: {} is not a date", issue.date));
    Ok(IssueRow {
        date: Date::parse(&issue.date).ok_or_else(invalid)?,
        table: issue.table,
        code: issue.code,
        kind: issue.kind,
        action: issue.action,
        detail: issue.detail,
        source: issue.source,
    })
}
