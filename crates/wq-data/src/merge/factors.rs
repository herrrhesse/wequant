//! Back-adjustment factors after the merge (wequant.data.merge.factors, assemble.adj_factor_table and
//! audit.audit_events): each factor code's rows as BaoStock publishes them, checked, laid on its data span, and its
//! events held against the version's.

use std::collections::{BTreeMap, HashMap};

use wq_source::Table;
use wq_store::pytext::{Json, dumps, round_places};
use wq_store::roles::Issue;

use super::audit::in_force;
use super::codes::{is_beijing, to_baostock};
use super::error::Stop;
use super::flags::{self, Check};
use super::issues::{day, issue, quoted};
use super::securities::Spans;

/// The fields query_adjust_factor and query_daily_adjust_factor ask for, in their order.
pub const FIELDS: [&str; 5] = [
    "code",
    "dividOperateDate",
    "foreAdjustFactor",
    "backAdjustFactor",
    "adjustFactor",
];
const STEP_RTOL: f64 = 1e-3; // the seed's ratios come from adjclose rounded to 0.01 元

/// Each column's (ex_date, factor) rows, ex_date ascending.
pub type Factors = Vec<Vec<(i32, f64)>>;

/// What the merge needs to know of the version around the factors.
pub struct Around<'a> {
    pub axis: &'a [String],
    pub spans: &'a Spans,
    pub calendar: &'a [i32],
    /// Each column's bar rows after the merge.
    pub bar_rows: &'a [Vec<usize>],
    /// The last own bar of each column of the user's own data that BaoStock's days go on from.
    pub own: &'a HashMap<usize, i32>,
}

/// The factor tables a merge reads: each factor code's own, and each merged day's (none in a first build).
#[derive(Clone, Copy)]
pub struct Published<'a> {
    pub own: &'a BTreeMap<String, Table>,
    pub daily: &'a BTreeMap<i32, Table>,
}

/// The factors after the merge and their issues (factor_unusable, and the events BaoStock adds, drops or changes).
pub fn merge(
    base: &Factors,
    raw: Published,
    factor_codes: &[String],
    around: &Around,
    last_day: i32,
    source: &str,
) -> Result<(Factors, Vec<Issue>), Stop> {
    check_fields(raw, factor_codes)?;
    let column: HashMap<&str, usize> = around
        .axis
        .iter()
        .enumerate()
        .map(|(c, code)| (code.as_str(), c))
        .collect();
    let mut issues = Vec::new();
    let mut rebuilt: BTreeMap<usize, Vec<(i32, f64)>> = BTreeMap::new();
    for code in factor_codes {
        let col = column.get(code.as_str()).copied();
        let published = published(code, raw).map_err(|(check, texts)| {
            let detail = quoted(check, &texts);
            issue(
                "adj_factor",
                code,
                last_day,
                check.kind,
                "stored_kept",
                Some(detail),
                source,
            )
        });
        match (published, col) {
            (Ok(rows), Some(col)) => drop(rebuilt.insert(col, rows)),
            (Ok(_), None) => {}
            (Err(problem), col) => {
                issues.push(problem);
                if let Some(col) = col.filter(|&c| base.get(c).is_none_or(Vec::is_empty) && !is_beijing(code)) {
                    rebuilt.insert(col, Vec::new()); // a new stock: its first day at 1.0, like one without events
                }
            }
        }
    }
    let factors: Factors = (0..around.axis.len())
        .map(|col| {
            laid(
                base.get(col).map_or(&[][..], Vec::as_slice),
                rebuilt.get(&col),
                col,
                around,
            )
        })
        .collect();
    for &col in rebuilt.keys() {
        let dates: Vec<i32> = around.bar_rows[col].iter().map(|&r| around.calendar[r]).collect();
        let old = events(base.get(col).map_or(&[][..], Vec::as_slice), &dates);
        issues.extend(audit(&around.axis[col], &events(&factors[col], &dates), &old, source));
    }
    Ok((factors, issues))
}

/// A Stop when a factor table's fields are not the query's: the daily tables, then each factor code's own (a
/// Beijing code's is never read).
fn check_fields(raw: Published, factor_codes: &[String]) -> Result<(), Stop> {
    let daily = raw.daily.values().map(|t| ("当日复权因子", t));
    let own = factor_codes.iter().filter(|c| !is_beijing(c));
    let own = own.filter_map(|c| raw.own.get(c).map(|t| (c.as_str(), t)));
    daily
        .chain(own)
        .try_for_each(|(name, table)| check_factors(name, table))
}

