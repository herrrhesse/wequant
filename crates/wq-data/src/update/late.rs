//! What BaoStock did not have when it was asked for it: the rows it published only after an update had asked for their
//! day, which each update looks for on the last days the data had before it, and the stocks it gave no whole answer of
//! (merge::Lacking). Which rows are missing the data tell, so that BaoStock is asked for those alone.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde_json::json;
use wq_source::protocol::PACKAGE_VERSION;
use wq_source::{Query, Table};
use wq_store::Store;
use wq_store::date::iso;

use super::days::SECONDS_PER_DAY;
use super::source::{self, Source};
use super::{COMMIT, Failure, MERGE, Result, SECONDS_PER_STOCK, Update, part};
use crate::merge::{self, Gaps, Histories, Lacking, Late, Wanted};
use crate::stocks::{Came, Listed, whole};

/// How many of the data's last days are looked at.
const DAYS: usize = 5;

/// Whose rows a request is for.
enum Asked {
    Stock(String),
    Day(i32),
}

/// The days of a calendar an update looks at.
pub(super) fn watched(calendar: &[i32]) -> &[i32] {
    &calendar[calendar.len().saturating_sub(DAYS)..]
}

/// So many failed requests end the search: the next update looks again.
const FAILURES: usize = 3;

impl Update<'_> {
    /// Fill the cells of the days that lack their row, and the days of the stocks BaoStock gave no whole answer of
    /// before, where it has them now. It is not waited for, and nothing that keeps this fails the update, whose other
    /// versions are made.
    pub(super) fn fill(&mut self, days: &[i32]) {
        self.downloads.source.try_twice();
        let mut failed = Failed::default();
        let done = self
            .recover(&mut failed)
            .and_then(|()| self.fill_all(days, &mut failed));
        self.outcome.unfilled = done.err().or(failed.last);
    }

    /// The days before their first bar of the stocks the data lacks some of, as a version of its own.
    fn recover(&mut self, failed: &mut Failed) -> Result<()> {
        let store = Store::open(self.root)?;
        let (lacking, owed) = (merge::lacking(&store)?, self.still_owed(&store)?);
        if owed.is_empty() {
            return Ok(());
        }
        let codes = owed.iter().map(|stock| stock.code.as_str()).collect();
        let Some(basic) = self.listed_now(failed)? else {
            return Ok(());
        };
        let begun = Histories::recovering(&store, &codes, (Table::clone(&basic), PACKAGE_VERSION))?;
        let Some(mut histories) = begun else {
            return Ok(());
        };
        let (stocks, days) = (histories.stocks().to_vec(), store.calendar());
        self.downloads
            .pace
            .plan(&[("update_late", stocks.len() as f64 * SECONDS_PER_STOCK), MERGE, COMMIT]);
        let (listed, last) = (Listed::of(&basic), days[days.len() - 1]);
        let (mut factors, mut asked) = (BTreeMap::new(), Vec::new());
        for (done, stock) in stocks.iter().enumerate() {
            self.searching(done, stocks.len())?;
            let of_stock = |source: &mut Source| whole_stock(source, stock, last);
            let Some((rows, table)) = failed.unless(of_stock(&mut self.downloads.source))? else {
                continue;
            };
            asked.push((stock.clone(), None, Came::of(&rows, listed.days(stock, days)).missing));
            if !rows.is_empty() {
                histories.stock(&stock.code, &rows)?;
                factors.insert(stock.code.clone(), table);
            }
        }
        let left = merge::lacking_after(lacking.clone(), &asked, days);
        if left == lacking || factors.is_empty() {
            return Ok(());
        }
        self.downloads.pace.at("update_merge", 0.0, json!({}));
        let mut plan = histories.finish(&factors)?;
        plan.lacks(&left);
        drop(store);
        self.commit(plan)?;
        self.outcome.recovered.extend(factors.into_keys());
        Ok(())
    }

    fn fill_all(&mut self, days: &[i32], failed: &mut Failed) -> Result<()> {
        let store = Store::open(self.root)?;
        let lacking = merge::lacking(&store)?;
        let owed = merge::gaps_of(&store, &self.still_owed(&store)?)?;
        let mut gaps = merge::gaps(&store, days)?;
        for (code, days) in &owed {
            let all = gaps.entry(code.clone()).or_default();
            all.extend(days);
            all.sort_unstable();
            all.dedup();
        }
        let (requests, seconds) = requests(&gaps);
        if requests.is_empty() {
            return Ok(());
        }
        self.downloads.pace.plan(&[("update_late", seconds), MERGE, COMMIT]);
        let (total, mut found) = (requests.len(), Vec::new());
        for (done, (asked, query)) in requests.into_iter().enumerate() {
            self.searching(done, total)?;
            match failed.unless(self.downloads.source.fresh(query))? {
                Some(rows) if !rows.is_empty() => found.push((asked, rows)),
                _ => {}
            }
        }
        if found.is_empty() {
            return Ok(());
        }
        self.downloads.pace.at("update_merge", 0.0, json!({}));
        let mut late = Late::begin(&store, PACKAGE_VERSION, gaps)?;
        for (asked, rows) in &found {
            match asked {
                Asked::Stock(code) => late.stock(code, rows)?,
                Asked::Day(day) => late.day(*day, rows)?,
            }
        }
        if late.filled().is_empty() {
            return Ok(());
        }
        let filled = late.filled().clone();
        let is_filled = |day: &i32, code: &String| filled.get(day).is_some_and(|codes| codes.contains(code));
        let left = owed.iter().map(|(code, days)| {
            let left = days.iter().copied().filter(|day| !is_filled(day, code)).collect();
            let (code, first, last) = (code.clone(), days[0], days[days.len() - 1]);
            (Wanted { code, first, last }, None, left)
        });
        let left = merge::lacking_after(lacking, &left.collect::<Vec<_>>(), store.calendar());
        let mut plan = late.finish()?;
        plan.lacks(&left);
        drop(store);
        self.commit(plan)?;
        for (day, codes) in filled {
            match days.contains(&day) {
                true => drop(self.outcome.filled.insert(day, codes)),
                false => self.outcome.recovered.extend(codes),
            }
        }
        Ok(())
    }

    /// The stocks the data lacks days of, without those this update was not given: it asked for these twice.
    fn still_owed(&self, store: &Store) -> Result<Vec<Lacking>> {
        let mut lacking = merge::lacking(store)?;
        lacking.retain(|stock| self.owed.iter().any(|owed| owed.code == stock.code));
        Ok(lacking)
    }

    /// The stocks' names and dates, not waited for; None where the request failed.
    fn listed_now(&mut self, failed: &mut Failed) -> Result<Option<Arc<Table>>> {
        if self.basic.is_none() {
            let found = failed.unless(self.downloads.source.fresh(Query::stock_basic()))?;
            self.basic = found.map(Arc::new);
        }
        Ok(self.basic.clone())
    }

    fn searching(&mut self, done: usize, total: usize) -> Result<()> {
        self.go_on()?;
        let progress = json!({"done": done, "total": total});
        self.downloads.pace.at("update_late", part(done, total), progress);
        Ok(())
    }
}

