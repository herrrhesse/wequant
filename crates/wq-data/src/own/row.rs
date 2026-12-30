//! What one line of the user's files says: a stock's day, or a stock of the list.

use std::fmt;
use std::ops::Range;

use wq_rules::codes::{SecurityType, security_type};
use wq_store::date::{civil_from_days, days_from_civil};

use super::text::split;
use crate::merge::Bar;

/// The columns every file of daily bars has.
pub const REQUIRED: [&str; 8] = ["code", "date", "open", "high", "low", "close", "volume", "amount"];
/// Those it may have.
const OPTIONAL: [&str; 5] = ["preclose", "factor", "st", "tradestatus", "turn"];
/// Those of the list of stocks, besides the code.
const LISTED: [&str; 3] = ["name", "list_date", "delist_date"];
const PRICES: Range<usize> = 2..6;

/// The day the first exchange opened, 1990-12-19.
pub const OPENING: i32 = 7657;
/// 厘: no price is above it, and none leaves an i32.
const MOST: f64 = 1e9;
/// Of a fen: an exact price that went through a 32-bit number is off by less.
const FINE: f64 = 0.02;
/// The most characters of a cell an example quotes.
const QUOTED: usize = 40;

/// A stock: its digits and its exchange, ordered as the codes are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Stock(u32);

const EXCHANGES: [&str; 3] = ["BJ", "SH", "SZ"];

impl Stock {
    /// From 600000.SH, sh.600000 or sh600000, in either case; None for anything else.
    fn parse(text: &str) -> Option<Stock> {
        let (text, exchange) = match text.as_bytes() {
            [.., b'.', _, _] => text.split_at_checked(text.len() - 2)?,
            _ => text.split_at_checked(2).map(|(exchange, digits)| (digits, exchange))?,
        };
        let exchange = EXCHANGES.iter().position(|name| name.eq_ignore_ascii_case(exchange))?;
        let digits = text.strip_suffix('.').or(text.strip_prefix('.')).unwrap_or(text);
        let sound = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_digit());
        let number: u32 = digits.parse().ok().filter(|_| sound)?;
        Some(Stock(number * 4 + exchange as u32))
    }
}

impl fmt::Display for Stock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:06}.{}", self.0 / 4, EXCHANGES[(self.0 % 4) as usize])
    }
}

/// What a file is, by the names in its first line.
#[derive(Debug, PartialEq)]
pub enum Header {
    Bars(Columns),
    Securities(Columns),
    /// The required columns it lacks.
    Lacks(Vec<&'static str>),
}

/// Where a file's columns are.
#[derive(Debug, PartialEq)]
pub struct Columns {
    width: usize,
    /// Of REQUIRED; of the list of stocks only the code.
    required: Vec<usize>,
    /// Of OPTIONAL, or of LISTED.
    optional: Vec<Option<usize>>,
}

impl Header {
    pub fn read(line: &str) -> Header {
        let mut cells = Vec::new();
        split(line, &mut cells);
        let names: Vec<String> = cells.into_iter().map(|cell| line[cell].to_ascii_lowercase()).collect();
        let at = |name: &&str| names.iter().position(|found| found == name);
        let is_list = LISTED.iter().any(|name| at(name).is_some()) && REQUIRED[PRICES].iter().all(|p| at(p).is_none());
        let (required, optional) = if is_list {
            (&REQUIRED[..1], &LISTED[..])
        } else {
            (&REQUIRED[..], &OPTIONAL[..])
        };
        let lacks: Vec<&str> = required.iter().copied().filter(|name| at(name).is_none()).collect();
        if !lacks.is_empty() {
            return Header::Lacks(lacks);
        }
        let columns = Columns {
            width: names.len(),
            required: required.iter().filter_map(at).collect(),
            optional: optional.iter().map(at).collect(),
        };
        if is_list {
            Header::Securities(columns)
        } else {
            Header::Bars(columns)
        }
    }

    /// The optional columns a file has.
    pub fn optional(&self) -> impl Iterator<Item = &'static str> {
        let (names, columns) = match self {
            Header::Bars(columns) => (&OPTIONAL[..], Some(columns)),
            Header::Securities(columns) => (&LISTED[..], Some(columns)),
            Header::Lacks(_) => (&[][..], None),
        };
        let found = columns.into_iter().flat_map(|columns| &columns.optional);
        names
            .iter()
            .zip(found)
            .filter(|(_, at)| at.is_some())
            .map(|(name, _)| *name)
    }
}