/// A Stop when the fields of a factor table are not the query's; name is whose it is.
pub fn check_factors(name: &str, table: &Table) -> Result<(), Stop> {
    if table.fields == FIELDS && table.rows.iter().all(|row| row.len() == FIELDS.len()) {
        return Ok(());
    }
    Err(Stop::Fields {
        table: format!("{name} 的复权因子"),
        found: table.fields.clone(),
    })
}

/// The check a factor code fails, and the texts its detail quotes.
pub type Problem<'a> = (&'static Check, Vec<&'a str>);

/// One code's (ex_date, factor) rows as published, ex_date ascending: its factor table's rows, then its rows in the
/// daily factor tables; else the first problem, as the check and the texts its detail quotes.
pub fn published<'a>(code: &str, raw: Published<'a>) -> Result<Vec<(i32, f64)>, Problem<'a>> {
    if is_beijing(code) {
        return Err((&flags::FACTOR_BEIJING, vec![]));
    }
    let own = raw.own.get(code).ok_or((&flags::FACTOR_MISSING, vec![]))?;
    let wanted = to_baostock(code);
    let daily = raw
        .daily
        .values()
        .flat_map(|t| t.rows.iter().filter(|row| row[0] == wanted));
    let mut rows = Vec::new();
    for row in own.rows.iter().chain(daily) {
        let (text, date, factor) = (row[0].as_str(), row[1].as_str(), row[3].as_str());
        if text != wanted {
            return Err((&flags::FACTOR_CODE, vec![text]));
        }
        let Some(ex_date) = ex_date(date) else {
            return Err((&flags::FACTOR_EX_DATE, vec![date]));
        };
        let Some(value) = factor_value(factor) else {
            return Err((&flags::FACTOR_VALUE, vec![date, factor]));
        };
        rows.push((ex_date, value, date));
    }
    let mut seen: BTreeMap<i32, (usize, f64, bool)> = BTreeMap::new(); // first row, its factor, clashing
    for (i, &(ex_date, value, _)) in rows.iter().enumerate() {
        let entry = seen.entry(ex_date).or_insert((i, value, false));
        entry.2 |= entry.1 != value;
    }
    if let Some(&(i, ..)) = seen.values().filter(|e| e.2).min_by_key(|e| e.0) {
        return Err((&flags::FACTOR_CLASH, vec![rows[i].2]));
    }
    Ok(seen
        .into_iter()
        .map(|(ex_date, (_, value, _))| (ex_date, value))
        .collect())
}

/// A factor code's rows laid on its data span, or the version's rows kept with the first moved back to the span's
/// first day; a Beijing column's rows as they are, a column without a span none.
fn laid(old: &[(i32, f64)], rebuilt: Option<&Vec<(i32, f64)>>, col: usize, around: &Around) -> Vec<(i32, f64)> {
    if is_beijing(&around.axis[col]) {
        return old.to_vec();
    }
    let Some((first, _)) = around.spans[col] else {
        return Vec::new();
    };
    let first = around.calendar[first];
    match rebuilt {
        Some(rows) => match around.own.get(&col) {
            Some(&end) => joined(old, rows, end),
            None => normalized(rows, first),
        },
        None => {
            let mut rows = old.to_vec();
            if let Some(head) = rows.first_mut().filter(|head| first < head.0) {
                head.0 = first;
            }
            rows
        }
    }
}

/// The user's own rows up to the day of the last own bar, then BaoStock's later events, scaled so that both have the
/// same factor on that day.
fn joined(own: &[(i32, f64)], rows: &[(i32, f64)], end: i32) -> Vec<(i32, f64)> {
    let scale = in_force(own, end).0 / in_force(rows, end).0;
    let later = rows.iter().filter(|row| row.0 > end);
    let own = own.iter().copied().filter(|row| row.0 <= end);
    own.chain(later.map(|&(ex_date, factor)| (ex_date, factor * scale)))
        .collect()
}

/// One row at first with the factor then in force (1.0 before any event), then each later event.
fn normalized(rows: &[(i32, f64)], first: i32) -> Vec<(i32, f64)> {
    let in_force = rows.iter().rev().find(|r| r.0 <= first).map_or(1.0, |r| r.1);
    let later = rows.iter().copied().filter(|r| r.0 > first);
    std::iter::once((first, in_force)).chain(later).collect()
}

/// An event mapped to the first bar on or after its ex_date (wequant.data.merge.factors.events).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Event {
    day: i32,
    ex_date: i32,
    factor: f64,
    step: f64,
}

