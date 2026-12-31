//! What a job asks for stock by stock. A stock whose requests fail while others' are answered is put aside and asked
//! for once more after the rest; several failing one after the other mean that BaoStock is down, which is waited for.
//!
//! BaoStock has a row of every listed stock for each trading day, a suspended one's too: by the calendar and the
//! stock's listing dates an answer that lacks some shows, and is asked for once more too. What is missing after that a
//! version does without, as long as it is little ([`enough`]), and says so (merge::Lacking).

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use serde_json::json;
use wq_source::{Error, Query, Table, Trouble};
use wq_store::date::{iso, parse_iso};

use crate::downloads::Downloads;
use crate::merge::codes::board;
use crate::merge::names::{FIELDS, STOCK_TYPE};
use crate::merge::{self, Wanted, from_baostock, to_baostock};
use crate::update::{Failure, Result, part, source};

/// So many stocks failing one after the other is BaoStock's fault, not theirs.
const IN_A_ROW: usize = 5;
/// How often BaoStock may turn out to be down at the same stock before that one is put aside after all.
const RETURNS: u8 = 3;
/// A version goes without one stock in so many that no request was answered about, and without one day in so many of
/// those whose answers lack some; without so few stocks of either kind in any case. Of 2000 BaoStock lacks a day or two
/// of 33 stocks for good: many of the stocks listed then, and few of their days.
const ONE_IN: usize = 100;
const UNANSWERED: usize = 1;
const INCOMPLETE: usize = 5;

/// The stocks BaoStock lists: when each was listed and delisted.
pub(crate) struct Listed<'a>(HashMap<&'a str, &'a [String]>);

impl<'a> Listed<'a> {
    /// Of query_stock_basic's answer.
    pub fn of(basic: &'a Table) -> Listed<'a> {
        let rows = basic.rows.iter().filter(|row| row.len() == FIELDS.len());
        Listed(rows.map(|row| (row[0].as_str(), row.as_slice())).collect())
    }

    fn row(&self, code: &str) -> Option<&'a [String]> {
        self.0.get(to_baostock(code).as_str()).copied()
    }

    /// Those of the trading days a stock is wanted of on which it was listed; none where BaoStock does not say when.
    pub fn days<'d>(&self, stock: &Wanted, days: &'d [i32]) -> &'d [i32] {
        let own = &days[days.partition_point(|&day| day < stock.first)..days.partition_point(|&day| day <= stock.last)];
        let Some(row) = self.row(&stock.code) else { return &[] };
        let Some(listed) = parse_iso(&row[2]) else { return &[] };
        let delisted = parse_iso(&row[3]).unwrap_or(i32::MAX);
        let until = own.partition_point(|&day| day < delisted);
        &own[own.partition_point(|&day| day < listed).min(until)..until]
    }

    /// Whether a stock was delisted by a day: it has no row after it.
    pub fn is_gone(&self, code: &str, day: i32) -> bool {
        self.row(code)
            .is_some_and(|row| !row[3].is_empty() && row[3] <= iso(day))
    }

    pub fn name(&self, code: &str) -> Option<String> {
        self.row(code).map(|row| row[1].clone()).filter(|name| !name.is_empty())
    }

    /// How many stocks were listed on a day.
    pub fn count(&self, day: i32) -> usize {
        let day = iso(day);
        let is_stock =
            |row: &[String]| row[4] == STOCK_TYPE && from_baostock(&row[0]).is_some_and(|code| board(&code).is_some());
        let was_listed = |row: &[String]| !row[2].is_empty() && row[2] <= day && (row[3].is_empty() || day < row[3]);
        self.0.values().filter(|row| is_stock(row) && was_listed(row)).count()
    }
}

/// The trading days of an answer's stocks.
pub(crate) struct Days<'a> {
    /// The stages that say how far the download is, of their days and of their factor tables.
    pub stages: [&'static str; 2],
    pub days: &'a [i32],
    pub listed: &'a Listed<'a>,
    /// BaoStock has all of them. Otherwise it has them up to the last one any stock has a row on.
    pub published: bool,
}

/// What came of a stock's days.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Came {
    /// How many rows; None where no request was answered.
    pub rows: Option<usize>,
    /// The days without one.
    pub missing: Vec<i32>,
}

impl Came {
    pub fn of(table: &Table, days: &[i32]) -> Came {
        let dates = table.rows.iter().filter_map(|row| row.first());
        let has: HashSet<&str> = dates.map(String::as_str).collect();
        let missing = days.iter().copied().filter(|&day| !has.contains(iso(day).as_str()));
        Came {
            rows: Some(table.len()),
            missing: missing.collect(),
        }
    }

