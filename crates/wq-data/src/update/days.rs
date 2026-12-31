//! The days an update adds. A merge holds the rows of all of its days, so many days come as several versions, each one
//! downloaded, merged and committed before the next is asked for; the last holds what one version of them all would.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use serde_json::json;
use wq_source::protocol::PACKAGE_VERSION;
use wq_source::{Query, Table};
use wq_store::Store;
use wq_store::date::{iso, parse_iso};
use wq_store::issue_kinds::issue_kind;
use wq_store::scope::held;

use super::factors::Span;
use super::pace::{Expected, Pace};
use super::source::{self, INDEXES};
use super::{COMMIT, FACTOR_SECONDS, INDEXES_SECONDS, MERGE, Outcome, Result, SECONDS_PER_STOCK, Update, part, rest};
use crate::downloads::Downloads;
use crate::merge::own::Seam;
use crate::merge::{self, Day, MergeError, Params, RawInput, Wanted};
use crate::stocks::{Asked, Days, Listed, enough, whole};

/// The most days a version adds: those of a whole market take some 0.7 GB.
pub const MOST_DAYS: usize = 250;
/// One day's rows of every stock (59.8 s, BaoStock's probe of 2026-11-14).
pub(super) const SECONDS_PER_DAY: f64 = 60.0;
/// Stocks with an adjustment event on a trading day (21 over the year to 2026-11-06).
const EVENTS_PER_DAY: usize = 20;

/// What an update knows of its days before the first version of them.
struct Due {
    /// Each stock's rows of the days not added yet, of a data scope that is lists alone.
    histories: Option<BTreeMap<String, Table>>,
    /// What was asked for of those stocks, and did not come.
    asked: Asked,
    rows: Rows,
    costs: Costs,
}

/// What an update's days are expected to take.
struct Costs {
    days: usize,
    /// The most days a version adds.
    most: usize,
    /// How long a day's rows take: nothing where each stock's history is there.
    of_a_day: f64,
    stocks: usize,
}

impl Costs {
    /// The seconds the factor tables of some days take, counted from the first one: each stock's is asked for once.
    fn factors(&self, days: Range<usize>) -> f64 {
        let tables = |days: usize| (days * EVENTS_PER_DAY).min(self.stocks);
        (tables(days.end) - tables(days.start)) as f64 * FACTOR_SECONDS
    }

    /// The seconds all takes that is to be done for the days after the first ones.
    fn after(&self, first: usize) -> f64 {
        let days = self.days - first;
        let versions = days.div_ceil(self.most) as f64;
        days as f64 * self.of_a_day + self.factors(first..self.days) + versions * (INDEXES_SECONDS + MERGE.1 + COMMIT.1)
    }
}

/// How many problems of each kind, or bars of each index.
type Counts = BTreeMap<String, usize>;

impl Outcome {
    /// Counts the days of one more version, its problems and its index bars. Of the kinds a merge finds anew in all of
    /// the data, the last version's count holds those of the versions before.
    fn add(&mut self, days: &[i32], (issues, indexes): (Counts, Counts)) {
        self.days.extend(days);
        self.issues
            .retain(|kind, _| !issue_kind(kind).is_some_and(|kind| kind.state));
        for (sum, more) in [(&mut self.issues, issues), (&mut self.indexes, indexes)] {
            for (name, count) in more {
                *sum.entry(name).or_default() += count;
            }
        }
    }
}

