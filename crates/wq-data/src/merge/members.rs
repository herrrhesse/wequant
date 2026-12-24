//! Index member spans from BaoStock's member lists (wequant.data.members): a list dated L names the members from L on,
//! until the next one. An update grows the spans current on the version's last day and starts spans for new members; it
//! has a list of each month it begins, as a first build has, where wequant reads the last day's alone and so misses a
//! member of some days between. An empty list says nothing. A code in the list that is no stock is left out
//! (invalid_member_code / span_dropped, once per code); a list with a date that is no date is not used
//! (members_unusable / spans_kept); one with too few or too many members is, and is flagged (member_count_off).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use wq_source::Table;
use wq_store::date::iso;
use wq_store::roles::Issue;
use wq_store::{Code, TableData, code_bytes, code_str};

use super::codes::{board, from_baostock};
use super::factors::ex_date;
use super::flags::{self, Check};
use super::issues::{issue, members_counted, quoted};

/// The member queries' fields (query_hs300_stocks, query_zz500_stocks).
pub const FIELDS: [&str; 3] = ["updateDate", "code", "code_name"];

/// The index code an index's spans carry, where it differs (wequant.data.indexes.STORED_AS).
const STORED_AS: [(&str, &str); 1] = [("000300.SH", "399300.SZ")];

/// How many members an index has, of those whose lists are asked for (wequant.panel.coverage.NOMINAL).
const NOMINAL: [(&str, usize); 2] = [("000300.SH", 300), ("000905.SH", 500)];

/// One span of meta/members: the index's code as stored, the member, its first and last day.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Span {
    pub index: String,
    pub code: String,
    pub start: i32,
    pub end: i32,
}

/// The spans after merging days, after the version's last one (before), with the lists of one index, by the day each
/// was asked for; the lists' issues. The members current on before stay until the first list counts; where none is
/// usable, the spans stay as they are. Spans of other indexes pass through.
pub fn merge(
    spans: Vec<Span>,
    (index, lists): (&str, &BTreeMap<i32, Table>),
    (before, days): (i32, &[i32]),
    seen: &mut HashSet<String>,
    source: &str,
) -> (Vec<Span>, Vec<Issue>) {
    let (mut dated, issues) = dated(index, lists, days, seen, source);
    if dated.is_empty() {
        return (spans, issues);
    }
    let index = stored_as(index);
    let current = |s: &&mut Span| s.index == index && s.end == before;
    let mut spans = spans;
    let members = spans.iter_mut().filter(current).map(|s| s.code.clone()).collect();
    dated.insert(i32::MIN, members);
    let (from_first, later): (Vec<Span>, Vec<Span>) =
        over(index, &dated, days).into_iter().partition(|s| s.start == days[0]);
    let mut grown: HashMap<String, Span> = from_first.into_iter().map(|s| (s.code.clone(), s)).collect();
    for span in spans.iter_mut().filter(current) {
        span.end = grown.remove(&span.code).map_or(before, |s| s.end);
    }
    spans.extend(grown.into_values().chain(later));
    spans.sort();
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
    let (mut spans, mut issues, mut seen) = (Vec::new(), Vec::new(), HashSet::new());
    for (index, asked) in lists {
        let (dated, found) = dated(index, asked, days, &mut seen, source);
        issues.extend(found);
        spans.extend(over(stored_as(index), &dated, days));
    }
    spans.sort();
    (spans, issues)
}

/// The members of each usable list of index, by the day the list counts from: its date, or the day it was asked for as
/// of, where that is before it. Those that count from one of days, or from before them, have their size checked.
fn dated(
    index: &str,
    asked: &BTreeMap<i32, Table>,
    days: &[i32],
    seen: &mut HashSet<String>,
    source: &str,
) -> (BTreeMap<i32, BTreeSet<String>>, Vec<Issue>) {
    let (mut dated, mut issues) = (BTreeMap::new(), Vec::new());
    for (&day, list) in asked {
        if let Some((listed, members)) = read(index, list, day, seen, source, &mut issues) {
            dated.insert(listed.min(day), members);
        }
    }
    let last = days.last().copied().unwrap_or_default();
    let sizes = dated.range(..=last).map(|(&from, members)| (from, members.len()));
    issues.extend(sizes.filter_map(|(from, members)| off(index, from, members, source)));
    (dated, issues)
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
    use wq_store::date::parse_iso;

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

    /// (code, first day, last day) of 中证500's spans after an update of DAYS with lists, each with the day it was asked
    /// for: 600000.SH and 600001.SH were members up to 9, the day before, 600002.SH up to 7.
    fn updated(asked: &[(i32, Table)]) -> Vec<(String, i32, i32)> {
        let of = |(code, start, end): (&str, i32, i32)| Span {
            index: "000905.SH".into(),
            code: code.into(),
            start,
            end,
        };
        let stored = [("600000.SH", 1, 9), ("600001.SH", 5, 9), ("600002.SH", 1, 7)];
        let lists = asked.iter().cloned().collect();
        let mut seen = HashSet::new();
        let (spans, _) = merge(
            stored.map(of).to_vec(),
            ("000905.SH", &lists),
            (9, &DAYS),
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
            let none = [
                span("600000.SH", 1, 9),
                span("600001.SH", 5, 9),
                span("600002.SH", 1, 7),
            ];
            assert_eq!(updated(&[(15, nothing)]), none);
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