    fn none(days: &[i32]) -> Came {
        Came {
            rows: None,
            missing: days.to_vec(),
        }
    }
}

impl Downloads {
    /// Each answer to ask, which gets the number of a stock and how many are done; None for a stock whose requests
    /// failed again after the rest. A failure that is not of BaoStock, or that waiting would not mend, ends it.
    pub fn each<T>(
        &mut self,
        count: usize,
        mut ask: impl FnMut(&mut Self, usize, usize) -> Result<T>,
    ) -> Result<Vec<Option<T>>> {
        let mut answers: Vec<Option<T>> = std::iter::repeat_with(|| None).take(count).collect();
        let mut returned = vec![0; count];
        let mut ahead: VecDeque<usize> = (0..count).collect();
        let mut done = 0;
        for how in ["先放到一边，下完别的再试", "再试了一次，还是没有取到"] {
            // those that failed, and of them the ones since the last request that was answered
            let (mut aside, mut row) = (Vec::new(), Vec::new());
            while let Some(n) = ahead.pop_front() {
                self.go_on()?;
                self.source.try_twice();
                let sent = self.source.requests();
                match ask(self, n, done) {
                    Ok(answer) => {
                        answers[n] = Some(answer);
                        done += 1;
                        if self.source.requests() > sent {
                            row.clear();
                        }
                        continue;
                    }
                    Err(Failure::Source(error @ Error::TakenOver)) if self.watch.is_patient() => {
                        self.rest(error)?;
                        ahead.push_front(n);
                        continue;
                    }
                    Err(failure) if !failure.is_of_one_request() => return Err(failure),
                    Err(Failure::Source(error)) if error.trouble() == Some(Trouble::BadRequest) => row.clear(),
                    Err(_) => row.push(n),
                }
                aside.push(n);
                if row.len() < IN_A_ROW && !self.source.is_outside() {
                    continue;
                }
                let failed = std::mem::take(&mut row);
                if self.was_down()? {
                    let back: Vec<usize> = failed.into_iter().filter(|&n| returned[n] < RETURNS).collect();
                    aside.retain(|n| !back.contains(n));
                    for n in back.into_iter().rev() {
                        returned[n] += 1;
                        ahead.push_front(n);
                    }
                }
            }
            if !aside.is_empty() {
                self.watch.note(&format!("{} 只股票{how}", aside.len()));
            }
            ahead = aside.into();
        }
        self.source.be_patient();
        Ok(answers)
    }

    /// Ask for something BaoStock answered before until it does again: whether it failed at that too.
    fn was_down(&mut self) -> Result<bool> {
        let failed = self.source.failures();
        self.ask(|source, _| source.probe())?;
        Ok(self.source.failures() > failed)
    }

    /// Download each stock's days: read gives its answer as it may be kept in several parts. One that lacks rows is
    /// asked for once more, whole, and the fuller one kept. hear gets each answer, a fuller one after the first.
    pub fn histories(
        &mut self,
        stocks: &[Wanted],
        about: &Days<'_>,
        mut read: impl FnMut(&mut Self, &Wanted) -> Result<Table>,
        mut hear: impl FnMut(&str, Table),
    ) -> Result<Vec<Came>> {
        let days = |stock: &Wanted| about.listed.days(stock, about.days);
        let total = stocks.len();
        let mut reached = if about.published { i32::MAX } else { i32::MIN };
        let found = self.each(total, |job, n, done| {
            let stock = &stocks[n];
            job.at_stock(about.stages[0], &stock.code, (done, total));
            let sent = job.source.requests();
            let table = read(job, stock)?;
            job.pace.costs(job.source.requests() > sent);
            let last = table.rows.last().and_then(|row| parse_iso(row.first()?));
            reached = reached.max(last.unwrap_or(i32::MIN));
            let came = Came::of(&table, days(stock));
            hear(&stock.code, table);
            Ok(came)
        })?;
        let found = found.into_iter().zip(stocks);
        let mut came: Vec<Came> = found
            .map(|(came, stock)| came.unwrap_or_else(|| Came::none(days(stock))))
            .collect();
        came.iter_mut()
            .for_each(|came| came.missing.retain(|&day| day <= reached));
        let is_short = |came: &Came| came.rows.is_some() && !came.missing.is_empty();
        let short: Vec<usize> = (0..total).filter(|&n| is_short(&came[n])).collect();
        let fuller = self.each(short.len(), |job, n, _| {
            let (stock, rows) = (&stocks[short[n]], came[short[n]].rows);
            let query = whole(stock);
            let Some(table) = job.source.if_fuller(&query, rows.unwrap_or(0))? else {
                return Ok(None);
            };
            job.checked(&query, merge::check_history(&stock.code, &table))?;
            Ok(Some(table))
        })?;
        for (n, table) in short.into_iter().zip(fuller) {
            if let Some(table) = table.flatten() {
                came[n] = Came::of(&table, days(&stocks[n]));
                hear(&stocks[n].code, table);
            }
        }
        came.iter_mut()
            .for_each(|came| came.missing.retain(|&day| day <= reached));
        self.watch
            .downloaded(came.iter().filter(|came| came.rows.is_some()).count(), total);
        Ok(came)
    }

