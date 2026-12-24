//! Index member spans from BaoStock's member lists (wequant.data.members): a list dated L names the members from L on,
//! until the next one. An update grows the spans current on the version's last day and starts spans for new members; it
//! has a list of each month it begins, as a first build has, where wequant reads the last day's alone and so misses a
//! member of some days between. A code in the list that is no stock is left out (invalid_member_code / span_dropped,
//! once per code); a list with too few or too many members is used, and is flagged (member_count_off).
//!
//! An empty list and one with a date that is no date are not used (members_unusable / spans_kept, once for all the days
//! until the next usable one, [`Unlisted`]): the members stay those of the list before, where wequant's have none on
//! an update's days. An empty list from before the index had any says nothing.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use wq_source::Table;
use wq_store::date::{iso, parse_iso};
use wq_store::roles::Issue;
use wq_store::{Code, TableData, code_bytes, code_str};

use super::codes::{board, from_baostock};
use super::factors::ex_date;
use super::flags;
use super::issues::{issue, members_counted, quoted, unlisted};

/// The member queries' fields (query_hs300_stocks, query_zz500_stocks).
pub const FIELDS: [&str; 3] = ["updateDate", "code", "code_name"];

/// The index code an index's spans carry, where it differs (wequant.data.indexes.STORED_AS).
const STORED_AS: [(&str, &str); 1] = [("000300.SH", "399300.SZ")];

/// How many members an index has, of those whose lists are asked for (wequant.panel.coverage.NOMINAL).
const NOMINAL: [(&str, usize); 2] = [("000300.SH", 300), ("000905.SH", 500)];

/// The first day BaoStock lists members of each index (wequant.data.indexes.MEMBERS_SINCE).
pub const MEMBERS_SINCE: [(&str, &str); 2] = [("000300.SH", "2006-01-04"), ("000905.SH", "2007-01-15")];

/// One span of meta/members: the index's code as stored, the member, its first and last day.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Span {
    pub index: String,
    pub code: String,
    pub start: i32,
    pub end: i32,
}

/// Days of an index without a usable list, from the first asked for as of one of them to the day before the next usable
/// one counts: the members of the last list before are taken for theirs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unlisted {
    first: i32,
    last: i32,
    /// The text of the date that is none in the first of the lists; None: it was empty.
    date: Option<String>,
}

impl Unlisted {
    /// Those a version's issues tell of, for index, each with its row.
    fn of<'a>(issues: &'a [Issue], index: &str) -> impl Iterator<Item = (Unlisted, &'a Issue)> {
        let is_of = move |i: &&Issue| i.kind == flags::MEMBERS_DATE.kind && stored_as(&i.code) == stored_as(index);
        issues
            .iter()
            .filter(is_of)
            .filter_map(|i| Some((Unlisted::read(i)?, i)))
    }

    /// The ones index's version ends with.
    pub fn open<'a>(issues: &'a [Issue], index: &str, calendar: &[i32]) -> Option<(Unlisted, &'a Issue)> {
        let last = *calendar.last()?;
        Unlisted::of(issues, index).find(|(days, _)| days.last >= last)
    }

    /// The ones index's version begins with.
    fn first<'a>(issues: &'a [Issue], index: &str, calendar: &[i32]) -> Option<(Unlisted, &'a Issue)> {
        let first = *calendar.first()?;
        Unlisted::of(issues, index).find(|(days, _)| days.first <= first)
    }

    /// How many days of the calendar come before them.
    pub fn after(&self, calendar: &[i32]) -> usize {
        calendar.partition_point(|&day| day < self.first)
    }

    fn read(issue: &Issue) -> Option<Unlisted> {
        let detail: serde_json::Value = serde_json::from_str(issue.detail.as_ref()?).ok()?;
        Some(Unlisted {
            first: parse_iso(&issue.date)?,
            last: parse_iso(detail["last"].as_str()?)?,
            date: detail["updateDate"].as_str().map(str::to_string),
        })
    }

    /// Their row, spans saying whether the index has members on them.
    fn issue(&self, index: &str, spans: &[Span], source: &str) -> Issue {
        let has = |s: &Span| s.index == stored_as(index) && (s.start..=s.end).contains(&self.first);
        let detail = unlisted(self.date.as_deref(), self.last, spans.iter().any(has));
        let kind = flags::MEMBERS_DATE.kind;
        issue(
            "index_members",
            index,
            self.first,
            kind,
            "spans_kept",
            Some(detail),
            source,
        )
    }
}