/// A stock's day.
#[derive(Debug, PartialEq)]
pub struct Row {
    pub stock: Stock,
    pub day: i32,
    /// None: it did not trade.
    pub bar: Option<Bar>,
    /// 1 traded, 0 suspended, as the file says, or else its volume.
    pub tradestatus: i8,
    /// 1 or 0; -1 where the file does not say.
    pub st: i8,
    pub factor: Option<f64>,
    /// A price with more than two decimals, as the file has it ("close=10.1234").
    pub fine: Option<String>,
}

/// A stock of the list.
#[derive(Debug, Default, PartialEq)]
pub struct Listed {
    pub name: Option<String>,
    pub list_date: Option<i32>,
    pub delist_date: Option<i32>,
}

/// Why a row is not read; the text is the part of it that is wrong, as the file has it.
#[derive(Debug, PartialEq)]
pub enum Broken {
    NotAStock(String),
    /// Of whose day it is, where that much reads.
    Unreadable(String, Option<(Stock, i32)>),
}

/// A line of a file with these columns.
struct Cells<'a> {
    line: &'a str,
    cells: &'a [Range<usize>],
}

impl<'a> Cells<'a> {
    fn text(&self, at: usize) -> &'a str {
        &self.line[self.cells[at].clone()]
    }

    /// The text of a column a file may lack; None where nothing is in it.
    fn optional(&self, at: Option<usize>) -> Option<&'a str> {
        let text = self.text(at?);
        let empty = ["", "nan", "none", "null"]
            .iter()
            .any(|none| text.eq_ignore_ascii_case(none));
        (!empty).then_some(text)
    }
}

fn said(name: &str, text: &str) -> String {
    let short: String = text.chars().take(QUOTED).collect();
    let more = if short.len() < text.len() { "…" } else { "" };
    format!("{name}={short}{more}")
}

impl Columns {
    fn cells<'a>(&self, line: &'a str, cells: &'a mut Vec<Range<usize>>) -> Result<Cells<'a>, Broken> {
        split(line, cells);
        if cells.len() == self.width {
            return Ok(Cells { line, cells });
        }
        let counts = format!("这一行有 {} 列，表头有 {} 列", cells.len(), self.width);
        Err(Broken::Unreadable(counts, None))
    }

    fn stock(&self, cells: &Cells) -> Result<Stock, Broken> {
        let text = cells.text(self.required[0]);
        let stock = Stock::parse(text).ok_or_else(|| Broken::Unreadable(said("code", text), None))?;
        match security_type(&stock.to_string()) {
            Some(SecurityType::Stock(_)) => Ok(stock),
            _ => Err(Broken::NotAStock(said("code", text))),
        }
    }

    /// A stock's day; today is the last day there can be. Buffer is only there to be used again.
    pub fn row(&self, line: &str, buffer: &mut Vec<Range<usize>>, today: i32) -> Result<Row, Broken> {
        let cells = self.cells(line, buffer)?;
        let stock = self.stock(&cells)?;
        let text = |at: usize| cells.text(self.required[at]);
        let day = date(text(1)).filter(|day| (OPENING..=today).contains(day) && !is_weekend(*day));
        let day = day.ok_or_else(|| Broken::Unreadable(said("date", text(1)), None))?;
        let bad = |name: &str, text: &str| Broken::Unreadable(said(name, text), Some((stock, day)));

        let [preclose, factor, st, tradestatus, turn] = [0, 1, 2, 3, 4].map(|n| cells.optional(self.optional[n]));
        let flag = |name: &str, text: Option<&str>| match text {
            None => Ok(None),
            Some(text) => flag(text).map(Some).ok_or_else(|| bad(name, text)),
        };
        let (st, traded) = (flag("st", st)?, flag("tradestatus", tradestatus)?);
        let factor = match factor {
            None => None,
            Some(text) => Some(number(text).filter(|f| *f > 0.0).ok_or_else(|| bad("factor", text))?),
        };
        let volume = match cells.optional(Some(self.required[6])) {
            None if traded == Some(false) => 0.0,
            _ => number(text(6))
                .filter(|v| (0.0..9e15).contains(v) && v.fract() == 0.0)
                .ok_or_else(|| bad("volume", text(6)))?,
        };
        let mut row = Row {
            stock,
            day,
            bar: None,
            tradestatus: i8::from(traded.unwrap_or(volume > 0.0)),
            st: st.map_or(-1, i8::from),
            factor,
            fine: None,
        };
        if volume == 0.0 {
            return Ok(row);
        }
        let mut prices = [0; 4];
        for (price, at) in prices.iter_mut().zip(PRICES) {
            let yuan = number(text(at)).filter(|p| *p > 0.0 && *p < MOST / 1000.0);
            let yuan = yuan.ok_or_else(|| bad(REQUIRED[at], text(at)))?;
            *price = li(yuan);
            if ((yuan * 100.0) - (yuan * 100.0).round()).abs() > FINE || *price == 0 {
                row.fine.get_or_insert_with(|| said(REQUIRED[at], text(at)));
            }
        }
        if prices.contains(&0) {
            return Err(bad("close", text(5))); // less than half a 厘
        }
        let amount = number(text(7)).filter(|a| *a >= 0.0);
        let before = match preclose {
            None => None,
            Some(text) => Some(
                number(text)
                    .filter(|p| *p < MOST / 1000.0)
                    .ok_or_else(|| bad("preclose", text))?,
            ),
        };
        let turn = match turn {
            None => f64::NAN,
            Some(text) => number(text).filter(|t| *t >= 0.0).ok_or_else(|| bad("turn", text))?,
        };
        row.bar = Some(Bar {
            open: prices[0],
            high: prices[1],
            low: prices[2],
            close: prices[3],
            preclose: before.map(li).filter(|p| *p > 0),
            volume: volume as i64,
            amount: amount.ok_or_else(|| bad("amount", text(7)))?,
            turn,
        });
        Ok(row)
    }

