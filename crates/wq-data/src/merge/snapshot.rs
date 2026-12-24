//! A day's snapshot (query_daily_history_k_AStock): checked whole, then row by row (wequant.data.merge.daily with
//! the App's rules). A row breaking a convention is skipped, or its bar kept and flagged, with one data_issues row.

use std::collections::BTreeMap;

use wq_source::Table;
use wq_store::date::iso;
use wq_store::roles::Issue;

use super::codes::{board, from_baostock};
use super::error::Stop;
use super::flags::{self, Check};
use super::issues::{counted, issue, quoted};

/// The fields the query asks for, in its order.
pub const FIELDS: [&str; 18] = [
    "date",
    "code",
    "open",
    "high",
    "low",
    "close",
    "preclose",
    "volume",
    "amount",
    "adjustflag",
    "turn",
    "tradestatus",
    "pctChg",
    "peTTM",
    "pbMRQ",
    "psTTM",
    "pcfNcfTTM",
    "isST",
];

/// A traded row's bar: prices in 厘, volume in shares, amount in yuan, turn in percent (NaN: unknown).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    pub open: i32,
    pub high: i32,
    pub low: i32,
    pub close: i32,
    /// 厘; None when the snapshot gives none (empty or not positive): the merge derives it.
    pub preclose: Option<i32>,
    pub volume: i64,
    pub amount: f64,
    pub turn: f64,
}

/// A row's daily_status: tradestatus 1 traded, 0 suspended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub tradestatus: i8,
    pub st: bool,
}

/// What a row of a stock gives: its bar (traded and sound), its status (sound), and whether a rule dropped the bar.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub code: String,
    pub bar: Option<Bar>,
    pub status: Option<Status>,
    pub dropped: bool,
}

/// One day's rows and the issues its rows raised.
#[derive(Debug, Clone, Default)]
pub struct Day {
    pub rows: Vec<Row>,
    pub issues: Vec<Issue>,
}

impl Day {
    /// The answer to this client about a day read; a Stop when it cannot be used at all.
    pub fn read(day: i32, answer: &Table, client: &str) -> Result<Day, Stop> {
        read(day, Some(answer), &super::source(client))
    }

    /// The stocks with a row.
    pub fn codes(&self) -> impl Iterator<Item = &str> {
        self.rows.iter().map(|row| row.code.as_str())
    }
}

/// The snapshot of day read; a Stop when it cannot be used at all.
pub fn read(day: i32, table: Option<&Table>, source: &str) -> Result<Day, Stop> {
    let table = table.filter(|t| !t.is_empty()).ok_or(Stop::SnapshotMissing { day })?;
    if table.fields != FIELDS {
        return Err(Stop::Fields {
            table: format!("{} 的行情快照", iso(day)),
            found: table.fields.clone(),
        });
    }
    if table.rows.iter().any(|row| row.len() != FIELDS.len()) {
        return Err(Stop::Fields {
            table: format!("{} 的行情快照", iso(day)),
            found: table.fields.clone(),
        });
    }
    let date = iso(day);
    if let Some(row) = table.rows.iter().find(|row| row[0] != date) {
        return Err(Stop::SnapshotDate {
            day,
            found: row[0].clone(),
        });
    }
    let mut out = Day::default();
    let mut by_code: BTreeMap<String, Vec<&Vec<String>>> = BTreeMap::new();
    let mut malformed: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    for row in &table.rows {
        let text = row[1].as_str();
        match from_baostock(text) {
            Some(code) if board(&code).is_some() => by_code.entry(code).or_default().push(row),
            Some(_) => *malformed.entry((text, flags::STOCK.name)).or_default() += 1,
            None => *malformed.entry((text, flags::CODE.name)).or_default() += 1,
        }
    }
    for ((text, name), rows) in malformed {
        let check = if name == flags::STOCK.name {
            &flags::STOCK
        } else {
            &flags::CODE
        };
        out.issues
            .push(skipped(check, text, day, "row_dropped", counted(check, rows), source));
    }
    for (code, rows) in by_code {
        if let Some(row) = unique(&code, &rows, day, source, &mut out.issues) {
            let text = |field: &str| text_of(&FIELDS, row, field);
            out.rows.push(stock_row(code, text, day, source, &mut out.issues));
        }
    }
    Ok(out)
}

/// The text of a field in a row of a table with fields.
pub fn text_of<'a>(fields: &[&str], row: &'a [String], field: &str) -> &'a str {
    row[fields.iter().position(|f| *f == field).expect("a field of the table")].as_str()
}

/// The one row of a stock's rows of a day: the first of several that say the same, none of several that differ; a
/// repeated row is recorded either way.
pub fn unique<'a>(
    code: &str,
    rows: &[&'a Vec<String>],
    day: i32,
    source: &str,
    issues: &mut Vec<Issue>,
) -> Option<&'a Vec<String>> {
    if rows.len() == 1 {
        return Some(rows[0]);
    }
    let same = rows.iter().all(|row| *row == rows[0]);
    let action = if same { "duplicate_dropped" } else { "row_dropped" };
    let detail = counted(&flags::UNIQUE, rows.len());
    issues.push(skipped(&flags::UNIQUE, code, day, action, detail, source));
    same.then_some(rows[0])
}