/// The spans after merging days, after the version's (calendar), with the lists of one index, by the day each was asked
/// for; the lists' issues. The members current on the version's last day stay until the first list counts. Spans of
/// other indexes pass through.
///
/// Where the version ends without a usable list (open), its days since then come anew: a list of a later day may tell
/// of them.
pub fn merge(
    spans: Vec<Span>,
    (index, lists): (&str, &BTreeMap<i32, Table>),
    (calendar, days): (&[i32], &[i32]),
    open: Option<Unlisted>,
    seen: &mut HashSet<String>,
    source: &str,
) -> (Vec<Span>, Vec<Issue>) {
    let last = *calendar.last().expect("a version has days");
    let (kept, again) = calendar.split_at(open.as_ref().map_or(calendar.len(), |open| open.after(calendar)));
    let days = [again, days].concat();
    let (mut dated, mut issues, unlisted) = dated(index, lists, &days, (open, None), seen, source);
    let stored = stored_as(index);
    let (mut current, mut spans): (Vec<Span>, Vec<Span>) =
        spans.into_iter().partition(|s| s.index == stored && s.end == last);
    dated.insert(i32::MIN, current.iter().map(|s| s.code.clone()).collect());
    let (from_first, later): (Vec<Span>, Vec<Span>) = over(stored, &dated, &days)
        .into_iter()
        .partition(|s| s.start == days[0]);
    let mut grown: HashMap<String, Span> = from_first.into_iter().map(|s| (s.code.clone(), s)).collect();
    current.retain(|span| span.start < days[0]);
    let before = kept.last().copied().unwrap_or(days[0] - 1);
    for span in &mut current {
        span.end = grown.remove(&span.code).map_or(before, |s| s.end);
    }
    spans.extend(current.into_iter().chain(grown.into_values()).chain(later));
    spans.sort();
    issues.extend(unlisted.iter().map(|days| days.issue(index, &spans, source)));
    (spans, issues)
}

/// The days of days to ask for each index's member list as of (wequant.data.build._indexes): the first trading day of
/// each month, before being the trading day before them all (None: there is none), and the last.
pub fn days_to_ask(before: Option<i32>, days: &[i32]) -> Vec<i32> {
    let month = |day: i32| iso(day)[..7].to_string();
    let earlier = std::iter::once(before).chain(days.iter().copied().map(Some));
    let first = |(day, before): (i32, Option<i32>)| before.is_none_or(|b| month(b) != month(day)).then_some(day);
    let mut asked: Vec<i32> = days.iter().copied().zip(earlier).filter_map(first).collect();
    asked.extend(days.last());
    asked.dedup();
    asked
}

/// The spans over days that the member lists of each index give, asked for as of some of the days
/// (wequant.data.members.spans_from_lists): on each day the members are those of the list with the latest date on or
/// before it, a list dated after the day it was asked for counting from that day; the lists' issues.
pub fn from_lists(
    lists: &BTreeMap<String, BTreeMap<i32, Table>>,
    days: &[i32],
    source: &str,
) -> (Vec<Span>, Vec<Issue>) {
    let found = earlier(lists, days, (&[], &[]), source);
    (found.spans, found.issues)
}

/// What the lists of days before a version's say.
pub struct Earlier {
    pub spans: Vec<Span>,
    pub issues: Vec<Issue>,
    /// The version's issues that are part of these.
    pub gone: Vec<Issue>,
}

/// [`from_lists`] of the days before those of a version (its calendar and its issues), and of those it begins with
/// that had no usable list: an earlier one tells of their members.
pub fn earlier(
    lists: &BTreeMap<String, BTreeMap<i32, Table>>,
    days: &[i32],
    (calendar, stored): (&[i32], &[Issue]),
    source: &str,
) -> Earlier {
    let (mut spans, mut issues, mut gone, mut seen) = (Vec::new(), Vec::new(), Vec::new(), HashSet::new());
    for (index, asked) in lists {
        let (first, row) = Unlisted::first(stored, index, calendar).unzip();
        let end = first.as_ref().map(|first| first.last);
        let (dated, found, mut unlisted) = dated(index, asked, days, (None, end), &mut seen, source);
        if end.is_some() && unlisted.last().map(|days| days.last) == end {
            gone.extend(row.cloned());
        } else {
            unlisted.extend(first); // it may have members now
        }
        let over = over(
            stored_as(index),
            &dated,
            &[days, unlisted_first(stored, index, calendar)].concat(),
        );
        issues.extend(found);
        issues.extend(unlisted.iter().map(|days| days.issue(index, &over, source)));
        spans.extend(over);
    }
    spans.sort();
    Earlier { spans, issues, gone }
}

