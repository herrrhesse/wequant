//! How a wider scope comes into a version: some years at a time from the newest back, each a merge of its own
//! ([`Histories::widening`](super::Histories::widening)), until the data has its stocks from its first day on.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

use wq_source::Table;
use wq_store::Store;
use wq_store::date::parse_iso;
use wq_store::scope::{Scope, reach, widen};

use super::error::Result;
use super::scope::{Wanted, due, owed};
use super::{check_fields, layers_of, members, to_baostock};

/// The days one of the merges is about, and the stocks it asks for.
#[derive(Debug, Clone, PartialEq)]
pub struct Share {
    /// Their places in the version's calendar.
    pub days: Range<usize>,
    pub stocks: Vec<String>,
    /// Those of them without a bar in the version or a share before this one.
    pub new: usize,
    /// On how many of the days they lack they were listed, all together.
    pub rows: usize,
}

/// Whether store has added's stocks from its first day on.
pub fn is_held(store: &Store, added: &Scope) -> Result<bool> {
    let since = reach(&layers_of(store)?, added);
    Ok(since.is_some_and(|since| since <= store.calendar()[0]))
}

/// What store lacks of added's stocks, by BaoStock's list of stocks; the share that ends on a day begins with the day
/// first_of gives. Empty once the data's scope has them from its first day on.
///
/// Years in which no stock lacks a day go to an earlier share, or without one to the last: the scope then has the
/// stocks from the first day on, and nothing is left to do. Where only the scope lacks them, one share is without a
/// stock: updates are to keep those that come later.
pub fn shares(store: &Store, added: &Scope, basic: &Table, first_of: impl Fn(i32) -> i32) -> Result<Vec<Share>> {
    check_fields(Some(basic), &BTreeMap::new(), std::iter::empty())?;
    let (calendar, spans) = (store.calendar(), members::stored(store)?);
    let last = calendar[calendar.len() - 1];
    let mut bars: HashMap<String, i32> = HashMap::new();
    for stock in store.securities()?.iter().flatten() {
        bars.extend(parse_iso(&stock.first_date).map(|day| (stock.code.clone(), day)));
    }
    let dates = basic
        .rows
        .iter()
        .map(|row| (row[0].as_str(), (row[2].as_str(), row[3].as_str())));
    let dates: HashMap<&str, (&str, &str)> = dates.collect();
    let held = layers_of(store)?;
    let before = due(&held, last, basic, &spans);
    let owes = |bars: &HashMap<String, i32>, from: usize| {
        let now = due(&widen(&held, added, calendar[from]), last, basic, &spans);
        owed((&before, &now), |code| bars.get(code).copied(), calendar, basic)
    };

    let reached = reach(&held, added).map(|since| calendar.partition_point(|&day| day < since));
    let mut end = reached.unwrap_or(calendar.len());
    let mut from = end;
    let mut shares: Vec<Share> = Vec::new();
    while end > 0 && !owes(&bars, 0).is_empty() {
        from = calendar.partition_point(|&day| day < first_of(calendar[from - 1]));
        let stocks = owes(&bars, from);
        if stocks.is_empty() {
            continue;
        }
        let new = stocks.iter().filter(|stock| !bars.contains_key(&stock.code)).count();
        let listed = stocks.iter().map(|stock| (stock, listed_days(stock, calendar, &dates)));
        let listed: Vec<(&Wanted, Range<usize>)> = listed.filter(|(_, days)| !days.is_empty()).collect();
        bars.extend(
            listed
                .iter()
                .map(|(stock, days)| (stock.code.clone(), calendar[days.start])),
        );
        shares.push(Share {
            rows: listed.iter().map(|(_, days)| days.len()).sum(),
            days: from..end,
            stocks: stocks.into_iter().map(|stock| stock.code).collect(),
            new,
        });
        end = from;
    }
    match shares.last_mut() {
        Some(share) => share.days.start = 0,
        None if end > 0 => shares.push(Share {
            days: 0..end,
            stocks: Vec::new(),
            new: 0,
            rows: 0,
        }),
        None => {}
    }
    Ok(shares)
}

/// The days a stock lacks between its listing and its delisting, by their places in calendar.
fn listed_days(stock: &Wanted, calendar: &[i32], dates: &HashMap<&str, (&str, &str)>) -> Range<usize> {
    let (listed, delisted) = dates.get(&*to_baostock(&stock.code)).copied().unwrap_or_default();
    let first = parse_iso(listed).map_or(stock.first, |day| day.max(stock.first));
    let last = parse_iso(delisted).map_or(stock.last, |day| day.min(stock.last));
    let place = |day: i32| calendar.partition_point(|&known| known < day);
    place(first)..place(last + 1).max(place(first))
}