/// One stock's row, text giving its fields: its status and its bar, each checked; issues for what it breaks.
pub fn stock_row<'a>(
    code: String,
    text: impl Fn(&str) -> &'a str,
    day: i32,
    source: &str,
    issues: &mut Vec<Issue>,
) -> Row {
    let mut record = |check: &Check, action: &str, detail: String| {
        issues.push(skipped(check, &code, day, action, detail, source));
    };
    let status = match (flag(text("tradestatus")), flag(text("isST"))) {
        (Some(tradestatus), Some(st)) => Some(Status {
            tradestatus,
            st: st == 1,
        }),
        _ => {
            let detail = quoted(&flags::STATUS, &[text("tradestatus"), text("isST")]);
            record(&flags::STATUS, "status_dropped", detail);
            None
        }
    };
    let mut out = Row {
        code: code.clone(),
        bar: None,
        status,
        dropped: false,
    };
    if !digits_or_empty(text("volume")) {
        record(&flags::VOLUME, "row_dropped", quoted(&flags::VOLUME, &[text("volume")]));
        out.dropped = true;
        return out;
    }
    let volume = text("volume").parse::<i64>().ok().filter(|&v| v > 0);
    let Some(volume) = volume else { return out };
    let prices = ["open", "high", "low", "close"].map(&text);
    let refused = if !prices.iter().all(|p| price_text(p)) {
        Some((&flags::PRICE, quoted(&flags::PRICE, &prices)))
    } else if !preclose_text(text("preclose")) {
        Some((&flags::PRECLOSE, quoted(&flags::PRECLOSE, &[text("preclose")])))
    } else if !number_text(text("amount")) {
        Some((&flags::AMOUNT, quoted(&flags::AMOUNT, &[text("amount")])))
    } else {
        None
    };
    let bar = match refused {
        Some(refused) => Err(refused),
        None => parse_bar(&prices, text("preclose"), volume, text("amount")).ok_or_else(|| {
            let texts = [prices[0], prices[1], prices[2], prices[3], text("amount")];
            (&flags::PRICE_MISSING, quoted(&flags::PRICE_MISSING, &texts))
        }),
    };
    match bar {
        Err((check, detail)) => {
            record(check, "row_dropped", detail);
            out.dropped = true;
        }
        Ok(mut bar) => {
            if !(bar.low <= bar.open.min(bar.close) && bar.open.max(bar.close) <= bar.high) {
                record(&flags::PRICE_ORDER, "flagged", quoted(&flags::PRICE_ORDER, &prices));
            }
            if number_text(text("turn")) {
                bar.turn = text("turn").parse().unwrap_or(f64::NAN);
            } else {
                record(&flags::TURN, "value_dropped", quoted(&flags::TURN, &[text("turn")]));
            }
            out.bar = Some(bar);
        }
    }
    out
}

/// The bar of a traded row whose texts are well formed; None when a price or the amount is empty, or a price not
/// positive. An empty or zero preclose is left to the merge to derive. turn is NaN until read.
fn parse_bar(prices: &[&str; 4], preclose: &str, volume: i64, amount: &str) -> Option<Bar> {
    let [open, high, low, close] = prices.map(|p| li(p, 2));
    let bar = Bar {
        open: open?,
        high: high?,
        low: low?,
        close: close?,
        preclose: li(preclose, 3).filter(|&p| p > 0),
        volume,
        amount: amount.parse().ok()?,
        turn: f64::NAN,
    };
    let positive = [bar.open, bar.high, bar.low, bar.close].iter().all(|&p| p > 0);
    positive.then_some(bar)
}

/// Price text in 厘, rounded to decimals places first as wequant.data.sources.baostock._li does (half to even).
pub fn li(text: &str, decimals: i32) -> Option<i32> {
    let value: f64 = text.parse().ok()?;
    let scaled = (value * 10f64.powi(decimals)).round_ties_even() * 10f64.powi(3 - decimals);
    Some(scaled as i32)
}

/// "0" or "1".
fn flag(text: &str) -> Option<i8> {
    match text {
        "0" => Some(0),
        "1" => Some(1),
        _ => None,
    }
}

pub(super) fn skipped(check: &Check, code: &str, day: i32, action: &str, detail: String, source: &str) -> Issue {
    let table = flags::table_of(check.kind);
    issue(table, code, day, check.kind, action, Some(detail), source)
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// ^[0-9]*$
fn digits_or_empty(text: &str) -> bool {
    text.is_empty() || digits(text)
}

/// Whole fen as BaoStock prints prices: ^([0-9]+[.][0-9]{2}(00)?)?$
fn price_text(text: &str) -> bool {
    text.is_empty()
        || text.split_once('.').is_some_and(|(int, frac)| {
            digits(int) && digits(frac) && (frac.len() == 2 || (frac.len() == 4 && frac.ends_with("00")))
        })
}

/// Whole 厘: ^([0-9]+[.][0-9]{2}([0-9]0?)?)?$
fn preclose_text(text: &str) -> bool {
    text.is_empty()
        || text.split_once('.').is_some_and(|(int, frac)| {
            digits(int) && digits(frac) && (matches!(frac.len(), 2 | 3) || (frac.len() == 4 && frac.ends_with('0')))
        })
}

/// ^([0-9]+([.][0-9]+)?)?$
pub(super) fn number_text(text: &str) -> bool {
    text.is_empty()
        || match text.split_once('.') {
            Some((int, frac)) => digits(int) && digits(frac),
            None => digits(text),
        }
}