/// The version's first days, where it says that index had no usable list on them.
fn unlisted_first<'a>(issues: &[Issue], index: &str, calendar: &'a [i32]) -> &'a [i32] {
    let found = Unlisted::first(issues, index, calendar);
    let until = found.map_or(0, |(days, _)| calendar.partition_point(|&day| day <= days.last));
    &calendar[..until]
}

/// The members of each usable list of index, by the day the list counts from: its date, or the day it was asked for as
/// of, where that is before it. Those that count from one of days, or from before them, have their size checked.
///
/// The lists' issues, and the days without a usable one: days begin with those that are open, and where they end
/// without one it goes on to the day end.
fn dated(
    index: &str,
    asked: &BTreeMap<i32, Table>,
    days: &[i32],
    (mut open, end): (Option<Unlisted>, Option<i32>),
    seen: &mut HashSet<String>,
    source: &str,
) -> (BTreeMap<i32, BTreeSet<String>>, Vec<Issue>, Vec<Unlisted>) {
    let (mut dated, mut issues, mut unlisted) = (BTreeMap::new(), Vec::new(), Vec::new());
    for (&first, list) in asked {
        match read(index, list, first, seen, source, &mut issues) {
            List::Of(listed, members) => {
                let from = listed.min(first);
                let last = days[..days.partition_point(|&day| day < from)].last();
                unlisted.extend(open.take().zip(last).map(|(open, &last)| Unlisted { last, ..open }));
                dated.insert(from, members);
            }
            List::Unusable(date) => {
                open.get_or_insert(Unlisted {
                    first,
                    last: first,
                    date,
                });
            }
            List::NoneYet => {}
        }
    }
    let last = days.last().copied().unwrap_or_default();
    unlisted.extend(open.map(|open| Unlisted {
        last: end.unwrap_or(last),
        ..open
    }));
    unlisted.retain(|days| days.first <= days.last);
    let sizes = dated.range(..=last).map(|(&from, members)| (from, members.len()));
    issues.extend(sizes.filter_map(|(from, members)| off(index, from, members, source)));
    (dated, issues, unlisted)
}

