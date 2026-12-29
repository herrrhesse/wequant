//! The rows BaoStock published only after an update had asked for their day. Each update looks for them on the last days
//! the data had before it: which rows are missing the data tell, so that BaoStock is asked for those alone.

use std::collections::BTreeSet;

use serde_json::json;
use wq_source::Query;
use wq_source::protocol::PACKAGE_VERSION;
use wq_store::Store;
use wq_store::date::iso;

use super::days::SECONDS_PER_DAY;
use super::{COMMIT, MERGE, Result, SECONDS_PER_STOCK, Update, part, source};
use crate::merge::{self, Gaps, Late};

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

impl Update<'_> {
    /// Fill the cells of the days that lack their row, where BaoStock has it now. Nothing that keeps this fails the
    /// update, whose other versions are made.
    pub(super) fn fill(&mut self, days: &[i32]) {
        self.outcome.unfilled = self.fill_all(days).err();
    }

    fn fill_all(&mut self, days: &[i32]) -> Result<()> {
        let store = Store::open(self.root)?;
        let gaps = merge::gaps(&store, days)?;
        let (requests, seconds) = requests(&gaps);
        if requests.is_empty() {
            return Ok(());
        }
        self.pace.plan(&[("update_late", seconds), MERGE, COMMIT]);
        let (total, mut found) = (requests.len(), Vec::new());
        for (done, (asked, query)) in requests.into_iter().enumerate() {
            self.go_on()?;
            let progress = json!({"done": done, "total": total});
            self.pace.at("update_late", part(done, total), progress);
            let rows = self.source.fresh(query)?;
            if !rows.is_empty() {
                found.push((asked, rows));
            }
        }
        if found.is_empty() {
            return Ok(());
        }
        self.pace.at("update_merge", 0.0, json!({}));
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
        let (filled, plan) = (late.filled().clone(), late.finish()?);
        drop(store);
        self.commit(plan)?;
        self.outcome.filled = filled;
        Ok(())
    }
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
