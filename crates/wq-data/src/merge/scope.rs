//! Which stocks a merge holds data for, from the version's data scope: those an update keeps
//! (wequant.data.update._in_scope) and those a build fetches (wequant.data.scope.needed).

use std::collections::{BTreeSet, HashSet};

use wq_source::Table;
use wq_store::Store;
use wq_store::date::iso;
use wq_store::roles::Issue;
use wq_store::scope::{Scope, held};

use super::codes::{board, from_baostock, is_beijing, to_baostock};
use super::flags;
use super::members::{self, Span};
use super::snapshot::Day;

/// The stocks an update keeps: every one, or those a narrower scope holds.
pub struct Kept(Option<HashSet<String>>);

impl Kept {
    /// Of store's widest layer: the stocks the version has, the members of the layer's indexes on last, the last new
    /// day (spans after the merge), and its listed stocks.
    pub fn of(store: &Store, spans: &[Span], last: i32) -> wq_store::Result<Kept> {
        let layers = held(store.doc()).map_err(wq_store::Error::Invalid)?;
        let Some(scope) = layers.into_iter().next().map(|layer| layer.scope).filter(|s| !s.all) else {
            return Ok(Kept(None));
        };
        let stored = store.codes().iter().zip(store.securities()?);
        let mut codes: HashSet<String> = stored.filter(|(_, s)| s.is_some()).map(|(c, _)| c.clone()).collect();
        codes.extend(members::of(spans, &scope.indexes, (last, last)).map(str::to_string));
        codes.extend(scope.stocks);
        Ok(Kept(Some(codes)))
    }

    pub fn has(&self, code: &str) -> bool {
        self.0.as_ref().is_none_or(|codes| codes.contains(code))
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

#[cfg(test)]
mod tests {
    use super::*;

    /// needed over the days 10 to 20 since 1970 (1970-01-11 to 1970-01-21).
    fn picked(scope: &Scope, basic: &[(&str, &str, &str, &str)], spans: &[Span]) -> Vec<String> {
        let row = |&(code, listed, delisted, kind): &(&str, &str, &str, &str)| {
            [code, "", listed, delisted, kind, "1"].map(str::to_string).to_vec()
        };
        let basic = Table {
            fields: super::super::names::FIELDS.map(str::to_string).to_vec(),
            rows: basic.iter().map(row).collect(),
        };
        needed(scope, (10, 20), &basic, spans)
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
}