impl Update<'_> {
    /// The due days BaoStock has, most of them a version.
    pub(super) fn add(&mut self, store: Store, due: &[i32]) -> Result<()> {
        let listed = listed_alone(&store, due.len())?;
        let mut costs = Costs {
            days: due.len(),
            most: self.most,
            of_a_day: if listed.is_some() { 0.0 } else { SECONDS_PER_DAY },
            stocks: listed.as_ref().map_or(store.codes().len(), Vec::len),
        };
        let (histories, asked) = match listed {
            None => (None, Asked::new()),
            Some(stocks) => {
                let (histories, asked) = self.histories(stocks, due, &costs)?;
                (Some(histories), asked)
            }
        };
        let there = match &histories {
            None => self.published(due)?,
            Some(histories) => reached(histories, due),
        };
        if there == 0
            && let Some(mut seam) = Seam::of(&store)?
        {
            seam.look_up(&*self.basic()?, &[])?; // waiting for stocks BaoStock does not know has no end
        }
        self.outcome.waiting = due.get(there).copied();
        costs.days = there;
        let rows = Rows {
            days: there,
            added: 0,
            expected: self.usual_rows(&store),
            fetched: 0,
        };
        let mut known = Due {
            histories,
            asked,
            rows,
            costs,
        };
        let mut due = &due[..there];
        drop(store);
        while !due.is_empty() {
            let (days, later) = due.split_at(due.len().min(self.most));
            let added = self.add_some(days, later, &mut known)?;
            self.outcome.left = later.len();
            if added < days.len() {
                (self.outcome.waiting, self.outcome.left) = (Some(days[added]), 0);
                break;
            }
            if !later.is_empty() {
                // the last version is checked for sure
                let _ = super::check(self.root, self.now, &*self.downloads.watch);
            }
            due = later;
        }
        Ok(())
    }

    /// How many of the due days BaoStock has, by the last ones: which day is the update's last has to be known before
    /// the first of several versions. That of a single one shows as it comes.
    fn published(&mut self, due: &[i32]) -> Result<usize> {
        let mut there = due.len();
        while there > self.most {
            self.go_on()?;
            if self.snapshot(due[there - 1], |_, _| {})?.is_some() {
                break;
            }
            there -= 1;
        }
        Ok(there)
    }

    /// A day's rows; None where BaoStock has none or too few yet. on_page hears how many have come so far.
    fn snapshot(&mut self, day: i32, mut on_page: impl FnMut(&mut Pace, usize)) -> Result<Option<Table>> {
        let listed = Listed::of(&*self.basic()?).count(day);
        let (rows, is_whole) = self.downloads.snapshot(day, listed, &mut on_page)?;
        self.outcome.partly = (!is_whole && !rows.is_empty()).then_some((rows.len(), listed));
        Ok(is_whole.then_some(rows))
    }

    /// The first of the days that BaoStock has, up to all of them, as one version; how many. Later ones come after it.
    fn add_some(&mut self, days: &[i32], later: &[i32], known: &mut Due) -> Result<usize> {
        let store = Store::open(self.root)?;
        let mut raw = RawInput {
            client: PACKAGE_VERSION.into(),
            ..RawInput::default()
        };
        let (from, to) = (self.outcome.days.len(), self.outcome.days.len() + days.len());
        let ahead = known.costs.after(to);
        let there = match &mut known.histories {
            None => {
                let after = rest(known.costs.factors(from..to), ahead, 0);
                self.by_day(days, &after, &mut known.rows, &mut raw)?
            }
            Some(histories) => {
                raw.histories = up_to(histories, days[days.len() - 1], later.is_empty());
                self.events(days, &mut raw)?;
                days.len()
            }
        };
        let (days, later) = (&days[..there], if there < days.len() { &[] } else { later });
        let Some(&last) = days.last() else {
            return Ok(0);
        };
        raw.stock_basic = Some(Table::clone(&*self.basic()?));
        raw.members = self.members(&store, days, later)?;
        let found = merge::ahead(&store, &raw, days)?;
        let factors = found.factors.len() as f64 * FACTOR_SECONDS;
        self.downloads.pace.plan(&rest(factors, ahead, found.joining));
        let span = Span {
            before: store.calendar().last().copied().unwrap_or(0),
            last,
            end: later.last().copied().unwrap_or(last),
            events: &raw.daily_factors,
        };
        raw.factors = self.factor_tables(&store, &found.factors, &span)?;
        raw.index_bars = self.index_bars(&store, days)?;
        self.go_on()?;
        self.downloads.pace.at("update_merge", 0.0, json!({}));
        let params = Params {
            factor_codes: found.factors,
            days: days.to_vec(),
        };
        let mut plan = merge::plan(&store, raw, &params)?;
        let calendar = [store.calendar(), days].concat();
        let asked = up_to_day(&known.asked, (days[0], last));
        plan.lacks(&merge::lacking_after(merge::lacking(&store)?, &asked, &calendar));
        let counts = (plan.added.clone(), plan.index_bars_added(&store)?);
        let behind = plan.indexes_behind();
        drop(store);
        self.commit(plan)?;
        self.downloads.source.trust();
        self.downloads.pace.about(json!({"last_day": iso(last)}));
        self.outcome.add(days, counts);
        self.outcome.indexes_behind = behind;
        Ok(there)
    }

    /// Every stock's rows of each day and its adjustment events, up to the first day BaoStock has no row of; how many
    /// days it has. After is what comes then.
    fn by_day(&mut self, days: &[i32], after: &[Expected], rows: &mut Rows, raw: &mut RawInput) -> Result<usize> {
        let all = days.len();
        let seconds = all as f64 * SECONDS_PER_DAY;
        self.downloads
            .pace
            .plan(&[&[("update_snapshot", seconds)], after].concat());
        for (n, &day) in days.iter().enumerate() {
            self.go_on()?;
            let text = iso(day);
            rows.say(&mut self.downloads.pace, (n, all, &text), 0, false);
            let found = self.snapshot(day, |pace, found| rows.say(pace, (n, all, &text), found, false))?;
            let Some(snapshot) = found else { return Ok(n) };
            let read = Day::read(day, &snapshot, PACKAGE_VERSION).map_err(|stop| {
                self.downloads.source.refuse(&Query::daily_snapshot(&text));
                MergeError::Stop(stop)
            })?;
            rows.say(&mut self.downloads.pace, (n, all, &text), snapshot.len(), true);
            raw.snapshots.insert(day, read);
            self.events(&[day], raw)?;
        }
        rows.added += all;
        Ok(all)
    }

    /// The indexes' bars from the first day each lacks to the last of the days.
    fn index_bars(&mut self, store: &Store, days: &[i32]) -> Result<BTreeMap<String, Table>> {
        self.downloads.pace.at("update_indexes", 0.0, json!({}));
        let mut found = BTreeMap::new();
        for (index, _) in INDEXES {
            let first = merge::index_lacks(store, index)?.first().copied().unwrap_or(days[0]);
            let bars = source::bars(index, &merge::INDEX_FIELDS, &iso(first), &iso(days[days.len() - 1]));
            let since = store.calendar().partition_point(|&day| day < first);
            let wanted = [&store.calendar()[since..], days].concat();
            found.insert(index.into(), self.downloads.index_bars(&bars, &wanted)?);
        }
        Ok(found)
    }

    /// The adjustment events of some days.
    fn events(&mut self, days: &[i32], raw: &mut RawInput) -> Result<()> {
        for &day in days {
            let events = self.downloads.get(Query::daily_adjust_factor(&iso(day)))?;
            raw.daily_factors.insert(day, events);
        }
        Ok(())
    }

    /// The rows a day usually has: the last day's, else the stocks BaoStock listed, else the data's.
    fn usual_rows(&self, store: &Store) -> usize {
        let last = store.calendar()[store.calendar().len() - 1];
        let kept = [Query::daily_snapshot(&iso(last)), Query::stock_basic()];
        let found = kept.iter().find_map(|query| self.downloads.source.kept(query));
        found.map_or(store.codes().len(), |table| table.len())
    }

    /// Each stock's rows over the due days, and what of them did not come.
    fn histories(
        &mut self,
        stocks: Vec<String>,
        due: &[i32],
        costs: &Costs,
    ) -> Result<(BTreeMap<String, Table>, Asked)> {
        let seconds = stocks.len() as f64 * SECONDS_PER_STOCK;
        self.downloads
            .pace
            .plan(&[("update_stocks", seconds), ("later", costs.after(0))]);
        let (first, last) = (due[0], due[due.len() - 1]);
        let stocks: Vec<Wanted> = stocks.into_iter().map(|code| Wanted { code, first, last }).collect();
        let basic = self.basic()?;
        let about = Days {
            stages: ["update_stocks", "update_factors"],
            days: due,
            listed: &Listed::of(&basic),
            published: false,
        };
        let mut histories = BTreeMap::new();
        let read = |job: &mut Downloads, stock: &Wanted| job.history(&stock.code, &whole(stock));
        let hear = |code: &str, table| drop(histories.insert(code.to_string(), table));
        let came = self.downloads.histories(&stocks, &about, read, hear)?;
        Ok((histories, enough(&stocks, &came, &about)?))
    }

    /// Each index's member lists that say who was one on the days: those a merge of them and the later ones would ask
    /// for, up to the first after the days, as its date may be one of them.
    fn members(&mut self, store: &Store, days: &[i32], later: &[i32]) -> Result<Members> {
        let mut asked = merge::days_to_ask(store.calendar().last().copied(), &[days, later].concat());
        asked.truncate(asked.partition_point(|day| *day <= days[days.len() - 1]) + 1);
        let mut members = Members::new();
        for (index, list) in INDEXES {
            let lists = asked.iter().map(|&day| Ok((day, self.downloads.get(list(&iso(day)))?)));
            members.insert(index.into(), lists.collect::<Result<_>>()?);
        }
        Ok(members)
    }
}