    /// The done-th of so many stocks is next.
    fn at_stock(&mut self, stage: &'static str, code: &str, (done, total): (usize, usize)) {
        self.watch.downloaded(done, total);
        let progress = json!({"code": code, "done": done, "total": total});
        self.pace.at(stage, part(done, total), progress);
    }

    /// A stock's days, from the answer kept or from BaoStock.
    pub fn history(&mut self, code: &str, query: &Query) -> Result<Table> {
        let rows = self.source.got(query, self.settled)?;
        self.checked(query, merge::check_history(code, &rows))?;
        Ok(rows)
    }

    /// The factor tables of the stocks with a row, each as of a day: a table without events is kept too, and asked for
    /// once more where the stock's days, which history reads, show one. A stock without an answer lacks all of its
    /// days from here on: its prices could not be compared with one another.
    pub fn factors(
        &mut self,
        (stocks, came): (&[Wanted], &mut [Came]),
        about: &Days<'_>,
        as_of: impl Fn(&str) -> i32,
        history: impl Fn(&mut Self, &Wanted) -> Result<Table>,
    ) -> Result<BTreeMap<String, Table>> {
        let with_rows: Vec<usize> = (0..stocks.len())
            .filter(|&n| came[n].rows.is_some_and(|rows| rows > 0))
            .collect();
        let total = with_rows.len();
        let tables = self.each(total, |job, n, done| {
            let stock = &stocks[with_rows[n]];
            let progress = json!({"done": done, "total": total});
            job.pace.at(about.stages[1], part(done, total), progress);
            let query = source::factors(&stock.code, &iso(as_of(&stock.code)));
            job.pace.costs(!job.source.has(&query));
            let mut table = job.source.got(&query, true)?;
            if table.is_empty() && has_ex_day(&history(job, stock)?) {
                table = job.source.if_fuller(&query, 0)?.unwrap_or(table);
            }
            job.checked(&query, merge::check_factors(&stock.code, &table))?;
            Ok(table)
        })?;
        let mut found = BTreeMap::new();
        for (n, table) in with_rows.into_iter().zip(tables) {
            match table {
                Some(table) => drop(found.insert(stocks[n].code.clone(), table)),
                None => came[n] = Came::none(about.listed.days(&stocks[n], about.days)),
            }
        }
        Ok(found)
    }
}

/// Whether a stock's days show an adjustment event: a previous close other than the close of the day before.
fn has_ex_day(rows: &Table) -> bool {
    let column = |name: &str| rows.fields.iter().position(|field| field == name);
    let (Some(close), Some(preclose)) = (column("close"), column("preclose")) else {
        return false;
    };
    let prices = rows.rows.windows(2).map(|days| (&days[0][close], &days[1][preclose]));
    let price = |text: &str| text.parse::<f64>().ok();
    prices
        .filter_map(|(close, preclose)| Some((price(close)?, price(preclose)?)))
        .any(|(close, preclose)| (close - preclose).abs() > 0.005)
}

/// The request for all of a stock's days.
pub(crate) fn whole(stock: &Wanted) -> Query {
    source::bars(&stock.code, &merge::HISTORY_FIELDS, &iso(stock.first), &iso(stock.last))
}

/// Whether a day's rows, of so many stocks listed then, are all there is to come: BaoStock may still be loading them.
/// A few stocks lack theirs on any day.
pub(crate) fn is_whole(rows: usize, listed: usize) -> bool {
    let lacking = listed.saturating_sub(rows);
    lacking < INCOMPLETE || lacking * 10 <= listed
}

/// What a job asked for of each stock, with its name and the days that did not come: for merge::lacking_after.
pub(crate) type Asked = Vec<(Wanted, Option<String>, Vec<i32>)>;