/// The requests of the search that failed.
#[derive(Default)]
struct Failed {
    count: usize,
    last: Option<Failure>,
}

impl Failed {
    /// An answer; None where the request failed, which is an error once it is one too many or no other would pass.
    fn unless<T>(&mut self, answer: Result<T>) -> Result<Option<T>> {
        match answer {
            Ok(answer) => Ok(Some(answer)),
            Err(failure) if failure.is_of_one_request() && self.count + 1 < FAILURES => {
                self.count += 1;
                self.last = Some(failure);
                Ok(None)
            }
            Err(failure) => Err(failure),
        }
    }
}

/// All the days a stock is wanted of, the kept answer where BaoStock has no fuller one now, and with any its factors as
/// of the data's last day.
fn whole_stock(source: &mut Source, stock: &Wanted, last: i32) -> Result<(Table, Table)> {
    let query = whole(stock);
    let kept = source.kept(&query).unwrap_or_default();
    let rows = source.if_fuller(&query, kept.len())?.unwrap_or(kept);
    let factors = match rows.is_empty() {
        true => Table::default(),
        false => source.fresh(source::factors(&stock.code, &iso(last)))?,
    };
    Ok((rows, factors))
}

/// The requests for the missing rows and the seconds they take: each stock's days, or each day's stocks where that is
/// less.
fn requests(gaps: &Gaps) -> (Vec<(Asked, Query)>, f64) {
    let days: BTreeSet<i32> = gaps.values().flatten().copied().collect();
    let (by_stock, by_day) = (
        gaps.len() as f64 * SECONDS_PER_STOCK,
        days.len() as f64 * SECONDS_PER_DAY,
    );
    if by_stock > by_day {
        let of_day = |day: i32| (Asked::Day(day), Query::daily_snapshot(&iso(day)));
        return (days.into_iter().map(of_day).collect(), by_day);
    }
    let of_stock = |(code, days): (&String, &Vec<i32>)| {
        let (first, last) = (iso(days[0]), iso(days[days.len() - 1]));
        let bars = source::bars(code, &merge::HISTORY_FIELDS, &first, &last);
        (Asked::Stock(code.clone()), bars)
    };
    (gaps.iter().map(of_stock).collect(), by_stock)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0.8 s a stock and 60 s a day.
    #[test]
    fn many_stocks_rows_of_a_day_are_asked_for_at_once() {
        let missing = |stocks: usize, days: &[i32]| -> Gaps {
            (0..stocks)
                .map(|n| (format!("{:06}.SH", 600_000 + n), days.to_vec()))
                .collect()
        };
        let sent = |stocks, days: &[i32]| requests(&missing(stocks, days)).0.len();
        assert_eq!([sent(0, &[]), sent(75, &[20_000]), sent(76, &[20_000])], [0, 75, 1]);
        assert_eq!([sent(150, &[20_000, 20_001]), sent(151, &[20_000, 20_001])], [150, 2]);
    }
}