    /// A stock of the list.
    pub fn listed(&self, line: &str, buffer: &mut Vec<Range<usize>>) -> Result<(Stock, Listed), Broken> {
        let cells = self.cells(line, buffer)?;
        let stock = self.stock(&cells)?;
        let text = |n: usize| cells.optional(self.optional[n]);
        let day = |n: usize| match text(n) {
            None => Ok(None),
            Some(text) => date(text)
                .map(Some)
                .ok_or_else(|| Broken::Unreadable(said(LISTED[n], text), None)),
        };
        let listed = Listed {
            name: text(0).map(str::to_string),
            list_date: day(1)?,
            delist_date: day(2)?,
        };
        Ok((stock, listed))
    }
}

/// A finite number.
fn number(text: &str) -> Option<f64> {
    text.parse().ok().filter(|value: &f64| value.is_finite())
}

/// Yuan in 厘, half to even.
fn li(yuan: f64) -> i32 {
    (yuan * 1000.0).round_ties_even() as i32
}

/// 1 or 0, as whole or other numbers, or true or false.
fn flag(text: &str) -> Option<bool> {
    match number(text) {
        Some(1.0) => Some(true),
        Some(0.0) => Some(false),
        Some(_) => None,
        None => text.to_ascii_lowercase().parse().ok(),
    }
}

