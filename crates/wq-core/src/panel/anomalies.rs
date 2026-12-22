//! The anomalous cells of a panel (wequant/panel/anomalies.py): the data_issues rows that taint a (date, code) cell a
//! run reads, classed by wq_store::issue_kinds; a day that is not a trading day counts on the next one.

use std::collections::{BTreeSet, HashMap};

use wq_store::Store;
use wq_store::date::parse_iso;
use wq_store::issue_kinds::{APP_ISSUE_KINDS, Anomaly, IssueLevel, LEVELS, NOT_ANOMALOUS_ACTIONS, issue_kind};
use wq_store::pytext::repr_str;

use super::error::{PanelError, Result};

/// The classes whose cells a panel reads as a day without data when their level is excluded.
pub const EXCLUDABLE: [Anomaly; 5] = [
    Anomaly::Price,
    Anomaly::Volume,
    Anomaly::Bar,
    Anomaly::Limits,
    Anomaly::Status,
];
/// The tables whose rows can mark an anomaly.
const TABLES: [&str; 3] = ["bars", "adj_factor", "daily_status"];

/// One anomalous cell (a row of Python's ANOMALIES).
#[derive(Clone, Debug, PartialEq)]
pub struct AnomalyCell {
    /// The panel's row and column of the cell.
    pub row: usize,
    pub col: usize,
    /// The panel's day of the row.
    pub date: i32,
    pub code: String,
    pub kind: String,
    pub class: Anomaly,
    pub level: IssueLevel,
    /// The panel reads the cell's day as missing data.
    pub excluded: bool,
}

/// The levels a panel reads as missing, in LEVELS' order; Python's ValueError for one that is not a level.
pub fn exclusion(exclude: &[&str]) -> Result<Vec<&'static str>> {
    let unknown: BTreeSet<&str> = exclude
        .iter()
        .copied()
        .filter(|level| !LEVELS.contains(level))
        .collect();
    if !unknown.is_empty() {
        let listed: Vec<String> = unknown.iter().map(|level| repr_str(level)).collect();
        let levels: Vec<String> = LEVELS.iter().map(|level| repr_str(level)).collect();
        return Err(PanelError::Invalid(format!(
            "[{}] are not anomaly levels ({})",
            listed.join(", "),
            levels.join(", ")
        )));
    }
    Ok(LEVELS.into_iter().filter(|level| exclude.contains(level)).collect())
}

/// The anomalous cells on the grid of dates × codes, sorted by row, column and kind; excluded where the level is
/// in excluded and the class one a missing day removes. Python's ValueError for a row of an anomaly table, in the
/// panel's days, whose kind is not classified: unknown, or one of wequant's that marks no anomaly. A kind only the
/// App records that marks no anomaly marks no cell.
pub fn cells(store: &Store, dates: &[i32], codes: &[String], excluded: &[&str]) -> Result<Vec<AnomalyCell>> {
    let (first, last) = (dates[0], dates[dates.len() - 1]);
    let mut rows = Vec::new();
    for issue in store.issues()? {
        let Some(day) = parse_iso(&issue.date) else {
            let (code, date) = (&issue.code, repr_str(&issue.date));
            let message = format!("data_issues row of {code} has the date {date}, which is no date");
            return Err(PanelError::Invalid(message));
        };
        let anomalous =
            TABLES.contains(&issue.table.as_str()) && !NOT_ANOMALOUS_ACTIONS.contains(&issue.action.as_str());
        if anomalous && (first..=last).contains(&day) {
            rows.push((issue, day));
        }
    }
    let unknown: BTreeSet<&str> = rows
        .iter()
        .map(|(issue, _)| issue.kind.as_str())
        .filter(|&kind| issue_kind(kind).is_none_or(|k| k.anomaly.is_none() && !is_app_kind(kind)))
        .collect();
    if !unknown.is_empty() {
        let listed: Vec<String> = unknown.iter().map(|kind| repr_str(kind)).collect();
        return Err(PanelError::Invalid(format!(
            "data_issues has anomaly rows of kinds ISSUE_KINDS does not classify: [{}]",
            listed.join(", ")
        )));
    }
    let columns: HashMap<&str, usize> = codes
        .iter()
        .enumerate()
        .map(|(col, code)| (code.as_str(), col))
        .collect();
    let mut found = Vec::new();
    for (issue, day) in rows {
        let kind = issue_kind(&issue.kind).expect("classified above");
        let (Some(class), Some(&col)) = (kind.anomaly, columns.get(issue.code.as_str())) else {
            continue;
        };
        let row = dates.partition_point(|&d| d < day);
        let level = kind.level.name().expect("a kind with a class has a level");
        found.push(AnomalyCell {
            row,
            col,
            date: dates[row],
            code: issue.code,
            kind: issue.kind,
            class,
            level: kind.level,
            excluded: excluded.contains(&level) && EXCLUDABLE.contains(&class),
        });
    }
    found.sort_by(|a, b| (a.row, a.col, &a.kind).cmp(&(b.row, b.col, &b.kind)));
    Ok(found)
}

fn is_app_kind(kind: &str) -> bool {
    APP_ISSUE_KINDS.iter().any(|k| k.kind == kind)
}
