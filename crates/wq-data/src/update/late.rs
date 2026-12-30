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
use crate::merge::{self, Gaps, Histories, Late, Wanted};
use crate::stocks::{Came, whole};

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
            .recover(days, &mut failed)
            .and_then(|()| self.fill_all(days, &mut failed));
        self.outcome.unfilled = done.err().or(failed.last);
    }

    /// The days the data lacks of the stocks BaoStock gave no whole answer of before, as a version of its own. Not
    /// those this update was not given: it asked for them twice.
    fn recover(&mut self, watched: &[i32], failed: &mut Failed) -> Result<()> {
        let store = Store::open(self.root)?;
        let lacking = merge::lacking(&store)?;
        let mut owed = lacking.clone();
        owed.retain(|stock| self.owed.iter().any(|owed| owed.code == stock.code));
        if owed.is_empty() {
            return Ok(());
        }
        let Some(basic) = self.listed_now(failed)? else {
            return Ok(());
        };
        let gaps = merge::gaps_of(&store, &owed)?;
        let gaps: Vec<(String, Vec<i32>)> = gaps.into_iter().map(|(stock, days)| (stock.code, days)).collect();
        let mut histories = Histories::filling(&store, gaps.clone(), (Table::clone(&basic), PACKAGE_VERSION))?;
        let (stocks, days) = (histories.stocks().to_vec(), store.calendar());
        self.downloads
            .pace
            .plan(&[("update_late", stocks.len() as f64 * SECONDS_PER_STOCK), MERGE, COMMIT]);
        let last = days[days.len() - 1];
        let (mut factors, mut asked) = (BTreeMap::new(), Vec::new());
        for (done, (stock, (_, missing))) in stocks.iter().zip(&gaps).enumerate() {
            self.searching(done, stocks.len())?;
            let Some((rows, table)) = failed.unless(whole_stock(&mut self.downloads.source, stock, last))? else {
                continue;
            };
            asked.push((stock.clone(), None, Came::of(&rows, missing).missing));
            if !rows.is_empty() {
                histories.stock(&stock.code, &rows)?;
                factors.insert(stock.code.clone(), table);
            }
        }
        let filled = histories.filled()?;
        if filled.is_empty() {
            return Ok(());
        }
        self.downloads.pace.at("update_merge", 0.0, json!({}));
        let mut plan = histories.finish(&factors)?;
        plan.lacks(&merge::lacking_after(lacking, &asked, days));
        drop(store);
        self.commit(plan)?;
        for (code, days) in filled {
            let (late, before): (Vec<i32>, Vec<i32>) = days.iter().partition(|day| watched.contains(day));
            for day in late {
                self.outcome.filled.entry(day).or_default().push(code.clone());
            }
            if !before.is_empty() {
                self.outcome.recovered.insert(code);
            }
        }
        Ok(())
    }

    fn fill_all(&mut self, days: &[i32], failed: &mut Failed) -> Result<()> {
        let store = Store::open(self.root)?;
        let gaps = merge::gaps(&store, days)?;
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
        for (&day, codes) in late.filled() {
            self.outcome
                .filled
                .entry(day)
                .or_default()
                .extend(codes.iter().cloned());
        }
        let plan = late.finish()?;
        drop(store);
        self.commit(plan)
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
