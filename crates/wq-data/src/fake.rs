//! What a BaoStock stand-in answers so that a data directory's update has days to fetch, or a first build a market
//! (feature `fake`, for the tests of the crates above and the frontend's; decision D20: made-up numbers).
//!
//! Every stock and index moves by about one percent a day, with the same index members throughout and no adjustment
//! event. [`after`] goes on where a directory's data ends: some trading days right after its last one; after them no
//! day trades, so an update that has them all is up to date whatever the clock says. [`made_up`] needs no data: every
//! weekday trades, past and to come. [`demo`] is a small market that looks like one, to try WeQuant on.

mod demo;

use std::collections::BTreeMap;
use std::f64::consts::TAU;
use std::path::Path;

pub use demo::demo;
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

/// The answers of [`made_up_until`] with prices that rise and fall for weeks, each stock's in its own time, so that a
/// strategy's picks change: for trying WeQuant on data of real size.
pub fn lively_until(stocks: usize, last: i32) -> Answers {
    let mut market = Market::made_up(stocks, last);
    let all = market.stocks.iter_mut().chain(&mut market.indexes);
    all.zip(1..).for_each(|(of, seed)| of.waves = Some(seed));
    market.answers()
}

struct Market {
    /// The calendar has the days of both, the market rows of the second's alone.
    known: Vec<i32>,
    days: Vec<i32>,
    stocks: Vec<Quoted>,
    indexes: Vec<Quoted>,
    /// Each index's members, by the day a list of them is dated.
    members: BTreeMap<String, BTreeMap<i32, Vec<String>>>,
}

/// A stock or an index with its last close, in 0.001 yuan or points.
struct Quoted {
    code: String,
    name: String,
    listed: String,
    delisted: Option<String>,
    close: i32,
    /// What it did, day by day; without, it moves by about one percent.
    course: Option<Course>,
    /// Without a course: it goes in waves of its own, from this number.
    waves: Option<u32>,
}

struct Course {
    /// The texts of each day's fields.
    bars: BTreeMap<i32, BTreeMap<&'static str, String>>,
    /// The ex days, each with the back-adjustment factor from then on.
    events: Vec<(i32, f64)>,
}

impl Market {
    fn after(store: &Store, days: usize) -> Result<Market> {
        let known = store.calendar().to_vec();
        let last = known[known.len() - 1];
        let mut members = BTreeMap::<String, BTreeMap<i32, Vec<String>>>::new();
        for span in members::stored(store)?.into_iter().filter(|span| span.end == last) {
            let lists = members.entry(span.index).or_default();
            lists.entry(i32::MIN).or_default().push(to_baostock(&span.code));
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
            course: None,
            waves: None,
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
            course: None,
            waves: None,
            code,
        };
        let stocks: Vec<Quoted> = codes.enumerate().map(stock).collect();
        let (large, small) = (300.min(stocks.len() / 3), 500.min(stocks.len() / 3));
        let codes = |of: &[Quoted]| BTreeMap::from([(i32::MIN, of.iter().map(|stock| stock.code.clone()).collect())]);
        let index = |(code, close): (&str, i32)| Quoted {
            code: to_baostock(code),
            name: code.into(),
            listed: "2005-01-04".into(),
            delisted: None,
            close,
            course: None,
            waves: None,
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
            Query::AdjustFactor {
                code,
                start_date,
                end_date,
            } => {
                let stocks = self.stocks.iter().filter(|stock| stock.code == *code);
                let rows = stocks.flat_map(|stock| stock.events(between(start_date, end_date)));
                table(&factors::FIELDS, rows.collect())
            }
            Query::DailyAdjustFactor { date } => {
                let day = parse_iso(date).expect("a day");
                let rows = self.stocks.iter().flat_map(|stock| stock.events(day..=day));
                table(&factors::FIELDS, rows.collect())
            }
            query => panic!("an update does not ask for {}", query.label()),
        }
    }

    /// The rows of the market's days among those asked for.
    fn bars(&self, of: &Quoted, fields: &[&str], asked: std::ops::RangeInclusive<i32>) -> Vec<Vec<String>> {
        let first = self.days.partition_point(|day| day < asked.start());
        let days = (first..).zip(&self.days[first..]);
        let trades = |day: &str| of.listed.as_str() <= day && of.delisted.as_deref().is_none_or(|out| day < out);
        let told = |day: &i32| of.course.as_ref().is_none_or(|course| course.bars.contains_key(day));
        let row = |(n, day): (usize, &i32)| fields.iter().map(|field| of.cell(field, n, *day)).collect();
        days.take_while(|(_, day)| *day <= asked.end())
            .filter(|(_, day)| trades(&iso(**day)) && told(day))
            .map(row)
            .collect()
    }

    fn members_of(&self, stored_as: &str, date: &str) -> Table {
        let asked = parse_iso(date).expect("a day");
        let lists = self.members.get(stored_as).into_iter();
        let list = lists.flat_map(|lists| lists.range(..=asked).next_back());
        let rows = list.flat_map(|(&dated, codes)| {
            let dated = if dated == i32::MIN { asked } else { dated };
            codes
                .iter()
                .map(move |code| vec![iso(dated), code.clone(), String::new()])
        });
        table(&members::FIELDS, rows.collect())
    }
}

/// The indexes' names in the data.
const CSI300: &str = "399300.SZ";
const CSI500: &str = "000905.SH";

impl Quoted {
    /// The close of the n-th day, from 0: up twice, then down again.
    fn close(&self, n: usize) -> i32 {
        if let Some(seed) = self.waves {
            // The golden ratio's multiples spread the lengths and starts evenly. No day moves by as much as 7 percent.
            let part = |k: u32| (f64::from(seed * k) * 0.618_033_988_75).fract();
            let wave = |days: f64, start: f64| (TAU * (n as f64 / days + start)).sin();
            let height = 0.12 * wave(24.0 + 30.0 * part(1), part(2)) + 0.25 * wave(150.0 + 200.0 * part(3), part(5));
            let trend = 1.0 + 0.4 * wave(2500.0 + 3000.0 * part(7), part(11));
            return (f64::from(self.close) * trend * (1.0 + height) / 10.0) as i32 * 10;
        }
        let step = (self.close / 100 / 10 * 10).max(10); // whole 0.01 yuan
        self.close + step * [1, 2, 1, 0][n % 4]
    }

    /// The rows of the factors that change on the days asked for.
    fn events(&self, asked: std::ops::RangeInclusive<i32>) -> Vec<Vec<String>> {
        let events = self.course.iter().flat_map(|course| &course.events);
        let row = |(day, factor): &(i32, f64)| {
            let factor = format!("{factor:.6}");
            vec![self.code.clone(), iso(*day), String::new(), factor.clone(), factor]
        };
        events.filter(|(day, _)| asked.contains(day)).map(row).collect()
    }

    fn cell(&self, field: &str, n: usize, day: i32) -> String {
        const VOLUME: i64 = 1_000_000;
        if let Some(text) = self.course.as_ref().and_then(|course| course.bars[&day].get(field)) {
            return text.clone();
        }
        let (open, close) = (
            n.checked_sub(1).map_or(self.close, |before| self.close(before)),
            self.close(n),
        );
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
            course: None,
            waves: None,
        })
    };
    Ok(store.securities()?.iter().enumerate().filter_map(quoted).collect())
}

/// 0.001 yuan or points, as BaoStock writes them.
fn price(li: i32) -> String {
    format!("{}.{:03}0", li / 1000, li % 1000)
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
