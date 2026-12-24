//! What a BaoStock stand-in answers so that a data directory's update has days to fetch, or a first build a market
//! (feature `fake`, for the tests of the crates above and the frontend's; decision D20: made-up numbers).
//!
//! Every stock and index moves by about one percent a day, with the same index members throughout and no adjustment
//! event. [`after`] goes on where a directory's data ends: some trading days right after its last one; after them no
//! day trades, so an update that has them all is up to date whatever the clock says. [`made_up`] needs no data: every
//! weekday trades, past and to come.

use std::collections::BTreeMap;
use std::path::Path;

use wq_source::fake::{Answer, Answers};
use wq_source::{Query, Table};
use wq_store::date::{iso, parse_iso};
use wq_store::fields::NA_I32;
use wq_store::{Result, Security, Store, TradingDays};

use crate::merge::codes::{is_beijing, to_baostock};
use crate::merge::{factors, indexes, members, names, snapshot};

/// The answers of a market that goes on for some days after the last one of a data directory's current version.
pub fn after(store: &Store, days: usize) -> Result<Answers> {
    Ok(Market::after(store, days)?.answers())
}

/// The answers of a market of so many stocks, at most 6000; one in eight was listed on some day of 2016 to 2025.
pub fn made_up(stocks: usize) -> Answers {
    made_up_until(stocks, parse_iso("2099-12-31").expect("a day"))
}

/// The answers of [`made_up`] before the market has rows of the days after last; its calendar has them.
pub fn made_up_until(stocks: usize, last: i32) -> Answers {
    Market::made_up(stocks, last).answers()
}

struct Market {
    /// The calendar has the days of both, the market rows of the second's alone.
    known: Vec<i32>,
    days: Vec<i32>,
    stocks: Vec<Quoted>,
    indexes: Vec<Quoted>,
    /// Each index's members.
    members: BTreeMap<String, Vec<String>>,
}

/// A stock or an index with its last close, in 0.001 yuan or points.
struct Quoted {
    code: String,
    name: String,
    listed: String,
    delisted: Option<String>,
    close: i32,
}

impl Market {
    fn after(store: &Store, days: usize) -> Result<Market> {
        let known = store.calendar().to_vec();
        let last = known[known.len() - 1];
        let mut members = BTreeMap::<String, Vec<String>>::new();
        for span in members::stored(store)?.into_iter().filter(|span| span.end == last) {
            members.entry(span.index).or_default().push(to_baostock(&span.code));
        }
        let mut closes = BTreeMap::new();
        for ((code, _), bar) in indexes::stored(store)? {
            closes.insert(code, bar.prices[3]); // by date: the last one stays
        }
        let index = |(code, close): (String, i32)| Quoted {
            name: code.clone(),
            listed: iso(known[0]),
            delisted: None,
            close,
            code: to_baostock(&code),
        };
        Ok(Market {
            stocks: stocks(store)?,
            indexes: closes.into_iter().map(index).collect(),
            days: next(store.root(), last).take(days).collect(),
            known,
            members,
        })
    }

    fn made_up(stocks: usize, last: i32) -> Market {
        let day = |text| parse_iso(text).expect("a day");
        let numbers = |boards: [usize; 3]| boards.into_iter().flat_map(|board| board * 1000..(board + 1) * 1000);
        let shanghai = numbers([600, 601, 603]).map(|n| format!("sh.{n:06}"));
        let shenzhen = numbers([2, 300, 301]).map(|n| format!("sz.{n:06}"));
        let codes = shanghai.take(stocks.div_ceil(2)).chain(shenzhen.take(stocks / 2));
        let stock = |(n, code): (usize, String)| Quoted {
            name: format!("股票{}", n + 1),
            listed: match n % 8 {
                7 => iso(day("2016-01-04") + (n * 37 % 3650) as i32),
                _ => "2001-01-01".into(),
            },
            delisted: None,
            close: 5_000 + (n * 370 % 50_000) as i32,
            code,
        };
        let stocks: Vec<Quoted> = codes.enumerate().map(stock).collect();
        let (large, small) = (300.min(stocks.len() / 3), 500.min(stocks.len() / 3));
        let codes = |of: &[Quoted]| of.iter().map(|stock| stock.code.clone()).collect();
        let index = |(code, close): (&str, i32)| Quoted {
            code: to_baostock(code),
            name: code.into(),
            listed: "2005-01-04".into(),
            delisted: None,
            close,
        };
        Market {
            known: weekdays(day("1990-12-19")..=day("2099-12-31")).collect(),
            days: weekdays(day("1990-12-19")..=last).collect(),
            members: BTreeMap::from([
                (CSI300.into(), codes(&stocks[..large])),
                (CSI500.into(), codes(&stocks[large..large + small])),
            ]),
            indexes: [("000300.SH", 4_000_000), ("000905.SH", 6_000_000)].map(index).into(),
            stocks,
        }
    }

    fn answers(self) -> Answers {
        Box::new(move |query| {
            let Table { fields, rows } = self.answer(query);
            Answer {
                fields,
                rows,
                blank_when_empty: false,
            }
        })
    }