/// Each index's member lists by the day they were asked for.
type Members = BTreeMap<String, BTreeMap<i32, Table>>;

/// How many of the due days are not after the last one that a stock has a row on.
fn reached(histories: &BTreeMap<String, Table>, due: &[i32]) -> usize {
    let rows = histories.values().flat_map(|table| &table.rows);
    let last = rows.filter_map(|row| parse_iso(row.first()?)).max();
    due.partition_point(|day| Some(*day) <= last)
}

/// Takes each stock's rows up to a day out of its history, with all the others where that is the last.
fn up_to(histories: &mut BTreeMap<String, Table>, last: i32, all: bool) -> BTreeMap<String, Table> {
    let is_later = |row: &Vec<String>| !all && row.first().and_then(|day| parse_iso(day)).is_none_or(|day| day > last);
    let take = |(code, table): (&String, &mut Table)| {
        let (later, rows) = std::mem::take(&mut table.rows).into_iter().partition(is_later);
        table.rows = later;
        let fields = table.fields.clone();
        (code.clone(), Table { fields, rows })
    };
    histories.iter_mut().map(take).collect()
}

/// What was asked for of some days, of what was asked for of more.
fn up_to_day(asked: &Asked, (first, last): (i32, i32)) -> Asked {
    let part = |(wanted, name, missing): &(Wanted, Option<String>, Vec<i32>)| {
        let code = wanted.code.clone();
        let missing = missing
            .iter()
            .copied()
            .filter(|day| (first..=last).contains(day))
            .collect();
        (Wanted { code, first, last }, name.clone(), missing)
    };
    asked.iter().map(part).collect()
}

