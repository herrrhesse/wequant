//! Which stocks the data holds from which day, by its scope's layers: a layer owes every stock it picks at some time
//! since its first day the whole history from that day on. An update keeps those stocks and the ones the version has;
//! a merge of histories fetches what a further or a wider layer, or a new member, makes the data owe.

use std::collections::{BTreeSet, HashMap, HashSet};

use wq_source::Table;
use wq_store::Store;
use wq_store::date::iso;
use wq_store::roles::Issue;
use wq_store::scope::{Layer, Scope, held};

use super::codes::{board, from_baostock, is_beijing, to_baostock};
use super::flags;
use super::members::{self, Span};
use super::own::Seam;
use super::snapshot::Day;

/// The stocks an update keeps: every one, or those a narrower scope holds; none that the user's own data ends with.
pub struct Kept<'a> {
    only: Option<HashSet<String>>,
    seam: Option<&'a Seam>,
}

impl<'a> Kept<'a> {
    /// The stocks store has and those its layers owe up to last, the last new day (spans after the merge). One without
    /// a bar yet is among them however long ago it was a member: its first may come now.
    pub fn of(store: &Store, spans: &[Span], last: i32, seam: Option<&'a Seam>) -> wq_store::Result<Kept<'a>> {
        let layers = held(store.doc()).map_err(wq_store::Error::Invalid)?;
        if layers.iter().any(|layer| layer.scope.all) {
            return Ok(Kept { only: None, seam });
        }
        let stored = store.codes().iter().zip(store.securities()?);
        let mut codes: HashSet<String> = stored.filter(|(_, s)| s.is_some()).map(|(c, _)| c.clone()).collect();
        codes.extend(due(&layers, last, &Table::default(), spans).into_keys());
        let only = Some(codes);
        Ok(Kept { only, seam })
    }

    pub fn has(&self, code: &str) -> bool {
        let left_out = self.seam.is_some_and(|seam| seam.leaves_out(code));
        !left_out && self.only.as_ref().is_none_or(|codes| codes.contains(code))
    }

    /// Leave a snapshot's rows of other stocks out, with what they raised. A row whose code names no stock may be one
    /// of any: its issue stays.
    pub fn cut(&self, day: &mut Day) {
        day.rows.retain(|r| self.has(&r.code));
        let named = |i: &Issue| i.kind != flags::CODE.kind;
        day.issues.retain(|i| !named(i) || self.has(&i.code));
    }
}

/// The stocks scope picks from first to last, in the order of BaoStock's codes: every SH/SZ stock stock_basic says was
/// listed at some time in the window, or the members of the scope's indexes at some time in it and its stocks. BaoStock
/// has no Beijing stock.
pub fn needed(scope: &Scope, window: (i32, i32), basic: &Table, spans: &[Span]) -> Vec<String> {
    let codes: BTreeSet<String> = if scope.all {
        let (first, last) = (iso(window.0), iso(window.1));
        let alive = |row: &&Vec<String>| {
            let (listed, delisted) = (&row[2], &row[3]);
            row[4] == "1" && !listed.is_empty() && *listed <= last && (delisted.is_empty() || *delisted >= first)
        };
        let codes = basic.rows.iter().filter(alive).filter_map(|row| from_baostock(&row[0]));
        codes.filter(|code| board(code).is_some()).collect()
    } else {
        let members = members::of(spans, &scope.indexes, window).map(str::to_string);
        members
            .chain(scope.stocks.iter().filter(|code| !is_beijing(code)).cloned())
            .collect()
    };
    let mut codes: Vec<String> = codes.into_iter().collect();
    codes.sort_by_key(|code| to_baostock(code));
    codes
}

/// The day from which on the layers owe each stock its bars: the first day of the furthest-reaching layer that picks
/// it at some time up to last.
pub fn due(layers: &[Layer], last: i32, basic: &Table, spans: &[Span]) -> HashMap<String, i32> {
    let mut due: HashMap<String, i32> = HashMap::new();
    for layer in layers {
        for code in needed(&layer.scope, (layer.since, last), basic, spans) {
            let day = due.entry(code).or_insert(layer.since);
            *day = layer.since.min(*day);
        }
    }
    due
}

/// A stock and the first and last trading day its history is needed of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub code: String,
    pub first: i32,
    pub last: i32,
}

