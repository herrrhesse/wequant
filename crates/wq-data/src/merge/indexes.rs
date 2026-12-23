//! An index's daily bars on the merged days from its query_history_k_data_plus table (wequant.data.update's
//! _fetch_indexes, parse_index). A row without a close is a day without data and rows of other days are not read. A
//! row with a date that is no date, of another code, with a number that is none, or one of two different rows of a
//! day is dropped (index_row_malformed / row_dropped), one row per index and day (a date that is no date counts on
//! the last merged day).

use std::collections::BTreeMap;

use wq_source::Table;
use wq_store::date::parse_iso;
use wq_store::roles::Issue;
use wq_store::{Code, TableData, code_bytes, code_str};

use super::codes::to_baostock;
use super::factors::ex_date;
use super::flags::{self, Check};
use super::issues::{issue, quoted};
use super::snapshot::{li, number_text};

/// The fields asked for (wequant.data.sources.baostock.INDEX_FIELDS).
pub const FIELDS: [&str; 8] = ["date", "code", "open", "high", "low", "close", "volume", "amount"];

/// Index bars by index code and date (meta/index_bars).
pub type Bars = BTreeMap<(String, i32), IndexBar>;

/// One index bar: prices in 厘 (three decimals of a point), volume in shares, amount in yuan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IndexBar {
    pub date: i32,
    pub prices: [i32; 4],
    pub volume: i64,
    pub amount: f64,
}

/// The days of a calendar an index lacks a bar of, from its first bar on (every day, without one): BaoStock may have
/// them by now.
pub fn lacking(bars: &Bars, index: &str, calendar: &[i32]) -> Vec<i32> {
    let has = |day: &i32| bars.contains_key(&(index.to_string(), *day));
    let first = calendar.iter().position(has).unwrap_or(0);
    calendar[first..].iter().filter(|day| !has(day)).copied().collect()
}

/// The days a merge reads an index's bars on, ascending: its own days and those before them the index lacks.
pub fn wanted(bars: &Bars, index: &str, calendar: &[i32], days: &[i32]) -> Vec<i32> {
    let mut wanted = [&lacking(bars, index, calendar), days].concat();
    wanted.sort_unstable();
    wanted
}

/// Whether an issue is of an index bar that is there now and was not before.
pub fn is_filled(issue: &Issue, before: &Bars, now: &Bars) -> bool {
    let day = parse_iso(&issue.date).filter(|_| issue.table == "index_bars");
    let bar = day.map(|day| (issue.code.clone(), day));
    bar.is_some_and(|bar| now.contains_key(&bar) && !before.contains_key(&bar))
}

/// The index's bars on days, by date; the issues of the rows dropped.
pub fn bars(index: &str, table: &Table, days: &[i32], source: &str) -> (BTreeMap<i32, IndexBar>, Vec<Issue>) {
    let wanted = to_baostock(index);
    let mut issues: BTreeMap<i32, Issue> = BTreeMap::new();
    let mut record = |check: &Check, day: i32, texts: &[&str]| {
        let detail = quoted(check, texts);
        let row = issue(
            "index_bars",
            index,
            day,
            check.kind,
            "row_dropped",
            Some(detail),
            source,
        );
        issues.entry(day).or_insert(row);
    };
    let mut found: BTreeMap<i32, Vec<&Vec<String>>> = BTreeMap::new();
    let last = *days.last().expect("days to merge");
    for row in table.rows.iter().filter(|row| !row[5].is_empty()) {
        match ex_date(&row[0]) {
            None => record(&flags::INDEX_DATE, last, &[&row[0]]),
            Some(day) if days.binary_search(&day).is_err() => {}
            Some(day) if row[1] != wanted => record(&flags::INDEX_CODE, day, &[&row[1]]),
            Some(day) => found.entry(day).or_default().push(row),
        }
    }
    let mut out = BTreeMap::new();
    for (day, rows) in found {
        let row = rows[0];
        if rows.iter().any(|r| *r != row) {
            record(&flags::INDEX_UNIQUE, day, &[]);
            continue;
        }
        let numbers: Vec<&str> = row[2..8].iter().map(String::as_str).collect();
        match parse(&numbers) {
            Some((prices, volume, amount)) => {
                out.insert(
                    day,
                    IndexBar {
                        date: day,
                        prices,
                        volume,
                        amount,
                    },
                );
            }
            None => record(&flags::INDEX_NUMBER, day, &numbers),
        }
    }
    (out, issues.into_values().collect())
}

