//! The inputs of the derivations as a version of a data directory holds them.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use wq_rules::Board;
use wq_store::date::parse_iso;
use wq_store::roles::Issue;
use wq_store::{Error, GridElement, Matrix, Result, Security, Store};

use super::overrides::Loaded;
use super::{Cell, Inputs, Listed};

/// data_issues rows that drop a bar, and those that void a day's limits (wequant.rules.check).
const DROPPED: (&str, &str) = ("bars", "row_dropped");
const VOIDED: (&str, &str) = ("limit_breach", "limits_voided");
/// The kind of the row that says one of the user's own stocks does not go on with BaoStock's days.
pub(crate) const NOT_JOINED: &str = "own_not_joined";

impl Inputs {
    /// The raw parts of an open version: its calendar, securities, the six raw grids it derives from, from
    /// data_issues the dropped bars, the voided limits and the stocks not joined, and the overrides of its codes.
    pub fn read(store: &Store, overrides: &Loaded) -> Result<Inputs> {
        let calendar = store.calendar().to_vec();
        let securities: Vec<Option<Listed>> = store
            .securities()?
            .iter()
            .map(|s| s.as_ref().map(listed).transpose())
            .collect::<Result<_>>()?;
        let issues = store.issues()?;
        let (dropped, voided) = issue_cells(&calendar, store.codes(), &securities, &issues)?;
        Ok(Inputs {
            dropped,
            voided,
            not_joined: not_joined(store.codes(), &issues),
            close: grid(store, "close")?,
            high: grid(store, "high")?,
            low: grid(store, "low")?,
            preclose: grid(store, "preclose")?,
            tradestatus: grid(store, "tradestatus")?,
            st: grid(store, "st")?,
            calendar,
            securities,
            overrides: overrides.columns(store.codes()),
        })
    }
}

fn grid<T: GridElement>(store: &Store, name: &str) -> Result<Matrix<T>> {
    store.field::<T>(name)?.matrix(0..store.calendar().len())
}

/// The dropped bars and the voided limits among issues, as cells of the codes securities holds.
pub(crate) fn issue_cells(
    calendar: &[i32],
    codes: &[String],
    securities: &[Option<Listed>],
    issues: &[Issue],
) -> Result<(Vec<Cell>, Vec<Cell>)> {
    let cells = Cells::new(calendar, codes, securities);
    Ok((
        cells.of(issues, |i| (i.table.as_str(), i.action.as_str()) == DROPPED, true)?,
        cells.of(issues, |i| (i.kind.as_str(), i.action.as_str()) == VOIDED, false)?,
    ))
}

/// The columns of the stocks that issues say were not joined.
pub(crate) fn not_joined(codes: &[String], issues: &[Issue]) -> HashSet<usize> {
    let rows = issues.iter().filter(|issue| issue.kind == NOT_JOINED);
    let stocks: HashSet<&str> = rows.map(|issue| issue.code.as_str()).collect();
    let columns = codes.iter().enumerate();
    columns
        .filter(|(_, code)| stocks.contains(code.as_str()))
        .map(|(col, _)| col)
        .collect()
}

/// What the derivations read of a security.
pub(crate) fn listed(security: &Security) -> Result<Listed> {
    let date = |text: &str| parse_iso(text).ok_or_else(|| bad(&format!("{}: date {text:?}", security.code)));
    let optional = |text: &Option<String>| text.as_deref().map(date).transpose();
    Ok(Listed {
        exchange: security.exchange.clone(),
        board: Board::parse(&security.board),
        first_date: date(&security.first_date)?,
        last_date: date(&security.last_date)?,
        list_date: optional(&security.list_date)?,
        delist_date: optional(&security.delist_date)?,
        name: security.name.clone(),
    })
}

fn bad(message: &str) -> Error {
    Error::Format {
        path: Path::new("meta/securities").to_path_buf(),
        message: message.to_string(),
    }
}

/// The cells of the codes a version holds.
struct Cells<'a> {
    calendar: &'a [i32],
    columns: HashMap<&'a str, usize>,
}

impl<'a> Cells<'a> {
    fn new(calendar: &'a [i32], codes: &'a [String], securities: &[Option<Listed>]) -> Cells<'a> {
        let held = codes.iter().enumerate().filter(|(col, _)| securities[*col].is_some());
        Cells {
            calendar,
            columns: held.map(|(col, code)| (code.as_str(), col)).collect(),
        }
    }

    /// The cells of the issues that pass keep, for codes the version holds. A day off the calendar is an error when
    /// strict (a dropped bar must be a trading day: Python's grid placement refuses it), else skipped (a void joins
    /// the bars on code and day and matches none).
    fn of(&self, issues: &[Issue], keep: impl Fn(&Issue) -> bool, strict: bool) -> Result<Vec<Cell>> {
        let mut found = Vec::new();
        for issue in issues.iter().filter(|i| keep(i)) {
            let Some(&col) = self.columns.get(issue.code.as_str()) else {
                continue;
            };
            let day = parse_iso(&issue.date);
            match day.and_then(|d| self.calendar.binary_search(&d).ok()) {
                Some(row) => found.push((row, col)),
                None if strict => {
                    return Err(Error::Format {
                        path: Path::new("issues").to_path_buf(),
                        message: format!("{} {} {}: not a trading day", issue.kind, issue.code, issue.date),
                    });
                }
                None => {}
            }
        }
        Ok(found)
    }
}
