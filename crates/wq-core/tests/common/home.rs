//! A small data root made in code: a few stocks whose prices a test gives day by day. Each day's open, high, low and
//! close are one price unless the stock has a spread, its limits a tenth above and below the close before.

use std::path::Path;

use wq_store::date::{iso, parse_iso};
use wq_store::delistings::Delisting;
use wq_store::roles::Issue;
use wq_store::{Matrix, Security, TableData, VersionMeta, Writer, code_bytes, fields};

pub struct Stock {
    pub code: &'static str,
    pub name: &'static str,
    /// Yuan, one per day of the home; NaN on a day without a bar.
    pub close: Vec<f64>,
    /// The open is this much below the close, in yuan, the high twice as much above it and the low twice below.
    pub spread: f64,
    pub board: &'static str,
    /// The rows from which each back-adjustment factor holds.
    pub factors: Vec<(usize, f64)>,
    /// Shares on every day with a bar.
    pub volume: i64,
    /// Percent, one per day of the home; NaN on a day without a bar or where it is not known.
    pub turn: Vec<f64>,
    pub st: bool,
    /// Listed this many days before the home's first; a stock without one is known to be listed on its first bar.
    pub listed_before: i16,
    /// How it left the market, and the official day of that; without one it has no official dates at all.
    pub left: Option<(&'static str, Option<&'static str>)>,
}

impl Stock {
    pub fn new(code: &'static str, name: &'static str, close: &[f64]) -> Stock {
        Stock {
            code,
            name,
            close: close.to_vec(),
            spread: 0.0,
            board: "main",
            factors: vec![(0, 1.0)],
            volume: 1_000_000,
            turn: vec![f64::NAN; close.len()],
            st: false,
            listed_before: 0,
            left: None,
        }
    }
}

pub struct Home {
    pub days: Vec<i32>,
    pub stocks: Vec<Stock>,
    pub issues: Vec<Issue>,
    /// (index, stock, its first and last row as a member); an index is a member list's code in the store.
    pub members: Vec<(&'static str, &'static str, usize, usize)>,
    /// The points of 沪深300, one per day; NaN on a day without a bar.
    pub index: Vec<f64>,
}

/// count weekdays from first on, as days since 1970-01-01.
pub fn weekdays(first: &str, count: usize) -> Vec<i32> {
    let first = parse_iso(first).unwrap();
    // 1970-01-01 was a Thursday
    (first..)
        .filter(|day| (day + 3).rem_euclid(7) < 5)
        .take(count)
        .collect()
}

const NONE: i32 = i32::MIN;

impl Home {
    pub fn new(days: Vec<i32>, mut stocks: Vec<Stock>) -> Home {
        stocks.sort_by_key(|stock| stock.code);
        assert!(stocks.iter().all(|stock| stock.close.len() == days.len()));
        Home {
            members: vec![("399300.SZ", stocks[0].code, 0, days.len() - 1)], // 沪深300, as the store keeps it
            index: (0..days.len()).map(|day| 3000.0 + day as f64).collect(),
            days,
            stocks,
            issues: Vec::new(),
        }
    }

    /// One of the data's own notes on a stock's bar.
    pub fn noted(mut self, code: &str, day: i32, kind: &str) -> Home {
        self.issues.push(Issue {
            table: "bars".into(),
            code: code.into(),
            date: iso(day),
            kind: kind.into(),
            action: "kept".into(),
            detail: None,
            source: "test".into(),
        });
        self.issues.sort_by(|a, b| a.key().cmp(&b.key()));
        self
    }

    /// Writes it as the next version of root.
    pub fn write(&self, root: &Path) -> u64 {
        std::fs::create_dir_all(root).unwrap();
        let mut writer = Writer::begin(root).unwrap();
        writer.put_calendar(&self.days).unwrap();
        let codes: Vec<String> = self.stocks.iter().map(|stock| stock.code.to_string()).collect();
        writer.put_codes(&codes).unwrap();
        let securities: Vec<_> = self.stocks.iter().map(|stock| Some(self.security(stock))).collect();
        writer.put_securities(&securities).unwrap();
        self.put_bars(&mut writer);
        self.put_tables(&mut writer);
        writer.put_issues(&self.issues).unwrap();
        writer.commit(VersionMeta::new("test")).unwrap()
    }

