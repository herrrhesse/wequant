//! Stock names and official listing and delisting dates from BaoStock's stock_basic (wequant.data.names): each held
//! SH/SZ stock it lists takes its listing and delisting dates (an empty delisting date: listed again) and its name
//! when it gives one. A held stock whose row has a date that is no date, or which is listed twice with different
//! rows, keeps its stored values (basic_malformed / stored_kept); rows of codes the version does not hold are not read.

use std::collections::{BTreeMap, HashMap};

use wq_source::Table;
use wq_store::Security;
use wq_store::date::iso;
use wq_store::roles::Issue;

use super::codes::from_baostock;
use super::factors::ex_date;
use super::flags::{self, Check};
use super::issues::{issue, quoted};
use super::own;

/// query_stock_basic's fields.
pub const FIELDS: [&str; 6] = ["code", "code_name", "ipoDate", "outDate", "type", "status"];
/// The type of a stock; the others are indexes, funds and bonds.
pub const STOCK_TYPE: &str = "1";

/// Apply stock_basic to the securities of the axis; the issues of the stocks it could not apply to.
pub fn apply(
    securities: &mut [Option<Security>],
    axis: &[String],
    basic: &Table,
    day: i32,
    source: &str,
) -> Vec<Issue> {
    let column: HashMap<&str, usize> = axis.iter().enumerate().map(|(c, code)| (code.as_str(), c)).collect();
    let mut by_code: BTreeMap<String, Vec<&Vec<String>>> = BTreeMap::new();
    for row in basic.rows.iter().filter(|row| row[4] == STOCK_TYPE) {
        if let Some(code) = from_baostock(&row[0]) {
            by_code.entry(code).or_default().push(row);
        }
    }
    let mut issues = Vec::new();
    for (code, rows) in by_code {
        let Some(security) = column.get(code.as_str()).and_then(|&col| securities[col].as_mut()) else {
            continue;
        };
        let record = |check: &Check, texts: &[&str]| {
            let detail = quoted(check, texts);
            issue(
                "securities",
                &code,
                day,
                check.kind,
                "stored_kept",
                Some(detail),
                source,
            )
        };
        let row = rows[0];
        if rows.iter().any(|r| *r != row) {
            issues.push(record(&flags::BASIC_UNIQUE, &[]));
            continue;
        }
        let (Some(list_date), Some(delist_date)) = (date(&row[2]), date(&row[3])) else {
            issues.push(record(&flags::BASIC_DATE, &[&row[2], &row[3]]));
            continue;
        };
        if !row[1].is_empty() {
            security.name = Some(row[1].clone());
        }
        if own::is_own(security) {
            security.list_date = security.list_date.take().or(list_date); // the user's own stays
            security.delist_date = security.delist_date.take().or(delist_date);
            continue;
        }
        (security.list_date, security.delist_date) = (list_date, delist_date);
    }
    issues
}

/// An ISO date, None for empty text; the outer None when the text is no date.
fn date(text: &str) -> Option<Option<String>> {
    if text.is_empty() {
        return Some(None);
    }
    ex_date(text).map(|day| Some(iso(day)))
}
