//! A stock's factor table holds its events of all years, so one asked for before serves the earlier years too, as long
//! as nothing was added to it: on each trading day since, BaoStock told of the events of that day, and the stock had
//! none. A day whose answer is missing or does not read says nothing, never that there was no event.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use wq_source::{Query, Table};
use wq_store::date::iso;

use super::Pieces;
use crate::downloads::FACTOR_SECONDS;
use crate::merge::{Wanted, check_factors, to_baostock};
use crate::update::Result;
use crate::update::source;

/// A day's events of every stock (0.6 to 0.8 s, BaoStock's probe of 2026-11-14).
const EVENTS_SECONDS: f64 = 0.7;

/// The stocks with an event, as BaoStock writes them, by the day; of the days BaoStock's answer is known of.
#[derive(Default)]
pub struct Events(BTreeMap<i32, HashSet<String>>);

impl Events {
    /// Whether a stock is known to have had none on each of the days.
    fn none_of(&self, code: &str, mut days: impl Iterator<Item = i32>) -> bool {
        let code = to_baostock(code);
        days.all(|day| self.0.get(&day).is_some_and(|stocks| !stocks.contains(&code)))
    }

    fn learn(&mut self, day: i32, answer: &Table) {
        if check_factors("当日", answer).is_ok() {
            self.0
                .insert(day, answer.rows.iter().map(|row| row[0].clone()).collect());
        }
    }
}

impl Pieces<'_> {
    /// Each stock's factor table as of the last day of the version, which trades on the days of calendar.
    pub(super) fn factors(&mut self, stocks: &[Wanted], calendar: &[i32]) -> Result<BTreeMap<String, Table>> {
        let last = calendar[calendar.len() - 1];
        let since = |as_of: i32| {
            calendar[calendar.partition_point(|&day| day <= as_of)..]
                .iter()
                .copied()
        };
        let source = &self.downloads.source;
        let asked = |stock: &Wanted| source.asked_until(&source::factors(&stock.code, &iso(last)));
        let asked: Vec<(&str, Option<i32>)> = stocks.iter().map(|stock| (stock.code.as_str(), asked(stock))).collect();
        let older = asked.iter().filter_map(|(_, as_of)| as_of.filter(|&day| day < last));
        let days: BTreeSet<i32> = older.clone().flat_map(since).collect();
        self.learn(&days, older.count())?;
        // the day each stock's table is to be of: the one it was asked for before, unless that lacks something
        let as_of = |(code, asked): (&str, Option<i32>)| asked.filter(|&day| self.events.none_of(code, since(day)));
        let tables: Vec<(&str, i32)> = asked.into_iter().map(|of| (of.0, as_of(of).unwrap_or(last))).collect();
        let mut factors = BTreeMap::new();
        for (done, (code, as_of)) in tables.iter().enumerate() {
            let table = self.downloads.factors(code, *as_of, (done, tables.len()))?;
            factors.insert(code.to_string(), table);
        }
        Ok(factors)
    }

    /// Learn the events of the days, of those not downloaded only where that costs less than so many tables.
    fn learn(&mut self, days: &BTreeSet<i32>, tables: usize) -> Result<()> {
        let mut unknown = Vec::new();
        for &day in days {
            if self.events.0.contains_key(&day) {
                continue;
            }
            match self.downloads.source.kept(&Query::daily_adjust_factor(&iso(day))) {
                Some(answer) => self.events.learn(day, &answer),
                None => unknown.push(day),
            }
        }
        if unknown.len() as f64 * EVENTS_SECONDS < tables as f64 * FACTOR_SECONDS {
            for day in unknown {
                self.downloads.go_on()?;
                let query = Query::daily_adjust_factor(&iso(day));
                let answer = self.downloads.ask(|source| source.get(query.clone()))?; // none may still come
                self.events.learn(day, &answer);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIELDS: [&str; 5] = [
        "code",
        "dividOperateDate",
        "foreAdjustFactor",
        "backAdjustFactor",
        "adjustFactor",
    ];

    #[test]
    fn a_stock_had_no_event_only_where_each_day_s_answer_reads_and_does_not_name_it() {
        let answer = |fields: &[&str], codes: &[&str]| Table {
            fields: fields.iter().map(|field| field.to_string()).collect(),
            rows: codes
                .iter()
                .map(|code| [code, "", "", "", ""].map(String::from).to_vec())
                .collect(),
        };
        let mut events = Events::default();
        events.learn(1, &answer(&FIELDS, &["sh.600000"]));
        events.learn(2, &answer(&FIELDS, &[]));
        events.learn(3, &answer(&["code", "date", "", "", ""], &["sh.600001"])); // of other fields
        let none = |code: &str, days: &[i32]| events.none_of(code, days.iter().copied());
        assert!(none("600001.SH", &[1, 2]) && none("600000.SH", &[2]) && none("600000.SH", &[]));
        assert!(!none("600000.SH", &[1, 2]), "it had one");
        assert!(!none("600002.SH", &[2, 3]), "an answer that does not read");
        assert!(!none("600002.SH", &[2, 4]), "a day not asked about");
    }
}