/// OHLC in 厘 (rounded to three decimals, half to even), volume (truncated) and amount of well-formed number texts.
fn parse(texts: &[&str]) -> Option<([i32; 4], i64, f64)> {
    if !texts.iter().all(|t| !t.is_empty() && number_text(t)) {
        return None;
    }
    let prices = [li(texts[0], 3)?, li(texts[1], 3)?, li(texts[2], 3)?, li(texts[3], 3)?];
    Some((prices, texts[4].parse::<f64>().ok()? as i64, texts[5].parse().ok()?))
}

/// The version's meta/index_bars, by index code and date.
pub fn stored(store: &wq_store::Store) -> wq_store::Result<Bars> {
    let table = store.table(wq_store::fields::INDEX_BARS.role)?;
    let (code, date) = (table.column::<Code>("code")?, table.column::<i32>("date")?);
    let prices = ["open", "high", "low", "close"].map(|p| table.column::<i32>(p));
    let [open, high, low, close] = prices;
    let (open, high, low, close) = (open?, high?, low?, close?);
    let (volume, amount) = (table.column::<i64>("volume")?, table.column::<f64>("amount")?);
    Ok((0..table.rows())
        .map(|i| {
            let prices = [open[i], high[i], low[i], close[i]];
            let bar = IndexBar {
                date: date[i],
                prices,
                volume: volume[i],
                amount: amount[i],
            };
            ((code_str(&code[i]).to_string(), date[i]), bar)
        })
        .collect())
}

/// meta/index_bars of the bars, by index code and date.
pub fn table(bars: &Bars) -> wq_store::Result<TableData> {
    let codes: Vec<Code> = bars
        .keys()
        .map(|(code, _)| code_bytes(code).expect("an index code"))
        .collect();
    let column = |price: usize| bars.values().map(|b| b.prices[price]).collect::<Vec<i32>>();
    TableData::new(bars.len())
        .column("code", &codes)?
        .column("date", &bars.values().map(|b| b.date).collect::<Vec<_>>())?
        .column("open", &column(0))?
        .column("high", &column(1))?
        .column("low", &column(2))?
        .column("close", &column(3))?
        .column("volume", &bars.values().map(|b| b.volume).collect::<Vec<_>>())?
        .column("amount", &bars.values().map(|b| b.amount).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(days: impl IntoIterator<Item = i32>) -> Bars {
        let bar = |date| IndexBar {
            date,
            prices: [1; 4],
            volume: 1,
            amount: 1.0,
        };
        let keyed = |day| (("000300.SH".to_string(), day), bar(day));
        days.into_iter().map(keyed).collect()
    }

    #[test]
    fn an_index_lacks_no_day_before_its_first_bar() {
        let bars = on([12, 14]);
        assert_eq!(lacking(&bars, "000300.SH", &[10, 11, 12, 13, 14, 15]), [13, 15]);
        assert_eq!(lacking(&bars, "000905.SH", &[10, 11]), [10, 11]); // without a bar: every day
    }

    #[test]
    fn a_day_merged_between_others_is_read_with_the_days_lacking_after_it() {
        assert_eq!(wanted(&on([10, 12]), "000300.SH", &[10, 12, 13], &[11]), [11, 13]);
    }

    /// A member list's issue has the index's code and a day of it too.
    #[test]
    fn a_bar_filled_in_ends_the_issues_of_index_bars_alone() {
        let of = |table| issue(table, "000300.SH", 11, "kind", "action", None, "source");
        let (before, now) = (on([10]), on([10, 11]));
        assert!(is_filled(&of("index_bars"), &before, &now));
        assert!(!is_filled(&of("index_members"), &before, &now));
    }
}
