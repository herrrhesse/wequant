//! meta/securities after the merge (wequant.data.merge.assemble.securities_table): each SH/SZ code's data span from
//! its bars, new codes added, codes left without a bar removed. Beijing codes stay as they are.

use wq_store::Security;
use wq_store::date::{iso, parse_iso};
use wq_store::pytext::{Json, dumps};
use wq_store::roles::Issue;

use super::codes::{board, exchange, is_beijing};
use super::issues::issue;

/// First and last row with a bar of each column; None for a Beijing column or one without a bar.
pub type Spans = Vec<Option<(usize, usize)>>;

/// The securities of the axis, and a no_bars row for each code removed.
pub fn securities(
    base: &[Option<Security>],
    axis: &[String],
    spans: &Spans,
    calendar: &[i32],
    source: &str,
) -> (Vec<Option<Security>>, Vec<Issue>) {
    let mut issues = Vec::new();
    let table = axis
        .iter()
        .enumerate()
        .map(|(col, code)| {
            let old = base.get(col).cloned().flatten();
            if is_beijing(code) {
                return old;
            }
            match (spans[col], old) {
                (Some((first, last)), old) => Some(spanned(old, code, calendar[first], calendar[last], source)),
                (None, Some(old)) => {
                    let detail = dumps(&[("first_date", Json::Str(old.first_date.clone()))]);
                    let day = parse_iso(&old.last_date).expect("a stored last_date");
                    issues.push(issue(
                        "securities",
                        code,
                        day,
                        "no_bars",
                        "security_removed",
                        Some(detail),
                        source,
                    ));
                    None
                }
                (None, None) => None,
            }
        })
        .collect();
    (table, issues)
}

/// A security with its data span; a new one without a name or listing dates.
pub(super) fn spanned(old: Option<Security>, code: &str, first: i32, last: i32, source: &str) -> Security {
    let security = old.unwrap_or_else(|| Security {
        code: code.into(),
        exchange: exchange(code).into(),
        board: board(code).expect("a stock code").name().into(),
        first_date: String::new(),
        last_date: String::new(),
        list_date: None,
        delist_date: None,
        name: None,
        source: source.into(),
        delisting_days: 0,
        list_days_bound: false,
        delisting: None,
    });
    Security {
        first_date: iso(first),
        last_date: iso(last),
        ..security
    }
}