/// What was asked for and came, where a version can do without what did not: Failure::Missing where that is too much.
pub(crate) fn enough(stocks: &[Wanted], came: &[Came], about: &Days<'_>) -> Result<Asked> {
    let missing = |(stock, came): (&Wanted, &Came)| match came {
        Came { rows: None, missing } if missing.is_empty() => vec![stock.first, stock.last], // of an unknown stock
        came => came.missing.clone(),
    };
    let all = stocks.iter().zip(came);
    let asked: Asked = all
        .map(|(stock, came)| (stock.clone(), about.listed.name(&stock.code), missing((stock, came))))
        .collect();
    let unanswered = came.iter().filter(|came| came.rows.is_none()).count();
    let short = came
        .iter()
        .filter(|came| came.rows.is_some() && !came.missing.is_empty());
    let (incomplete, lacking) = short.fold((0, 0), |(n, days), came| (n + 1, days + came.missing.len()));
    let expected: usize = stocks
        .iter()
        .map(|stock| about.listed.days(stock, about.days).len())
        .sum();
    if unanswered <= UNANSWERED.max(stocks.len() / ONE_IN) && (incomplete <= INCOMPLETE || lacking <= expected / ONE_IN)
    {
        return Ok(asked);
    }
    Err(Failure::Missing {
        stocks: merge::lacking_after(Vec::new(), &asked, about.days),
        of: stocks.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(code: &str) -> Wanted {
        Wanted {
            code: code.into(),
            first: 10,
            last: 20,
        }
    }

    fn basic(stocks: &[(&str, &str, &str)]) -> Table {
        let row = |&(code, listed, delisted): &(&str, &str, &str)| {
            [code, "", listed, delisted, "1", "1"].map(String::from).to_vec()
        };
        Table {
            fields: FIELDS.map(String::from).to_vec(),
            rows: stocks.iter().map(row).collect(),
        }
    }

    /// Days 8 to 22 since 1970, the even ones trading days, of a stock wanted from 10 to 20.
    #[test]
    fn a_stock_has_a_row_of_each_trading_day_from_its_listing_until_it_is_delisted() {
        let days: Vec<i32> = (4..=11).map(|n| n * 2).collect();
        let of = |listed: &str, delisted: &str| {
            let basic = basic(&[("sh.600000", listed, delisted)]);
            Listed::of(&basic).days(&wanted("600000.SH"), &days).to_vec()
        };
        assert_eq!(of("1960-01-01", ""), [10, 12, 14, 16, 18, 20]);
        assert_eq!(
            of("1970-01-13", "1970-01-17"),
            [12, 14],
            "from day 12 on and before day 16"
        );
        assert!(of("1970-01-23", "").is_empty(), "listed later");
        assert!(of("", "").is_empty(), "BaoStock does not say when");
        assert!(Listed::of(&basic(&[])).days(&wanted("600000.SH"), &days).is_empty());
    }

    /// Stocks of a hundred days each. Of 300 three without an answer are few, four are not; of 20 one is, two are not.
    /// Five that lack all but a day are few in any case; of 20 stocks' 2,000 days 20 are, and 21 are not.
    #[test]
    fn a_version_goes_without_one_stock_or_day_in_a_hundred_and_a_few_stocks_in_any_case() {
        let days: Vec<i32> = (10_000..10_100).collect();
        let code = |n: usize| format!("{:06}.SH", 600_000 + n);
        let few = |stocks: usize, unanswered: usize, (incomplete, lacks): (usize, usize)| {
            let codes: Vec<String> = (0..stocks).map(|n| to_baostock(&code(n))).collect();
            let rows: Vec<_> = codes.iter().map(|code| (code.as_str(), "1990-01-01", "")).collect();
            let basic = basic(&rows);
            let about = Days {
                stages: [""; 2],
                days: &days,
                listed: &Listed::of(&basic),
                published: true,
            };
            let (first, last) = (days[0], days[99]);
            let wanted: Vec<Wanted> = (0..stocks)
                .map(|n| Wanted {
                    code: code(n),
                    first,
                    last,
                })
                .collect();
            let came = |n: usize| match n {
                n if n < unanswered => Came::none(&days),
                n if n < unanswered + incomplete => Came {
                    rows: Some(100 - lacks),
                    missing: days[..lacks].to_vec(),
                },
                _ => Came {
                    rows: Some(100),
                    missing: Vec::new(),
                },
            };
            let came: Vec<Came> = (0..stocks).map(came).collect();
            match enough(&wanted, &came, &about) {
                Ok(_) => true,
                Err(Failure::Missing { stocks: missing, of }) => {
                    assert_eq!((missing.len(), of), (unanswered + incomplete, stocks));
                    false
                }
                Err(failure) => panic!("{failure:?}"),
            }
        };
        let none = (0, 0);
        assert_eq!([few(300, 3, none), few(300, 4, none)], [true, false]);
        assert_eq!([few(20, 1, none), few(20, 2, none)], [true, false]);
        assert_eq!([few(20, 1, (5, 99)), few(20, 0, (6, 99))], [true, false]);
        assert_eq!([few(20, 0, (10, 2)), few(20, 0, (7, 3))], [true, false]);
    }
}