/// The histories the data lacks once it owes now what it owed before: each stock's days from its new first day to the
/// day before the first bar it has (none: to the last day). In the order of BaoStock's codes, without those
/// stock_basic says were not listed at any time in them; where the stock has a bar before its listing date, that date
/// is wrong and says nothing.
pub fn owed(
    (before, now): (&HashMap<String, i32>, &HashMap<String, i32>),
    first_bar: impl Fn(&str) -> Option<i32>,
    days: &[i32],
    basic: &Table,
) -> Vec<Wanted> {
    let listed: HashMap<&str, (&str, &str)> = basic
        .rows
        .iter()
        .map(|row| (row[0].as_str(), (row[2].as_str(), row[3].as_str())))
        .collect();
    let mut wanted: Vec<Wanted> = now
        .iter()
        .filter(|(code, from)| before.get(*code).is_none_or(|held| *from < held))
        .filter_map(|(code, &from)| {
            let end = first_bar(code).map_or(days.len(), |bar| days.partition_point(|&d| d < bar));
            let lacking = days[..end].get(days.partition_point(|&d| d < from)..)?;
            Some(Wanted {
                code: code.clone(),
                first: *lacking.first()?,
                last: *lacking.last()?,
            })
        })
        .filter(|w| {
            let (from, until) = listed.get(to_baostock(&w.code).as_str()).copied().unwrap_or_default();
            let traded_before = first_bar(&w.code).is_some_and(|bar| from > iso(bar).as_str());
            (from <= iso(w.last).as_str() || traded_before) && (until.is_empty() || until >= iso(w.first).as_str())
        })
        .collect();
    wanted.sort_by_key(|w| to_baostock(&w.code));
    wanted
}

#[cfg(test)]
mod tests {
    use super::*;

    /// stock_basic of (code, listed, delisted, type).
    fn basic(stocks: &[(&str, &str, &str, &str)]) -> Table {
        let row = |&(code, listed, delisted, kind): &(&str, &str, &str, &str)| {
            [code, "", listed, delisted, kind, "1"].map(str::to_string).to_vec()
        };
        Table {
            fields: super::super::names::FIELDS.map(str::to_string).to_vec(),
            rows: stocks.iter().map(row).collect(),
        }
    }

    /// needed over the days 10 to 20 since 1970 (1970-01-11 to 1970-01-21).
    fn picked(scope: &Scope, stocks: &[(&str, &str, &str, &str)], spans: &[Span]) -> Vec<String> {
        needed(scope, (10, 20), &basic(stocks), spans)
    }

    fn span(index: &str, code: &str, start: i32, end: i32) -> Span {
        Span {
            index: index.into(),
            code: code.into(),
            start,
            end,
        }
    }

    #[test]
    fn every_stock_is_those_listed_at_some_time_in_the_days() {
        let basic = [
            ("sz.000001", "1970-01-21", "", "1"),           // listed on the last day
            ("sh.600000", "1960-01-01", "1970-01-11", "1"), // delisted on the first
            ("sh.600001", "1970-01-22", "", "1"),
            ("sh.600002", "1960-01-01", "1970-01-10", "1"),
            ("sh.600003", "", "", "1"),
        ];
        assert_eq!(picked(&Scope::every_stock(), &basic, &[]), ["600000.SH", "000001.SZ"]);
    }

    #[test]
    fn every_stock_is_no_index_and_no_b_share_and_each_once() {
        let basic = [
            ("sh.000300", "1960-01-01", "", "2"),
            ("sh.900901", "1960-01-01", "", "1"),
            ("sh.600001", "1960-01-01", "", "5"), // a type that is no stock's
            ("sh.600000", "1960-01-01", "", "1"),
            ("sh.600000", "1960-01-01", "", "1"),
        ];
        assert_eq!(picked(&Scope::every_stock(), &basic, &[]), ["600000.SH"]);
    }