/// The stocks of a data scope that is lists alone, where to ask for each one's days costs less than for every stock's
/// on each day; None otherwise.
fn listed_alone(store: &Store, days: usize) -> Result<Option<Vec<String>>> {
    let layers = held(store.doc()).map_err(wq_store::Error::Invalid)?;
    let lists = layers
        .iter()
        .all(|layer| !layer.scope.all && layer.scope.indexes.is_empty());
    let mut stocks: BTreeSet<String> = layers.into_iter().flat_map(|layer| layer.scope.stocks).collect();
    if let Some(seam) = Seam::of(store)? {
        stocks.retain(|code| !seam.leaves_out(code));
    }
    let cheaper = stocks.len() as f64 * SECONDS_PER_STOCK < days as f64 * SECONDS_PER_DAY;
    Ok((lists && cheaper).then(|| stocks.into_iter().collect()))
}

/// The days' stage counted in rows: those of the days done, and those a day is expected to have (as many as the day
/// before it) until its last page is in.
struct Rows {
    /// All of the update's days, and those of the versions made.
    days: usize,
    added: usize,
    expected: usize,
    fetched: usize,
}

impl Rows {
    /// Day n (from 0) of a version's days has some rows so far; all of them once it is done.
    fn say(&mut self, pace: &mut Pace, (n, all, day): (usize, usize, &str), rows: usize, done: bool) {
        let usual = if done { rows } else { rows.max(self.expected) };
        let of_day = if done {
            1.0
        } else {
            (part(rows, self.expected)).min(1.0)
        };
        let params = json!({
            "day": day,
            "day_n": self.added + n + 1,
            "days": self.days,
            "day_rows": rows,
            "day_total": usual,
            "rows": self.fetched + rows,
            "rows_total": self.fetched + usual * (self.days - self.added - n),
        });
        pace.at("update_snapshot", (n as f64 + of_day) / all as f64, params);
        if done {
            self.fetched += rows;
            self.expected = rows;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 720 days of 5,600 stocks: 5,000 tables are for the first 250 days, the other 600 for the next.
    #[test]
    fn a_stock_s_factor_table_is_expected_once() {
        let costs = Costs {
            days: 720,
            most: 250,
            of_a_day: 60.0,
            stocks: 5600,
        };
        let tables = |days: Range<usize>| costs.factors(days) / FACTOR_SECONDS;
        assert_eq!(
            [tables(0..250), tables(250..500), tables(500..720)],
            [5000.0, 600.0, 0.0]
        );
        let versions = |n: f64| n * (INDEXES_SECONDS + MERGE.1 + COMMIT.1);
        assert_eq!(costs.after(250), 470.0 * 60.0 + 600.0 * FACTOR_SECONDS + versions(2.0));
        assert_eq!(costs.after(500), 220.0 * 60.0 + versions(1.0));
        let by_stock = Costs { of_a_day: 0.0, ..costs };
        assert_eq!(by_stock.after(500), versions(1.0), "no day is asked for");
    }

    #[test]
    fn a_history_is_given_out_up_to_a_day_and_a_row_without_one_with_the_last() {
        let row = |day: &str| vec![day.to_string()];
        let history = |days: &[&str]| Table {
            fields: vec!["date".into()],
            rows: days.iter().map(|day| row(day)).collect(),
        };
        let all = history(&["2026-01-05", "no day", "2026-01-06", "2026-01-07"]);
        let mut left = BTreeMap::from([("600000.SH".to_string(), all)]);
        let mut take = |day: &str, all: bool| up_to(&mut left, parse_iso(day).unwrap(), all).remove("600000.SH");
        assert_eq!(take("2026-01-06", false), Some(history(&["2026-01-05", "2026-01-06"])));
        assert_eq!(take("2026-01-07", true), Some(history(&["no day", "2026-01-07"])));
    }
}