/// 2025-01-02, 2025/1/2 or 20250102, midnight after it or not.
fn date(text: &str) -> Option<i32> {
    let text = text
        .strip_suffix("00:00:00")
        .map_or(text, |day| day.trim_end_matches([' ', 'T']));
    let part = |text: &str| text.parse::<u32>().ok().filter(|_| text.len() <= 4);
    let (year, month, day) = match text.len() {
        8 if text.bytes().all(|b| b.is_ascii_digit()) => (part(&text[..4])?, part(&text[4..6])?, part(&text[6..])?),
        _ => {
            let mut parts = text.split(if text.contains('/') { '/' } else { '-' });
            let found = (part(parts.next()?)?, part(parts.next()?)?, part(parts.next()?)?);
            parts.next().is_none().then_some(found)?
        }
    };
    if !(1900..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let days = days_from_civil(year as i32, month, day);
    (civil_from_days(days) == (year as i32, month, day)).then_some(days)
}

fn is_weekend(day: i32) -> bool {
    matches!((day + 3).rem_euclid(7), 5 | 6) // 1970-01-01 was a Thursday
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i32 = 20_090; // 2025-01-02, a Thursday
    const FULL: &str = "date,code,open,high,low,close,volume,amount,preclose,factor,st,tradestatus";

    fn read(line: &str) -> Result<Row, Broken> {
        let Header::Bars(columns) = Header::read(FULL) else {
            panic!("daily bars")
        };
        columns.row(line, &mut Vec::new(), DAY + 10)
    }

    fn unreadable(line: &str) -> String {
        match read(line) {
            Err(Broken::Unreadable(text, _)) => text,
            other => panic!("{line}: {other:?}"),
        }
    }

    #[test]
    fn a_code_and_a_date_read_in_each_of_their_usual_forms() {
        for text in ["600000.SH", "sh.600000", "SH600000", "600000.sh"] {
            assert_eq!(Stock::parse(text).unwrap().to_string(), "600000.SH", "{text}");
        }
        for text in ["600000", "sh60000", "600000.XX", "", "浦发"] {
            assert_eq!(Stock::parse(text), None, "{text}");
        }
        for text in ["2025-01-02", "2025/1/2", "20250102", "2025-01-02 00:00:00"] {
            assert_eq!(date(text), Some(DAY), "{text}");
        }
        for text in ["2025-02-30", "2025-01", "25-01-02", "02/01/2025", "2025-01-02 09:30:00"] {
            assert_eq!(date(text), None, "{text}");
        }
    }

    #[test]
    fn a_row_is_read_in_yuan_and_shares_and_kept_in_li() {
        let row = read("2025-01-02,600000.SH,10.1,10.5,10,10.25,12000,123000,10.05,2.5,0,1").unwrap();
        let bar = row.bar.unwrap();
        assert_eq!(
            [bar.open, bar.high, bar.low, bar.close],
            [10_100, 10_500, 10_000, 10_250]
        );
        assert_eq!(
            (bar.preclose, bar.volume, bar.amount),
            (Some(10_050), 12_000, 123_000.0)
        );
        assert_eq!((row.factor, row.st, row.tradestatus, row.fine), (Some(2.5), 0, 1, None));
    }

    /// Percent, as BaoStock has it; one that is not written is not 0.
    #[test]
    fn a_turnover_rate_is_read_where_the_file_has_one() {
        let Header::Bars(columns) = Header::read(&format!("{FULL},turn")) else {
            panic!("daily bars")
        };
        let row = |turn: &str| {
            let line = format!("2025-01-02,600000.SH,10,11,9,10,100,1000,,,,,{turn}");
            columns.row(&line, &mut Vec::new(), DAY + 10)
        };
        let of = |turn: &str| row(turn).unwrap().bar.unwrap().turn;
        assert_eq!((of("0.35"), of("0")), (0.35, 0.0));
        assert!(of("").is_nan());
        assert!(matches!(row("-1"), Err(Broken::Unreadable(text, _)) if text == "turn=-1"));
    }

    #[test]
    fn a_row_without_volume_is_a_suspended_day_whatever_its_prices() {
        for line in [
            "2025-01-02,600000.SH,,,,,0,0,,,,",
            "2025-01-02,600000.SH,,,,,,,10.05,,,0",
        ] {
            let row = read(line).unwrap();
            assert_eq!(
                (row.bar, row.tradestatus, row.st, row.factor),
                (None, 0, -1, None),
                "{line}"
            );
        }
    }

    #[test]
    fn what_does_not_read_is_named() {
        let row = |day: &str, close: &str, volume: &str| format!("{day},600000.SH,10,11,9,{close},{volume},1000,,,,");
        assert_eq!(
            unreadable(&row("2025-01-04", "10", "100")),
            "date=2025-01-04",
            "a Saturday"
        );
        assert_eq!(unreadable(&row("2025-01-02", "-3.2", "100")), "close=-3.2");
        assert_eq!(unreadable(&row("2025-01-02", "abc", "100")), "close=abc");
        assert_eq!(unreadable(&row("2025-01-02", "10", "")), "volume=");
        assert_eq!(unreadable("2025-01-02,600000.SH"), "这一行有 2 列，表头有 12 列");
        let fund = "2025-01-02,510300.SH,4,4,4,4,100,400,,,,";
        assert_eq!(read(fund), Err(Broken::NotAStock("code=510300.SH".into())));
    }

    #[test]
    fn a_third_decimal_is_told_from_the_noise_of_a_32_bit_number() {
        let fine = |close: &str| read(&format!("2025-01-02,600000.SH,10,11,9,{close},100,1000,,,,")).unwrap();
        assert_eq!(fine("10.1234").fine.as_deref(), Some("close=10.1234"));
        assert_eq!(fine("10.1234").bar.unwrap().close, 10_123);
        assert_eq!(fine("10.12").fine, None);
        assert_eq!(fine("10.119999885559082").fine, None);
    }

    #[test]
    fn a_file_is_the_list_of_stocks_or_has_daily_bars_by_its_columns() {
        assert!(matches!(Header::read("code,name"), Header::Securities(_)));
        assert!(matches!(
            Header::read("Code,Date,Open,High,Low,Close,Volume,Amount,name"),
            Header::Bars(_)
        ));
        let lacks = Header::read("code,date,open,high,low,close");
        assert_eq!(lacks, Header::Lacks(vec!["volume", "amount"]));
    }
}