    /// The home's first day for a stock that never traded.
    fn first_bar(&self, stock: &Stock) -> usize {
        stock.close.iter().position(|close| !close.is_nan()).unwrap_or(0)
    }

    fn security(&self, stock: &Stock) -> Security {
        let first = iso(self.days[self.first_bar(stock)]);
        let bar = |day: usize| !stock.close[day].is_nan();
        let last = match stock.left {
            Some(_) => (0..self.days.len()).rfind(|&day| bar(day)).unwrap_or(0),
            None => self.days.len() - 1,
        };
        let official = stock.left.and_then(|(_, day)| day);
        Security {
            code: stock.code.into(),
            exchange: stock.code[7..].into(),
            board: stock.board.into(),
            list_date: official.map(|_| first.clone()),
            first_date: first,
            last_date: iso(self.days[last]),
            delist_date: official.map(String::from),
            name: Some(stock.name.into()),
            source: "test".into(),
            delisting_days: 0,
            list_days_bound: false,
            delisting: stock.left.map(|(kind, _)| Delisting {
                kind: kind.into(),
                by: "rule".into(),
                evidence: None,
                source: None,
            }),
        }
    }

    /// The cells of a grid: of gives the value on a day the stock is listed, from its close and the bar's before.
    fn grid<T: Copy + Send>(&self, none: T, of: impl Fn(&Stock, usize, Option<i32>, Option<i32>) -> T) -> Matrix<T> {
        let mut cells = Matrix::filled(self.days.len(), self.stocks.len(), none);
        for (col, stock) in self.stocks.iter().enumerate() {
            let mut before = None;
            for row in self.first_bar(stock)..self.days.len() {
                let close = Some(stock.close[row]).filter(|close| !close.is_nan());
                let close = close.map(|close| (close * 1000.0).round() as i32);
                cells.set(row, col, of(stock, row, close, before));
                before = close.or(before);
            }
        }
        cells
    }

    fn put_bars(&self, writer: &mut Writer) {
        for (name, spreads) in [("open", -1.0), ("high", 2.0), ("low", -2.0), ("close", 0.0)] {
            let away = |stock: &Stock| (stock.spread * spreads * 1000.0) as i32;
            let price = self.grid(NONE, |stock, _, close, _| {
                close.map_or(NONE, |close| close + away(stock))
            });
            writer.put_field(name, &price).unwrap();
        }
        let before = |tenths: i32| {
            self.grid(NONE, move |_, _, close, before| match (close, before) {
                (Some(_), Some(before)) => before / 10 * tenths,
                _ => NONE,
            })
        };
        writer
            .put_field(
                "preclose",
                &self.grid(NONE, |_, _, close, before| close.and(before).unwrap_or(NONE)),
            )
            .unwrap();
        writer.put_field("limit_up", &before(11)).unwrap();
        writer.put_field("limit_down", &before(9)).unwrap();
        let shares = self.grid(i64::MIN, |stock, _, close, _| close.map_or(i64::MIN, |_| stock.volume));
        writer.put_field("volume", &shares).unwrap();
        let yuan = |stock: &Stock, close: i32| stock.volume as f64 * f64::from(close) / 1000.0;
        let amount = self.grid(f64::NAN, |stock, _, close, _| {
            close.map_or(f64::NAN, |close| yuan(stock, close))
        });
        writer.put_field("amount", &amount).unwrap();
        writer
            .put_field("turn", &self.grid(f64::NAN, |stock, row, _, _| stock.turn[row]))
            .unwrap();
        let trades = |yes: i8, no: i8| self.grid(0i8, move |_, _, close, _| if close.is_some() { yes } else { no });
        writer.put_field("status", &trades(1, 2)).unwrap();
        let known = |none: i8, of: &dyn Fn(&Stock, Option<i32>) -> i8| self.grid(none, |s, _, close, _| of(s, close));
        writer
            .put_field("tradestatus", &known(-1, &|_, close| i8::from(close.is_some())))
            .unwrap();
        writer
            .put_field("st", &known(-1, &|stock, _| i8::from(stock.st)))
            .unwrap();
        let state = self.grid(0i8, |_, _, close, before| match (close, before) {
            (None, _) => 0,
            (Some(_), Some(_)) => 1,
            (Some(_), None) => 3,
        });
        writer.put_field("limit_state", &state).unwrap();
        let source = self.grid(fields::PRECLOSE_NONE, |_, _, close, before| {
            if close.and(before).is_some() {
                fields::PRECLOSE_SOURCED
            } else {
                fields::PRECLOSE_NONE
            }
        });
        writer.put_field("preclose_source", &source).unwrap();
        let listed = self.grid(0i16, |stock, row, _, _| {
            stock.listed_before + (row - self.first_bar(stock)) as i16 + 1
        });
        writer.put_field("list_days", &listed).unwrap();
        writer.put_field("delisting", &self.grid(0i16, |_, _, _, _| 0)).unwrap();
    }