    #[test]
    fn a_narrower_scope_is_its_indexes_members_in_the_days_and_its_list() {
        let scope = Scope::new(false, &["000300.SH".into()], &["000002.SZ".into(), "830010.BJ".into()]).unwrap();
        let spans = [
            span("399300.SZ", "600000.SH", 1, 10), // as the spans name 沪深300
            span("399300.SZ", "600001.SH", 20, 30),
            span("399300.SZ", "600002.SH", 1, 9),
            span("399300.SZ", "600003.SH", 21, 30),
            span("000905.SH", "600004.SH", 1, 30),
        ];
        let basic = [("sh.600005", "1960-01-01", "", "1")];
        assert_eq!(picked(&scope, &basic, &spans), ["600000.SH", "600001.SH", "000002.SZ"]);
    }
    #[test]
    fn a_stock_is_due_from_the_first_day_of_the_oldest_layer_that_picks_it_at_some_time_since() {
        let layer = |indexes: &[&str], stocks: &[&str], since: i32| {
            let owned = |codes: &[&str]| codes.iter().map(|code| code.to_string()).collect::<Vec<_>>();
            Layer {
                scope: Scope::new(false, &owned(indexes), &owned(stocks)).unwrap(),
                since,
            }
        };
        let layers = [
            layer(&["000300.SH", "000905.SH"], &["600009.SH"], 15),
            layer(&["000300.SH"], &[], 10),
        ];
        let spans = [
            span("399300.SZ", "600000.SH", 1, 10), // left on the older layer's first day
            span("399300.SZ", "600001.SH", 20, 30),
            span("399300.SZ", "600002.SH", 1, 9),
            span("399300.SZ", "600003.SH", 21, 30), // joins after the last day
            span("000905.SH", "600001.SH", 1, 30),
            span("000905.SH", "600004.SH", 1, 15),
            span("000905.SH", "600005.SH", 1, 14),
        ];
        let mut found: Vec<(String, i32)> = due(&layers, 20, &Table::default(), &spans).into_iter().collect();
        found.sort();
        let expected = [
            ("600000.SH", 10),
            ("600001.SH", 10),
            ("600004.SH", 15),
            ("600009.SH", 15),
        ];
        assert_eq!(found, expected.map(|(code, day)| (code.to_string(), day)));
    }

    /// owed over the trading days 10, 12, 14, 16, 18, of stocks owed from 12 on: each owed before from the first day
    /// given, with its first bar on the second.
    fn lacking(stocks: &[(&str, Option<i32>, Option<i32>)], basic: &Table) -> Vec<(String, i32, i32)> {
        let now = stocks.iter().map(|s| (s.0.to_string(), 12)).collect();
        let before = stocks.iter().filter_map(|s| Some((s.0.to_string(), s.1?))).collect();
        let first_bar = |code: &str| stocks.iter().find(|s| s.0 == code)?.2;
        let found = owed((&before, &now), first_bar, &[10, 12, 14, 16, 18], basic);
        found.into_iter().map(|w| (w.code, w.first, w.last)).collect()
    }

    #[test]
    fn owed_are_the_days_up_to_the_first_bar_of_each_stock_due_from_an_earlier_day_than_before() {
        let stocks = [
            ("600000.SH", None, None), // new: to the last day
            ("600001.SH", Some(16), Some(16)),
            ("600002.SH", Some(14), Some(18)), // its first bar came later than it was due
            ("600003.SH", None, Some(13)),
            ("600004.SH", Some(12), None),
            ("600005.SH", Some(10), Some(18)),
            ("600006.SH", None, Some(12)),
            ("000001.SZ", None, None),
        ];
        let expected = [
            ("600000.SH", 12, 18),
            ("600001.SH", 12, 14),
            ("600002.SH", 12, 16),
            ("600003.SH", 12, 12),
            ("000001.SZ", 12, 18), // as BaoStock writes its code: sz.000001
        ];
        let expected = expected.map(|(code, first, last)| (code.to_string(), first, last));
        assert_eq!(lacking(&stocks, &Table::default()), expected);
    }

    #[test]
    fn a_stock_not_listed_at_any_time_in_the_days_it_lacks_is_not_asked_for() {
        let basic = basic(&[
            ("sh.600000", "1970-01-19", "", "1"), // the last of the days, 18
            ("sh.600001", "1970-01-20", "", "1"),
            ("sh.600002", "1960-01-01", "1970-01-13", "1"), // the first, 12
            ("sh.600003", "1960-01-01", "1970-01-12", "1"),
            ("sh.600004", "1970-01-16", "", "1"), // listed on 15, its first bar on 16: it lacks 12 and 14
        ]);
        let mut stocks = ["600000.SH", "600001.SH", "600002.SH", "600003.SH", "600005.SH"]
            .map(|c| (c, None, None))
            .to_vec();
        stocks.push(("600004.SH", None, Some(16)));
        let asked: Vec<String> = lacking(&stocks, &basic).into_iter().map(|(code, ..)| code).collect();
        assert_eq!(asked, ["600000.SH", "600002.SH", "600005.SH"]); // stock_basic says nothing of 600005.SH
    }

    #[test]
    fn a_listing_date_after_the_stock_s_first_bar_says_nothing() {
        let basic = basic(&[
            ("sh.600000", "1970-01-17", "", "1"),
            ("sh.600001", "1970-01-17", "", "1"),
        ]);
        let stocks = [("600000.SH", None, Some(14)), ("600001.SH", None, Some(16))];
        assert_eq!(lacking(&stocks, &basic), [("600000.SH".to_string(), 12, 12)]); // listed on 16
    }
}
