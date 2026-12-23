//! Index member spans from BaoStock's member lists (wequant.data.members.member_rows): a list dated L names the
//! members from L on, so a merge grows the spans current on the version's last day and starts spans for new members.
//! An empty list leaves the index's spans as they are. A code in the list that is no stock is left out
//! (invalid_member_code / span_dropped, once per code); a list with a date that is no date is not used
//! (members_unusable / spans_kept). A first build has the lists of many days, and the spans they give.

use std::collections::{BTreeMap, BTreeSet, HashSet};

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
    let mut issues = Vec::new();
    let last = *days.last().expect("days to merge");
    let spans = match read(index, list, last, seen, source, &mut issues) {
        Some((listed, members)) => grown(spans, stored_as(index), &members, listed, before, days),
        None => spans,
    };
    (spans, issues)
}

/// The spans over days that the member lists of each index give, asked for as of some of the days
/// (wequant.data.members.spans_from_lists): on each day the members are those of the list with the latest date on or
/// before it, a list dated after the day it was asked for counting from that day; the lists' issues.
pub fn from_lists(
    lists: &BTreeMap<String, BTreeMap<i32, Table>>,
    days: &[i32],
    source: &str,
) -> (Vec<Span>, Vec<Issue>) {
    let (mut spans, mut issues, mut seen) = (Vec::new(), Vec::new(), HashSet::new());
    for (index, asked) in lists {
        let mut dated: BTreeMap<i32, BTreeSet<String>> = BTreeMap::new();
        for (&day, list) in asked {
            if let Some((listed, members)) = read(index, list, day, &mut seen, source, &mut issues) {
                dated.insert(listed.min(day), members);
            }
        }
        spans.extend(over(stored_as(index), &dated, days));
    }
    spans.sort();
    (spans, issues)
}

/// The spans of index over days, dated holding each list by the day it counts from.
fn over(index: &str, dated: &BTreeMap<i32, BTreeSet<String>>, days: &[i32]) -> Vec<Span> {
    let span = |code: String, start: i32, end: i32| Span {
        index: index.to_string(),
        code,
        start,
        end,
    };
    let mut spans = Vec::new();
    let mut open: BTreeMap<String, i32> = BTreeMap::new(); // each member's first day
    let from: Vec<usize> = dated.keys().map(|&day| days.partition_point(|&d| d < day)).collect();
    for (at, members) in dated.values().enumerate() {
        let until = from.get(at + 1).copied().unwrap_or(days.len());
        if from[at] == until {
            continue; // the next list counts from the same day on
        }
        let (stay, left): (BTreeMap<_, _>, BTreeMap<_, _>) = open.into_iter().partition(|(c, _)| members.contains(c));
        spans.extend(left.into_iter().map(|(c, start)| span(c, start, days[from[at] - 1])));
        open = stay;
        for code in members {
            open.entry(code.clone()).or_insert(days[from[at]]);
        }
    }
    let end = days.last().copied().unwrap_or_default();
    spans.extend(open.into_iter().map(|(c, start)| span(c, start, end)));
    spans
}

/// Spans cut at last, the data's last day; those that start after it go.
pub fn through(spans: Vec<Span>, last: i32) -> Vec<Span> {
    let kept = spans.into_iter().filter(|s| s.start <= last);
    kept.map(|s| Span {
        end: s.end.min(last),
        ..s
    })
    .collect()
}

/// The codes with a span of one of indexes (as a scope names them) that has a day from first to last.
pub fn of<'a>(spans: &'a [Span], indexes: &'a [String], (first, last): (i32, i32)) -> impl Iterator<Item = &'a str> {
    let named = move |s: &&Span| indexes.iter().any(|i| stored_as(i) == s.index);
    let current = move |s: &&Span| s.start <= last && s.end >= first;
    spans.iter().filter(named).filter(current).map(|s| s.code.as_str())
}