    /// The factors, the index members, and the bars of one index.
    fn put_tables(&self, writer: &mut Writer) {
        let stocks = self.stocks.iter().enumerate();
        let events: Vec<(u32, i32, f64)> = stocks
            .flat_map(|(col, stock)| {
                stock
                    .factors
                    .iter()
                    .map(move |&(row, f)| (col as u32, self.days[row], f))
            })
            .collect();
        let factors = TableData::new(events.len())
            .column("col", &events.iter().map(|event| event.0).collect::<Vec<_>>())
            .and_then(|table| table.column("ex_date", &events.iter().map(|event| event.1).collect::<Vec<_>>()))
            .and_then(|table| table.column("factor", &events.iter().map(|event| event.2).collect::<Vec<_>>()));
        writer.put_table(fields::FACTORS.role, &factors.unwrap()).unwrap();
        let code = |code: &str| code_bytes(code).unwrap();
        let of = &self.members;
        let members = TableData::new(of.len())
            .column("index", &of.iter().map(|m| code(m.0)).collect::<Vec<_>>())
            .and_then(|table| table.column("code", &of.iter().map(|m| code(m.1)).collect::<Vec<_>>()))
            .and_then(|table| table.column("start", &of.iter().map(|m| self.days[m.2]).collect::<Vec<_>>()))
            .and_then(|table| table.column("end", &of.iter().map(|m| self.days[m.3]).collect::<Vec<_>>()));
        writer.put_table(fields::MEMBERS.role, &members.unwrap()).unwrap();
        let bars = self.days.iter().zip(&self.index).filter(|(_, points)| !points.is_nan());
        let (days, points): (Vec<i32>, Vec<i32>) = bars.map(|(&day, points)| (day, (points * 1000.0) as i32)).unzip();
        let bars = TableData::new(days.len())
            .column("code", &vec![code("000300.SH"); days.len()])
            .and_then(|table| table.column("date", &days))
            .and_then(|table| table.column("open", &points))
            .and_then(|table| table.column("high", &points))
            .and_then(|table| table.column("low", &points))
            .and_then(|table| table.column("close", &points))
            .and_then(|table| table.column("volume", &vec![1i64; days.len()]))
            .and_then(|table| table.column("amount", &vec![1.0f64; days.len()]));
        writer.put_table(fields::INDEX_BARS.role, &bars.unwrap()).unwrap();
    }
}

/// A made-up market of many stocks: prices walk at random from seed, one day in twenty has no bar, and a stock may be
/// listed after the first day.
pub fn market(first: &str, days: usize, stocks: usize, seed: u64) -> Home {
    let mut state = seed | 1;
    let mut below = move |n: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % n
    };
    let made = (0..stocks).map(|k| {
        let code: &'static str = Box::leak(format!("{:06}.SZ", k + 1).into_boxed_str());
        let from = if k % 5 == 4 { below(days as u64 / 2) as usize } else { 0 };
        let mut price = 5_000 + below(20_000) as i64;
        let walk = (0..days).map(|day| {
            price = (price + below(401) as i64 - 200).max(1_000);
            let bar = day == from || (day > from && below(20) > 0);
            if bar { price as f64 / 1000.0 } else { f64::NAN }
        });
        let close: Vec<f64> = walk.collect();
        Stock {
            st: k % 11 == 10,
            volume: 100 * (1 + below(50_000) as i64),
            ..Stock::new(code, "演示", &close)
        }
    });
    Home::new(weekdays(first, days), made.collect())
}