    fn answer(&self, query: &Query) -> Table {
        match query {
            Query::TradeDates { start_date, end_date } => {
                let trades = |day: &i32| {
                    [&self.known, &self.days]
                        .iter()
                        .any(|days| days.binary_search(day).is_ok())
                };
                let rows = between(start_date, end_date).map(|day| vec![iso(day), u8::from(trades(&day)).to_string()]);
                table(&["calendar_date", "is_trading_day"], rows.collect())
            }
            Query::StockBasic { .. } => {
                let basic = |kind: &str, of: &Quoted| {
                    let (out, status) = match &of.delisted {
                        Some(day) => (day.clone(), "0"),
                        None => (String::new(), "1"),
                    };
                    let (code, name) = (of.code.clone(), of.name.clone());
                    vec![code, name, of.listed.clone(), out, kind.into(), status.into()]
                };
                let stocks = self.stocks.iter().map(|stock| basic("1", stock));
                let indexes = self.indexes.iter().map(|index| basic("2", index));
                table(&names::FIELDS, stocks.chain(indexes).collect())
            }
            Query::DailyHistoryKAStock { date } => {
                let day = parse_iso(date).expect("a day");
                let rows = self
                    .stocks
                    .iter()
                    .flat_map(|s| self.bars(s, &snapshot::FIELDS, day..=day));
                table(&snapshot::FIELDS, rows.collect())
            }
            Query::HistoryKDataPlus {
                code,
                fields,
                start_date,
                end_date,
                ..
            } => {
                let fields: Vec<&str> = fields.split(',').collect();
                let of = self.stocks.iter().chain(&self.indexes).find(|of| of.code == *code);
                let rows = of.map(|of| self.bars(of, &fields, between(start_date, end_date)));
                table(&fields, rows.unwrap_or_default())
            }
            Query::Hs300Stocks { date } => self.members_of(CSI300, date),
            Query::Zz500Stocks { date } => self.members_of(CSI500, date),
            Query::AdjustFactor { .. } | Query::DailyAdjustFactor { .. } => table(&factors::FIELDS, Vec::new()),
            query => panic!("an update does not ask for {}", query.label()),
        }
    }

    /// The rows of the market's days among those asked for.
    fn bars(&self, of: &Quoted, fields: &[&str], asked: std::ops::RangeInclusive<i32>) -> Vec<Vec<String>> {
        let first = self.days.partition_point(|day| day < asked.start());
        let days = (first..).zip(&self.days[first..]);
        let trades = |day: &str| of.listed.as_str() <= day && of.delisted.as_deref().is_none_or(|out| day < out);
        let row = |(n, day): (usize, &i32)| fields.iter().map(|field| of.cell(field, n, *day)).collect();
        days.take_while(|(_, day)| *day <= asked.end())
            .filter(|(_, day)| trades(&iso(**day)))
            .map(row)
            .collect()
    }

    fn members_of(&self, stored_as: &str, date: &str) -> Table {
        let members = self.members.get(stored_as).into_iter().flatten();
        let rows = members.map(|code| vec![date.to_string(), code.clone(), String::new()]);
        table(&members::FIELDS, rows.collect())
    }
}

/// The indexes' names in the data.
const CSI300: &str = "399300.SZ";
const CSI500: &str = "000905.SH";

impl Quoted {
    /// The close of the n-th day, from 0: up twice, then down again.
    fn close(&self, n: usize) -> i32 {
        let step = (self.close / 100 / 10 * 10).max(10); // whole 0.01 yuan
        self.close + step * [1, 2, 1, 0][n % 4]
    }

    fn cell(&self, field: &str, n: usize, day: i32) -> String {
        const VOLUME: i64 = 1_000_000;
        let (open, close) = (
            n.checked_sub(1).map_or(self.close, |before| self.close(before)),
            self.close(n),
        );
        let price = |li: i32| format!("{}.{:03}0", li / 1000, li % 1000);
        match field {
            "date" => iso(day),
            "code" => self.code.clone(),
            "open" | "preclose" => price(open),
            "high" => price(open.max(close)),
            "low" => price(open.min(close)),
            "close" => price(close),
            "volume" => VOLUME.to_string(),
            "amount" => format!("{}.0000", VOLUME * i64::from(open + close) / 2000),
            "turn" => "0.500000".into(),
            "adjustflag" => "3".into(),
            "tradestatus" => "1".into(),
            "isST" => u8::from(self.name.contains("ST")).to_string(),
            _ => String::new(),
        }
    }
}

/// The trading days after last: those of the directory's own calendar, and from where it ends each Monday to Friday.
fn next(root: &Path, last: i32) -> impl Iterator<Item = i32> {
    let calendar = TradingDays::read(root).ok().flatten();
    let known = calendar
        .as_ref()
        .map_or(Vec::new(), |calendar| calendar.after(last).to_vec());
    let end = calendar.map_or(last, |calendar| calendar.until.max(last));
    known.into_iter().chain(weekdays(end + 1..=i32::MAX - 7))
}

fn weekdays(days: std::ops::RangeInclusive<i32>) -> impl Iterator<Item = i32> {
    days.filter(|day| (day + 3) % 7 < 5)
}

/// The stocks still listed after the data's last day that have a bar in it.
fn stocks(store: &Store) -> Result<Vec<Quoted>> {
    let closes = store.field::<i32>("close")?;
    let quoted = |(column, security): (usize, &Option<Security>)| {
        let security = security.as_ref().filter(|security| !is_beijing(&security.code))?;
        let mut bars = (0..store.calendar().len()).rev().map(|row| closes.get(row, column));
        Some(Quoted {
            code: to_baostock(&security.code),
            name: security.name.clone().unwrap_or_default(),
            listed: security.list_date.clone().unwrap_or_default(),
            delisted: security.delist_date.clone(),
            close: bars.find(|&close| close != NA_I32)?,
        })
    };
    Ok(store.securities()?.iter().enumerate().filter_map(quoted).collect())
}

fn between(first: &str, last: &str) -> std::ops::RangeInclusive<i32> {
    parse_iso(first).expect("a day")..=parse_iso(last).expect("a day")
}

fn table(fields: &[&str], rows: Vec<Vec<String>>) -> Table {
    Table {
        fields: fields.iter().map(|field| field.to_string()).collect(),
        rows,
    }
}