/// A list's newest date and its stocks; None for an empty list and for one not used, its issue recorded on day. Text
/// that is no stock's code is left out and recorded once.
fn read(
    index: &str,
    list: &Table,
    day: i32,
    seen: &mut HashSet<String>,
    source: &str,
    issues: &mut Vec<Issue>,
) -> Option<(i32, BTreeSet<String>)> {
    let mut record = |check: &Check, action: &str, code: &str, text: &str| {
        let detail = quoted(check, &[text]);
        issues.push(issue(
            "index_members",
            code,
            day,
            check.kind,
            action,
            Some(detail),
            source,
        ));
    };
    let mut listed = None;
    for row in &list.rows {
        let Some(date) = ex_date(&row[0]) else {
            record(&flags::MEMBERS_DATE, "spans_kept", index, &row[0]);
            return None;
        };
        listed = listed.max(Some(date));
    }
    let listed = listed?;
    let mut members = BTreeSet::new();
    for text in list.rows.iter().map(|row| row[1].as_str()) {
        match from_baostock(text).filter(|code| board(code).is_some()) {
            Some(code) => drop(members.insert(code)),
            None if seen.insert(text.to_string()) => record(&flags::MEMBER_CODE, "span_dropped", text, text),
            None => {}
        }
    }
    Some((listed, members))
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

/// The version's spans from its first day on, and those the lists of the days up to before give, the trading day before
/// it: a member on both days has one span over them.
///
/// The version may have spans of days before its first, asked for when no stock had a row on them: the lists give those
/// days anew.
pub fn with_earlier(stored: Vec<Span>, earlier: Vec<Span>, (before, first): (i32, i32)) -> Vec<Span> {
    let mut spans = earlier;
    spans.extend(stored.into_iter().filter(|s| s.end >= first).map(|s| Span {
        start: s.start.max(first),
        ..s
    }));
    spans.sort();
    let mut joined: Vec<Span> = Vec::with_capacity(spans.len());
    for span in spans {
        match joined.last_mut() {
            Some(last)
                if (&last.index, &last.code, last.end) == (&span.index, &span.code, before) && span.start == first =>
            {
                last.end = span.end;
            }
            _ => joined.push(span),
        }
    }
    joined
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Trading days 10 to 15 in days since 1970, as the lists' dates name them.
    const DAYS: [i32; 6] = [10, 11, 12, 13, 14, 15];

    fn list(day: i32, codes: &[&str]) -> Table {
        let date = wq_store::date::iso(day);
        Table {
            fields: FIELDS.map(str::to_string).to_vec(),
            rows: codes
                .iter()
                .map(|c| vec![date.clone(), c.to_string(), String::new()])
                .collect(),
        }
    }

    /// (code, first day, last day) of the spans of 中证500's lists, each with the day it was asked for.
    fn spans(asked: &[(i32, Table)]) -> Vec<(String, i32, i32)> {
        let lists = BTreeMap::from([("000905.SH".to_string(), asked.iter().cloned().collect())]);
        let (spans, issues) = from_lists(&lists, &DAYS, "");
        assert_eq!(issues, []);
        spans.into_iter().map(|s| (s.code, s.start, s.end)).collect()
    }

    fn span(code: &str, start: i32, end: i32) -> (String, i32, i32) {
        (code.to_string(), start, end)
    }

    /// The version's first day is 10, a Monday, 7 the Friday before it.
    #[test]
    fn a_member_on_the_day_before_the_version_and_on_its_first_has_one_span() {
        let in_index = |index: &str, code: &str, start: i32, end: i32| Span {
            index: index.to_string(),
            code: code.to_string(),
            start,
            end,
        };
        let of = |code: &str, start: i32, end: i32| in_index("000905.SH", code, start, end);
        let stored = vec![
            of("600000.SH", 10, 11),
            of("600001.SH", 10, 12),
            of("600002.SH", 11, 12),
            of("600004.SH", 10, 11),
            of("600005.SH", 10, 12),
        ];
        let earlier = vec![
            in_index("000300.SH", "600000.SH", 5, 7),
            of("600001.SH", 3, 4),
            of("600001.SH", 6, 7),
            of("600002.SH", 5, 7),
            of("600003.SH", 5, 7),
            of("600005.SH", 5, 6),
        ];
        assert_eq!(
            with_earlier(stored, earlier, (7, 10)),
            [
                in_index("000300.SH", "600000.SH", 5, 7),
                of("600000.SH", 10, 11),
                of("600001.SH", 3, 4),
                of("600001.SH", 6, 12),
                of("600002.SH", 5, 7),
                of("600002.SH", 11, 12),
                of("600003.SH", 5, 7),
                of("600004.SH", 10, 11),
                of("600005.SH", 5, 6),
                of("600005.SH", 10, 12),
            ]
        );
    }

    /// The version's first day is 10: what it has of the days before it is not all there was.
    #[test]
    fn the_earlier_lists_tell_of_every_day_before_the_version_s_first() {
        let of = |code: &str, start: i32, end: i32| Span {
            index: "000905.SH".into(),
            code: code.into(),
            start,
            end,
        };
        let stored = vec![of("600001.SH", 5, 12), of("600002.SH", 5, 9), of("600003.SH", 8, 10)];
        let earlier = vec![of("600001.SH", 5, 6), of("600001.SH", 9, 9)];
        let expected = [of("600001.SH", 5, 6), of("600001.SH", 9, 12), of("600003.SH", 10, 10)];
        assert_eq!(with_earlier(stored, earlier, (9, 10)), expected);
    }

    #[test]
    fn a_member_that_leaves_and_comes_back_has_two_spans() {
        let asked = [
            (10, list(10, &["sh.600000", "sh.600001"])),
            (12, list(12, &["sh.600001"])),
            (14, list(14, &["sh.600000", "sh.600001"])),
        ];
        let first = [
            span("600000.SH", 10, 11),
            span("600000.SH", 14, 15),
            span("600001.SH", 10, 15),
        ];
        assert_eq!(spans(&asked), first);
    }

    #[test]
    fn a_list_dated_after_the_day_asked_for_counts_from_that_day() {
        assert_eq!(spans(&[(12, list(14, &["sh.600000"]))]), [span("600000.SH", 12, 15)]);
    }

    #[test]
    fn a_list_counts_from_its_date_between_the_days_asked_for() {
        let asked = [(10, list(3, &["sh.600000"])), (15, list(13, &["sh.600001"]))];
        assert_eq!(spans(&asked), [span("600000.SH", 10, 12), span("600001.SH", 13, 15)]);
    }

    #[test]
    fn of_two_lists_of_one_date_the_later_asked_for_counts() {
        let asked = [(12, list(11, &["sh.600000"])), (14, list(11, &["sh.600001"]))];
        assert_eq!(spans(&asked), [span("600001.SH", 11, 15)]);
    }

    #[test]
    fn of_two_lists_that_count_from_one_trading_day_the_later_dated_counts() {
        let asked = [(10, list(3, &["sh.600000"])), (12, list(5, &["sh.600001"]))]; // both from before the first day
        assert_eq!(spans(&asked), [span("600001.SH", 10, 15)]);
    }

    #[test]
    fn a_list_with_one_date_that_is_no_date_is_not_used() {
        let mut list = list(10, &["sh.600000", "sh.600001"]);
        list.rows[1][0] = "2026/11/09".into();
        let lists = BTreeMap::from([("000905.SH".to_string(), BTreeMap::from([(10, list)]))]);
        let (spans, issues) = from_lists(&lists, &DAYS, "");
        assert_eq!(spans.len(), 0);
        let found: Vec<(&str, &str)> = issues.iter().map(|i| (i.code.as_str(), i.kind.as_str())).collect();
        assert_eq!(found, [("000905.SH", "members_unusable")]);
    }

    #[test]
    fn an_empty_list_changes_nothing() {
        assert_eq!(
            spans(&[(10, list(10, &["sh.600000"])), (13, list(13, &[]))]),
            [span("600000.SH", 10, 15)]
        );
    }

    #[test]
    fn spans_end_with_the_last_day_of_the_data() {
        let spans = [(10, 15), (12, 12), (13, 13)].map(|(start, end)| Span {
            index: "000905.SH".into(),
            code: "600000.SH".into(),
            start,
            end,
        });
        let cut: Vec<(i32, i32)> = through(spans.to_vec(), 12).iter().map(|s| (s.start, s.end)).collect();
        assert_eq!(cut, [(10, 12), (12, 12)]);
    }
}