/// The events after a code's first row, those mapped to one bar merged (last ex_date and factor, step from the factor
/// in force before the first); events after the last bar left out.
fn events(rows: &[(i32, f64)], bar_dates: &[i32]) -> Vec<Event> {
    let mut found: Vec<(i32, i32, f64, f64)> = Vec::new(); // day, ex_date, factor, before
    for pair in rows.windows(2) {
        let (before, (ex_date, factor)) = (pair[0].1, pair[1]);
        let Some(&day) = bar_dates.get(bar_dates.partition_point(|&d| d < ex_date)) else {
            break;
        };
        match found.last_mut().filter(|e| e.0 == day) {
            Some(event) => (event.1, event.2) = (ex_date, factor),
            None => found.push((day, ex_date, factor, before)),
        }
    }
    found
        .into_iter()
        .map(|(day, ex_date, factor, before)| Event {
            day,
            ex_date,
            factor,
            step: factor / before,
        })
        .collect()
}

/// What a factor table of today lacks of the version's events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Loss {
    Nothing,
    /// Events that never were, by the bars: the previous close is the close of the bar before.
    Disproved,
    /// An event the bars do not disprove, or the table cannot be used.
    Unexplained,
}

/// A bar of a stock.
pub struct Traded {
    pub day: i32,
    pub close: i32,
    /// The previous close, where the source gave it.
    pub preclose: Option<i32>,
}

/// What a code's table lacks of old, the version's rows of it.
pub fn loss(code: &str, old: &[(i32, f64)], table: &Table, bars: &[Traded]) -> Loss {
    let (own, daily) = (BTreeMap::from([(code.to_string(), table.clone())]), BTreeMap::new());
    let published = published(
        code,
        Published {
            own: &own,
            daily: &daily,
        },
    );
    let (Ok(rows), Some(first)) = (published, bars.first()) else {
        return Loss::Unexplained;
    };
    let dates: Vec<i32> = bars.iter().map(|bar| bar.day).collect();
    let new = events(&normalized(&rows, first.day), &dates);
    let old = events(old, &dates);
    let mut lost = old.iter().filter(|e| !new.iter().any(|n| n.day == e.day)).peekable();
    if lost.peek().is_none() {
        return Loss::Nothing;
    }
    let is_disproved = |e: &Event| {
        let at = dates.partition_point(|&day| day < e.day);
        at > 0 && bars[at].preclose == Some(bars[at - 1].close)
    };
    match lost.all(is_disproved) {
        true => Loss::Disproved,
        false => Loss::Unexplained,
    }
}

/// event_unconfirmed for the version's events BaoStock lacks, event_added for BaoStock's new ones, step_mismatch
/// where both have one and the steps part by more than STEP_RTOL.
fn audit(code: &str, new: &[Event], old: &[Event], source: &str) -> Vec<Issue> {
    let step = |s: f64| Json::Float(round_places(s, 6));
    let event = |e: &Event| {
        dumps(&[
            ("ex_date", day(Some(e.ex_date))),
            ("factor", Json::Float(e.factor)),
            ("step", step(e.step)),
        ])
    };
    let row = |e: &Event, kind: &str, action: &str, detail: String| {
        issue("adj_factor", code, e.day, kind, action, Some(detail), source)
    };
    let mut issues = Vec::new();
    for e in old.iter().filter(|e| !new.iter().any(|n| n.day == e.day)) {
        issues.push(row(e, "event_unconfirmed", "event_dropped", event(e)));
    }
    for e in new {
        match old.iter().find(|o| o.day == e.day) {
            None => issues.push(row(e, "event_added", "event_added", event(e))),
            Some(o) if (e.step / o.step - 1.0).abs() > STEP_RTOL => {
                let detail = dumps(&[
                    ("ex_date", day(Some(e.ex_date))),
                    ("step", step(e.step)),
                    ("store_ex_date", day(Some(o.ex_date))),
                    ("store_step", step(o.step)),
                ]);
                issues.push(row(e, "step_mismatch", "value_replaced", detail));
            }
            Some(_) => {}
        }
    }
    issues
}

/// YYYY-MM-DD of a real day.
pub fn ex_date(text: &str) -> Option<i32> {
    let digits = text
        .bytes()
        .enumerate()
        .all(|(i, b)| matches!(i, 4 | 7) || b.is_ascii_digit());
    digits.then(|| wq_store::date::parse_iso(text)).flatten()
}

/// ^[0-9]+([.][0-9]+)?$ and positive.
fn factor_value(text: &str) -> Option<f64> {
    let well_formed = !text.is_empty() && super::snapshot::number_text(text);
    well_formed
        .then(|| text.parse::<f64>().ok())
        .flatten()
        .filter(|&v| v > 0.0)
}