/// The issue of a list, on the day it counts from, with over 1% more or fewer members than the index has: a stock or
/// two more or fewer are common in real data.
fn off(index: &str, from: i32, members: usize, source: &str) -> Option<Issue> {
    let (_, nominal) = NOMINAL.into_iter().find(|(i, _)| *i == index)?;
    if members.abs_diff(nominal) * 100 <= nominal {
        return None;
    }
    let (kind, detail) = (flags::MEMBER_COUNT.kind, members_counted(members, nominal));
    Some(issue(
        "index_members",
        index,
        from,
        kind,
        "flagged",
        Some(detail),
        source,
    ))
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

/// What a member list says.
enum List {
    /// Its newest date and its stocks.
    Of(i32, BTreeSet<String>),
    /// Nothing: it is empty, or has this date that is none.
    Unusable(Option<String>),
    /// Nothing: the index has no list yet.
    NoneYet,
}

/// The list asked for as of day. Text that is no stock's code is left out and recorded once.
fn read(
    index: &str,
    list: &Table,
    day: i32,
    seen: &mut HashSet<String>,
    source: &str,
    issues: &mut Vec<Issue>,
) -> List {
    let mut listed = None;
    for row in &list.rows {
        let Some(date) = ex_date(&row[0]) else {
            return List::Unusable(Some(row[0].clone()));
        };
        listed = listed.max(Some(date));
    }
    let Some(listed) = listed else {
        let since = MEMBERS_SINCE.into_iter().find(|(i, _)| *i == index);
        let since = since.and_then(|(_, first)| parse_iso(first));
        return if since.is_some_and(|first| day < first) {
            List::NoneYet
        } else {
            List::Unusable(None)
        };
    };
    let mut members = BTreeSet::new();
    for text in list.rows.iter().map(|row| row[1].as_str()) {
        match from_baostock(text).filter(|code| board(code).is_some()) {
            Some(code) => drop(members.insert(code)),
            None if seen.insert(text.to_string()) => {
                let (kind, detail) = (flags::MEMBER_CODE.kind, quoted(&flags::MEMBER_CODE, &[text]));
                issues.push(issue(
                    "index_members",
                    text,
                    day,
                    kind,
                    "span_dropped",
                    Some(detail),
                    source,
                ));
            }
            None => {}
        }
    }
    List::Of(listed, members)
}

/// The spans of a version of the days of calendar and those of [`earlier`] days, before being the last of them: a
/// member on the last day the earlier lists tell of and on the next has one span over them.
///
/// The version may have spans of days before its first, asked for when no stock had a row on them: the lists give those
/// days anew.
pub fn with_earlier(
    stored: Vec<Span>,
    earlier: Vec<Span>,
    (before, calendar): (i32, &[i32]),
    issues: &[Issue],
) -> Vec<Span> {
    let seam = |index: &str| {
        let (unlisted, later) = calendar.split_at(unlisted_first(issues, index, calendar).len());
        let (last, next) = (unlisted.last().unwrap_or(&before), later.first().unwrap_or(&i32::MAX));
        (*last, *next)
    };
    let from_seam = |s: Span| {
        let (_, next) = seam(&s.index);
        (s.end >= next).then(|| Span {
            start: s.start.max(next),
            ..s
        })
    };
    let mut spans = earlier;
    spans.extend(stored.into_iter().filter_map(from_seam));
    spans.sort();
    let mut joined: Vec<Span> = Vec::with_capacity(spans.len());
    for span in spans {
        let seam = seam(&span.index);
        match joined.last_mut() {
            Some(last) if (&last.index, &last.code, (last.end, span.start)) == (&span.index, &span.code, seam) => {
                last.end = span.end;
            }
            _ => joined.push(span),
        }
    }
    joined
}

/// The code index's spans carry.
pub fn stored_as(index: &str) -> &str {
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

    /// (code, first day, last day) of the spans of 中证500's lists, each with the day it was asked for. Of the lists
    /// nothing is said but that they are short.
    fn spans(asked: &[(i32, Table)]) -> Vec<(String, i32, i32)> {
        let lists = BTreeMap::from([("000905.SH".to_string(), asked.iter().cloned().collect())]);
        let (spans, issues) = from_lists(&lists, &DAYS, "");
        assert!(issues.iter().all(|i| i.kind == "member_count_off"), "{issues:?}");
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
            with_earlier(stored, earlier, (7, &DAYS), &[]),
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
        assert_eq!(with_earlier(stored, earlier, (9, &DAYS), &[]), expected);
    }

    /// A member of 中证500 from its first day to its last.
    fn member((code, start, end): (&str, i32, i32)) -> Span {
        Span {
            index: "000905.SH".into(),
            code: code.into(),
            start,
            end,
        }
    }

    /// (code, first day, last day) of 中证500's spans after an update of DAYS with lists, each with the day it was asked
    /// for: 600000.SH and 600001.SH were members up to 9, the day before, 600002.SH up to 7.
    fn updated(asked: &[(i32, Table)]) -> Vec<(String, i32, i32)> {
        let stored = [("600000.SH", 1, 9), ("600001.SH", 5, 9), ("600002.SH", 1, 7)];
        let lists = asked.iter().cloned().collect();
        let mut seen = HashSet::new();
        let (spans, _) = merge(
            stored.map(member).to_vec(),
            ("000905.SH", &lists),
            (&[7, 8, 9], &DAYS),
            None,
            &mut seen,
            "",
        );
        spans.into_iter().map(|s| (s.code, s.start, s.end)).collect()
    }

    #[test]
    fn an_update_has_the_members_of_each_list_until_the_next_one_counts() {
        let asked = [
            (12, list(12, &["sh.600000", "sh.600002", "sh.600003"])),
            (15, list(14, &["sh.600001", "sh.600003"])),
        ];
        let expected = [
            span("600000.SH", 1, 13),
            span("600001.SH", 5, 11),
            span("600001.SH", 14, 15),
            span("600002.SH", 1, 7),
            span("600002.SH", 12, 13),
            span("600003.SH", 12, 15),
        ];
        assert_eq!(updated(&asked), expected);
    }

    #[test]
    fn a_list_that_says_nothing_leaves_its_days_to_the_others() {
        let mut undated = list(12, &["sh.600004"]);
        undated.rows[0][0] = "2026/11/09".into();
        let last = (15, list(2, &["sh.600001"]));
        let spans = [
            span("600000.SH", 1, 9),
            span("600001.SH", 5, 15),
            span("600002.SH", 1, 7),
        ];
        for nothing in [list(12, &[]), undated] {
            assert_eq!(updated(&[(12, nothing.clone()), last.clone()]), spans);
            let first = (10, last.1.clone());
            assert_eq!(updated(&[first, (15, nothing.clone())]), spans);
            let as_before = [
                span("600000.SH", 1, 15),
                span("600001.SH", 5, 15),
                span("600002.SH", 1, 7),
            ];
            assert_eq!(updated(&[(15, nothing)]), as_before);
        }
    }

    /// Trading days when 中证500 has lists, from October 14th 2024 on.
    const LISTED: [i32; 6] = [20_010, 20_011, 20_012, 20_013, 20_014, 20_015];

    /// Its lists then: the day each is dated and its stocks.
    const PUBLISHED: [(i32, &[&str]); 3] = [
        (20_010, &["sh.600000", "sh.600001"]),
        (20_012, &["sh.600000", "sh.600002"]),
        (20_013, &["sh.600001", "sh.600002"]),
    ];

    /// What BaoStock says as of day, where it gives an empty list on the days of a mask, the first of LISTED its lowest
    /// bit.
    fn answer(day: i32, empty: usize) -> Table {
        let (dated, codes) = PUBLISHED.into_iter().rfind(|(dated, _)| *dated <= day).unwrap();
        list(
            dated,
            if empty >> (day - LISTED[0]) & 1 == 1 {
                &[]
            } else {
                codes
            },
        )
    }

    fn asked(days: &[i32], empty: usize) -> BTreeMap<i32, Table> {
        days.iter().map(|&day| (day, answer(day, empty))).collect()
    }

    /// A version's members and their issues, made by pieces of LISTED.
    struct Pieces {
        calendar: Vec<i32>,
        spans: Vec<Span>,
        issues: Vec<Issue>,
        empty: usize,
    }

    impl Pieces {
        fn built(days: &[i32], empty: usize) -> Pieces {
            let lists = BTreeMap::from([("000905.SH".to_string(), asked(days, empty))]);
            let (spans, issues) = from_lists(&lists, days, "");
            let calendar = days.to_vec();
            Pieces {
                calendar,
                spans,
                issues,
                empty,
            }
        }

        /// All of them, built from the one at base on: later ones are updates, earlier ones backfills.
        fn of(pieces: &[&[i32]], base: usize, empty: usize) -> Pieces {
            let mut home = Pieces::built(pieces[base], empty);
            pieces[base + 1..].iter().for_each(|days| home.updated(days));
            pieces[..base].iter().rev().for_each(|days| home.backfilled(days));
            home
        }

        fn updated(&mut self, days: &[i32]) {
            let open = Unlisted::open(&self.issues, "000905.SH", &self.calendar);
            let (open, row) = open.map(|(open, row)| (open, row.clone())).unzip();
            self.issues.retain(|issue| Some(issue) != row.as_ref());
            let lists = asked(days, self.empty);
            let spans = std::mem::take(&mut self.spans);
            let on = (&self.calendar[..], days);
            let (spans, issues) = merge(spans, ("000905.SH", &lists), on, open, &mut HashSet::new(), "");
            self.spans = spans;
            self.issues.extend(issues);
            self.calendar.extend(days);
        }

        fn backfilled(&mut self, days: &[i32]) {
            let calendar = &self.calendar;
            let lists = asked(&[days, &calendar[..1]].concat(), self.empty);
            let lists = BTreeMap::from([("000905.SH".to_string(), lists)]);
            let found = earlier(&lists, days, (calendar, &self.issues), "");
            let stored = std::mem::take(&mut self.spans);
            self.spans = with_earlier(stored, found.spans, (days[days.len() - 1], calendar), &self.issues);
            let told = |row: &Issue| found.gone.contains(row) || found.issues.iter().any(|i| i.key() == row.key());
            self.issues.retain(|row| !told(row));
            self.issues.extend(found.issues);
            self.calendar = [days, &self.calendar].concat();
        }

        /// The first and the last day of each run without a usable list, and what its row says of an earlier list.
        fn unlisted(&self) -> Vec<(i32, i32, bool)> {
            let kept = |row: &Issue| row.detail.as_ref().unwrap().contains(r#""kept": true"#);
            let found = Unlisted::of(&self.issues, "000905.SH");
            let mut found: Vec<_> = found.map(|(days, row)| (days.first, days.last, kept(row))).collect();
            found.sort();
            found
        }
    }

    /// LISTED cut into pieces, a cut before each day but the first whose bit is set.
    fn cut(cuts: usize) -> Vec<&'static [i32]> {
        let at = (1..LISTED.len()).filter(|i| cuts >> (i - 1) & 1 == 1);
        let at: Vec<usize> = std::iter::once(0).chain(at).chain([LISTED.len()]).collect();
        at.windows(2).map(|w| &LISTED[w[0]..w[1]]).collect()
    }

    /// The spans of members, a day's by its place in LISTED.
    fn spans_of(members: &[&[&str]]) -> Vec<(String, i32, i32)> {
        let mut spans: Vec<(String, i32, i32)> = Vec::new();
        for (&day, codes) in LISTED.iter().zip(members) {
            for code in codes.iter().map(|code| from_baostock(code).unwrap()) {
                match spans.iter_mut().find(|(c, _, end)| *c == code && *end == day - 1) {
                    Some(span) => span.2 = day,
                    None => spans.push((code, day, day)),
                }
            }
        }
        spans.sort();
        spans
    }

    fn is_empty(day: i32, empty: usize) -> bool {
        empty >> (day - LISTED[0]) & 1 == 1
    }

    /// The day the list is dated that BaoStock has as of day.
    fn dated_on(day: i32) -> i32 {
        PUBLISHED.iter().rfind(|(dated, _)| *dated <= day).unwrap().0
    }

    /// The first day from day on whose list is not empty.
    fn next_given(day: i32, empty: usize) -> Option<i32> {
        (day..=LISTED[5]).find(|&day| !is_empty(day, empty))
    }

    /// Whether a version from first on says less of the days before it than its lists did: the list as of its first day
    /// was empty and the next one is dated before that day. Which day it counts from is known no more.
    fn forgets(first: i32, empty: usize) -> bool {
        let dated = next_given(first, empty)
            .filter(|_| is_empty(first, empty))
            .map(dated_on);
        dated.is_some_and(|dated| dated < first && (dated..first).all(|day| is_empty(day, empty)))
    }

    /// Calls check with the members and issues of every way to have LISTED in pieces, whatever lists are empty, but for
    /// those where a version forgets a list.
    fn in_all_ways(check: impl Fn(usize, Pieces, &str)) {
        for (empty, cuts) in (0..1 << LISTED.len()).flat_map(|e| (0..1 << (LISTED.len() - 1)).map(move |c| (e, c))) {
            let pieces = cut(cuts);
            let known = pieces[1..].iter().take_while(|days| !forgets(days[0], empty)).count();
            for base in 0..=known {
                let how = format!("empty {empty:06b}, {pieces:?} from {base}");
                check(empty, Pieces::of(&pieces, base, empty), &how);
            }
        }
    }

    /// On each day the members are those of the last list dated up to it that BaoStock ever gave: a list whose days all
    /// had an empty answer is not known, and none is before the first.
    #[test]
    fn whatever_lists_are_empty_the_pieces_have_the_members_of_one_build() {
        in_all_ways(|empty, home, how| {
            let given = |dated: i32| {
                LISTED
                    .into_iter()
                    .any(|day| dated_on(day) == dated && !is_empty(day, empty))
            };
            let on = |day: i32| PUBLISHED.into_iter().rfind(|(dated, _)| *dated <= day && given(*dated));
            let members = LISTED.map(|day| on(day).map_or(&[][..], |(_, codes)| codes));
            let found: Vec<_> = home.spans.iter().map(|s| (s.code.clone(), s.start, s.end)).collect();
            assert_eq!(found, spans_of(&members), "{how}");
        });
    }

    /// The days without a usable list are told of once for each run of them: it ends where a later list tells of the
    /// days from there on. They have the members of an earlier list unless they are the first of all.
    #[test]
    fn a_run_of_days_without_a_usable_list_is_told_of_once() {
        in_all_ways(|empty, home, how| {
            let begins = |day: i32| is_empty(day, empty) && (day == LISTED[0] || !is_empty(day - 1, empty));
            let runs = LISTED.into_iter().filter(|&day| begins(day)).map(|first| {
                let next = next_given(first, empty).map(dated_on);
                (first, next.map_or(LISTED[5], |dated| dated - 1))
            });
            let runs = runs.filter(|(first, last)| first <= last);
            let expected: Vec<_> = runs.map(|(first, last)| (first, last, first != LISTED[0])).collect();
            assert_eq!(home.unlisted(), expected, "{how}");
        });
    }

    /// The case in_all_ways leaves out. The third list is dated the 13th, but the lists as of the 13th and the 14th are
    /// empty; the version begins on the 14th. Its spans do not say from which day on that list counts, so the days
    /// brought later have the members of the list before up to the 13th. One build has the new ones on that day.
    #[test]
    fn a_known_difference_a_list_from_before_a_version_that_began_without_one_counts_from_its_first_day() {
        let empty = 0b01_1000;
        let first = LISTED[4];
        assert!(forgets(first, empty));
        let of = |code: &str, start: i32, end: i32| (code.to_string(), LISTED[start as usize], LISTED[end as usize]);
        let spans = |home: Pieces| -> Vec<_> { home.spans.into_iter().map(|s| (s.code, s.start, s.end)).collect() };
        let one_build = [
            of("600000.SH", 0, 2),
            of("600001.SH", 0, 1),
            of("600001.SH", 3, 5),
            of("600002.SH", 2, 5),
        ];
        assert_eq!(spans(Pieces::built(&LISTED, empty)), one_build);
        let backfilled = [
            of("600000.SH", 0, 3),
            of("600001.SH", 0, 1),
            of("600001.SH", 4, 5),
            of("600002.SH", 2, 5),
        ];
        let home = Pieces::of(&[&LISTED[..4], &LISTED[4..]], 1, empty);
        assert_eq!(home.unlisted(), [(LISTED[3], LISTED[3], true)]);
        assert_eq!(spans(home), backfilled);
    }

    /// BaoStock has a list as of the version's first day after all.
    #[test]
    fn days_that_get_members_with_an_earlier_list_are_said_to_have_them() {
        let mut home = Pieces::built(&LISTED[2..4], 0b00_1100);
        assert_eq!(home.unlisted(), [(LISTED[2], LISTED[3], false)]);
        home.empty = 0;
        home.backfilled(&LISTED[..2]);
        assert_eq!(home.unlisted(), [(LISTED[2], LISTED[3], true)]);
    }

    /// 600001.SH was taken for a member from the 11th on. The list of the 13th is dated the 11th and does not name it.
    #[test]
    fn a_span_begun_on_days_without_a_usable_list_goes_where_a_later_list_tells_otherwise() {
        let stored = [("600000.SH", 10, 12), ("600001.SH", 11, 12)].map(member).to_vec();
        let lists = BTreeMap::from([(13, list(11, &["sh.600000", "sh.600002"]))]);
        let open = Unlisted {
            first: 11,
            last: 12,
            date: None,
        };
        let on = (&[10, 11, 12][..], &[13][..]);
        let (spans, _) = merge(stored, ("000905.SH", &lists), on, Some(open), &mut HashSet::new(), "");
        assert_eq!(spans, [("600000.SH", 10, 13), ("600002.SH", 11, 13)].map(member));
    }

    #[test]
    fn an_empty_list_is_told_of_from_the_day_the_index_has_its_first_one() {
        for (index, days) in [
            ("000300.SH", ["2006-01-03", "2006-01-04", "2006-01-05"]),
            ("000905.SH", ["2007-01-12", "2007-01-15", "2007-01-16"]),
        ] {
            let dates = days.map(|day| parse_iso(day).unwrap());
            let empty = dates.map(|day| (day, list(day, &[]))).into();
            let (_, issues) = from_lists(&BTreeMap::from([(index.to_string(), empty)]), &dates, "");
            let told: Vec<&str> = issues.iter().map(|issue| issue.date.as_str()).collect();
            assert_eq!(told, [days[1]], "{index}");
        }
    }

    #[test]
    fn lists_are_asked_for_on_the_first_trading_day_of_each_month_and_on_the_last_day() {
        let day = |text| parse_iso(text).unwrap();
        let days = [
            "2026-01-30",
            "2026-02-02",
            "2026-02-03",
            "2026-03-02",
            "2026-03-31",
            "2026-04-01",
        ]
        .map(day);
        let asked = |before, days: &[i32]| days_to_ask(before, days).into_iter().map(iso).collect::<Vec<_>>();
        let firsts = ["2026-02-02", "2026-03-02", "2026-04-01"];
        assert_eq!(asked(Some(day("2026-01-29")), &days), firsts);
        assert_eq!(
            asked(Some(day("2025-01-30")), &days),
            [&["2026-01-30"], &firsts[..]].concat()
        );
        assert_eq!(asked(None, &days[2..5]), ["2026-02-03", "2026-03-02", "2026-03-31"]);
        assert_eq!(asked(Some(days[1]), &days[2..3]), ["2026-02-03"]);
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

    /// Up to 1% off is right, more is not, on the day the list counts from; a repeated stock counts once and what is no
    /// stock not at all. 沪深300 has 300 members, 中证500 500; how many another index has is not known here.
    #[test]
    fn a_list_over_one_percent_off_the_index_s_size_is_flagged() {
        let codes = |n: usize| (0..n).map(|i| format!("sh.{}", 600_000 + i)).collect::<Vec<_>>();
        let of = |codes: &[String]| list(9, &codes.iter().map(String::as_str).collect::<Vec<_>>());
        let found = |index: &str, asked: BTreeMap<i32, Table>| -> Vec<(String, String, String)> {
            let (_, issues) = from_lists(&BTreeMap::from([(index.to_string(), asked)]), &DAYS, "");
            let sized = issues.into_iter().filter(|i| i.kind == "member_count_off");
            sized.map(|i| (i.code, i.date, i.detail.unwrap())).collect()
        };
        let off = |index: &str, members: usize, nominal: usize| {
            let detail = format!(r#"{{"check": "count", "members": {members}, "nominal": {nominal}}}"#);
            vec![(index.to_string(), "1970-01-10".to_string(), detail)]
        };
        for (index, nominal, fine) in [("000300.SH", 300, 297..=303), ("000905.SH", 500, 495..=505)] {
            for members in [1, fine.start() - 1, *fine.start(), nominal, *fine.end(), fine.end() + 1] {
                let expected = if fine.contains(&members) {
                    vec![]
                } else {
                    off(index, members, nominal)
                };
                let asked = BTreeMap::from([(10, of(&codes(members)))]);
                assert_eq!(found(index, asked), expected, "{index} {members}");
            }
        }
        let odd = [
            codes(296),
            vec!["sh.600000".into(), "sh.000001".into(), "bj.830001".into(), "".into()],
        ]
        .concat();
        assert_eq!(
            found("000300.SH", BTreeMap::from([(10, of(&odd))])),
            off("000300.SH", 296, 300)
        );
        assert_eq!(found("000852.SH", BTreeMap::from([(10, of(&codes(1)))])), []);
        assert_eq!(found("000300.SH", BTreeMap::from([(10, of(&[]))])), []);
    }

    /// The last is of a day after the data's, which only the merge of that day uses.
    #[test]
    fn each_list_used_is_checked_once() {
        let short = |day| list(day, &["sh.600000"]);
        let asked = [(10, short(8)), (11, short(8)), (13, short(12)), (16, short(16))];
        let lists = BTreeMap::from([("000905.SH".to_string(), BTreeMap::from(asked))]);
        let (_, issues) = from_lists(&lists, &DAYS, "");
        let days: Vec<&str> = issues.iter().map(|i| i.date.as_str()).collect();
        assert_eq!(days, ["1970-01-09", "1970-01-13"]);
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
