//! What the user's files hold and which rows break which rule, read once from end to end; nothing is written.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use super::Failure;
use super::files::{self, File, Kind, On, Source};
use super::row::{Broken, Header, Listed, OPENING, Row, Stock};
use crate::merge::{Bar, is_beijing, paid};

/// How many rows that break a rule are shown.
const EXAMPLES: usize = 5;
/// The most rows dropped that are recorded, each a data_issues row.
const MOST_DROPPED: usize = 100_000;
/// No holiday is longer: the days between are missing in the files.
const LONGEST_HOLIDAY: i32 = 20;

/// What a row can break; the names are the operation's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rule {
    MissingColumns,
    Unreadable,
    NotAStock,
    Duplicate,
    PriceOrder,
    PriceDecimals,
    AveragePrice,
    FactorGap,
}

impl Rule {
    /// Whether the rows that break it are imported all the same.
    pub fn keeps(self) -> bool {
        matches!(
            self,
            Rule::PriceOrder | Rule::PriceDecimals | Rule::AveragePrice | Rule::FactorGap
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Example {
    pub file: String,
    /// None for a file's columns.
    pub line: Option<usize>,
    pub text: String,
}

/// The rows that break a rule, and the first of them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Problem {
    pub rows: usize,
    pub examples: Vec<Example>,
}

/// Why the files cannot be imported as they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unfit {
    /// None of them has daily bars.
    NoBarFile,
    MissingColumns,
    /// No row of them gives a bar.
    NoBars,
    /// So many rows of stocks do not read.
    TooManyDropped(usize),
}

/// How many stocks lack what, of all that have a bar.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lacks {
    /// A factor on every day.
    pub factor: usize,
    pub st: usize,
    pub turn: usize,
    pub name: usize,
    pub list_date: usize,
    /// The days between a stock's first bar and its last one without a row, and of how many stocks.
    pub rows: usize,
    pub with_rows_lacking: usize,
    pub beijing: usize,
    /// The longest time no stock has a row in, longer than any holiday: the days before and after it.
    pub gap: Option<(i32, i32)>,
}

/// What the files hold.
#[derive(Debug)]
pub struct Check {
    pub files: Vec<File>,
    pub unfit: Option<Unfit>,
    /// The rows of daily bars, and those of them of a day without trading.
    pub rows: usize,
    pub suspended: usize,
    /// The optional columns found.
    pub optional: Vec<&'static str>,
    pub problems: BTreeMap<Rule, Problem>,
    pub lacks: Lacks,
    /// The days some stock has a bar of.
    pub calendar: Vec<i32>,
    /// The stocks with a bar, by the day of the first and their code.
    pub(super) stocks: Vec<Stock>,
    pub(super) listed: HashMap<Stock, Listed>,
    pub(super) sources: Vec<Source>,
}

impl Check {
    pub fn stocks(&self) -> usize {
        self.stocks.len()
    }

    pub(super) fn found(&mut self, rule: Rule, file: &str, line: Option<usize>, text: impl FnOnce() -> String) {
        let problem = self.problems.entry(rule).or_default();
        problem.rows += 1;
        if problem.examples.len() < EXAMPLES {
            problem.examples.push(Example {
                file: file.into(),
                line,
                text: text(),
            });
        }
    }
}

/// Some days since the exchanges opened.
#[derive(Default)]
struct Days(Vec<u64>);

impl Days {
    fn place(day: i32) -> (usize, u64) {
        let at = (day - OPENING) as usize;
        (at / 64, 1 << (at % 64))
    }

    fn has(&self, day: i32) -> bool {
        let (at, bit) = Days::place(day);
        self.0.get(at).is_some_and(|days| days & bit != 0)
    }

    /// Whether it was new.
    fn add(&mut self, day: i32) -> bool {
        let new = !self.has(day);
        let (at, bit) = Days::place(day);
        self.0.resize(self.0.len().max(at + 1), 0);
        self.0[at] |= bit;
        new
    }

    fn list(&self) -> Vec<i32> {
        let last = OPENING + self.0.len() as i32 * 64;
        (OPENING..last).filter(|&day| self.has(day)).collect()
    }
}

/// What is known of a stock so far.
#[derive(Default)]
struct Seen {
    days: Days,
    bars: Option<(i32, i32)>,
    st: bool,
    turn: bool,
    factor: bool,
    /// The bars without a factor, and the first of them.
    without: Problem,
}

/// Read the files the paths name; today is the last day a row can be of.
pub fn check(paths: &[PathBuf], today: i32, on: On) -> Result<Check, Failure> {
    let mut check = Check {
        files: Vec::new(),
        unfit: None,
        rows: 0,
        suspended: 0,
        optional: Vec::new(),
        problems: BTreeMap::new(),
        lacks: Lacks::default(),
        calendar: Vec::new(),
        stocks: Vec::new(),
        listed: HashMap::new(),
        sources: Vec::new(),
    };
    let mut all: HashMap<Stock, Seen> = HashMap::new();
    let (mut traded, mut dropped) = (Days::default(), 0);
    for path in files::named(paths)? {
        let name = files::name(&path);
        let (mut kind, mut rows) = (Kind::Other, 0);
        if let Some(source) = Source::open(&path, on)? {
            for column in source.header.optional() {
                if !check.optional.contains(&column) {
                    check.optional.push(column);
                }
            }
            match &source.header {
                Header::Bars(_) => {
                    kind = Kind::Bars;
                    source.bars(today, on, &mut |line, row| {
                        rows += 1;
                        let at = (name.as_str(), line);
                        if let Some(row) = check.sound(at, row, &mut dropped) {
                            check.row(at, &row, &mut all, &mut traded);
                        }
                    })?;
                    check.rows += rows;
                }
                Header::Securities(columns) => {
                    kind = Kind::Securities;
                    let mut buffer = Vec::new();
                    source.lines(on, &mut |line, text| {
                        rows += 1;
                        match columns.listed(text, &mut buffer) {
                            Ok((stock, listed)) => drop(check.listed.entry(stock).or_insert(listed)),
                            Err(Broken::NotAStock(_)) => {} // a list of everything has funds too
                            Err(Broken::Unreadable(text, _)) => {
                                check.found(Rule::Unreadable, &name, Some(line), || text);
                            }
                        }
                    })?;
                }
                Header::Lacks(columns) => {
                    for column in columns {
                        check.found(Rule::MissingColumns, &name, None, || (*column).into());
                    }
                }
            }
            check.sources.push(source);
        }
        check.files.push(File { name, kind, rows });
    }
    check.conclude(all, &traded);
    check.unfit = check.why_unfit(dropped);
    Ok(check)
}

impl Check {
    /// The row, if it reads; else its problem. Dropped counts those of a stock's day.
    fn sound(&mut self, (file, line): (&str, usize), row: Result<Row, Broken>, dropped: &mut usize) -> Option<Row> {
        match row {
            Ok(row) => return Some(row),
            Err(Broken::NotAStock(text)) => self.found(Rule::NotAStock, file, Some(line), || text),
            Err(Broken::Unreadable(text, of)) => {
                *dropped += usize::from(of.is_some());
                self.found(Rule::Unreadable, file, Some(line), || text);
            }
        }
        None
    }

    fn row(&mut self, (file, line): (&str, usize), row: &Row, all: &mut HashMap<Stock, Seen>, traded: &mut Days) {
        let seen = all.entry(row.stock).or_default();
        if !seen.days.add(row.day) {
            let text = || format!("{} {}", row.stock, wq_store::date::iso(row.day));
            return self.found(Rule::Duplicate, file, Some(line), text);
        }
        seen.st |= row.st >= 0;
        seen.factor |= row.factor.is_some();
        let Some(bar) = &row.bar else {
            self.suspended += 1;
            return;
        };
        let (first, last) = seen.bars.unwrap_or((row.day, row.day));
        seen.bars = Some((first.min(row.day), last.max(row.day)));
        traded.add(row.day);
        seen.turn |= !bar.turn.is_nan();
        if row.factor.is_none() {
            seen.without.rows += 1;
            if seen.without.examples.len() < EXAMPLES {
                seen.without.examples.push(Example {
                    file: file.into(),
                    line: Some(line),
                    text: format!("{} factor=", row.stock),
                });
            }
        }
        let line = Some(line);
        if let Some(text) = &row.fine {
            self.found(Rule::PriceDecimals, file, line, || text.clone());
        }
        if is_disordered(bar) {
            self.found(Rule::PriceOrder, file, line, || prices(bar));
        }
        if !paid(bar) {
            self.found(Rule::AveragePrice, file, line, || average(bar));
        }
    }

    /// What only all rows together say.
    fn conclude(&mut self, all: HashMap<Stock, Seen>, traded: &Days) {
        self.calendar = traded.list();
        let mut stocks: Vec<(i32, Stock)> = Vec::new();
        let mut gaps = Problem::default();
        let lacks = &mut self.lacks;
        for (stock, seen) in all {
            let Some((first, last)) = seen.bars else { continue };
            stocks.push((first, stock));
            let from = self.calendar.partition_point(|&day| day < first);
            let days = self.calendar[from..].iter().take_while(|&&day| day <= last);
            let without = days.filter(|&&day| !seen.days.has(day)).count();
            lacks.rows += without;
            lacks.with_rows_lacking += usize::from(without > 0);
            lacks.st += usize::from(!seen.st);
            lacks.turn += usize::from(!seen.turn);
            lacks.factor += usize::from(!seen.factor);
            lacks.beijing += usize::from(is_beijing(&stock.to_string()));
            let listed = self.listed.get(&stock);
            lacks.name += usize::from(listed.is_none_or(|listed| listed.name.is_none()));
            lacks.list_date += usize::from(listed.is_none_or(|listed| listed.list_date.is_none()));
            if seen.factor {
                gaps.rows += seen.without.rows;
                gaps.examples.extend(seen.without.examples);
            }
        }
        let longest = self.calendar.windows(2).max_by_key(|pair| pair[1] - pair[0]);
        lacks.gap = longest
            .filter(|pair| pair[1] - pair[0] > LONGEST_HOLIDAY)
            .map(|pair| (pair[0], pair[1]));
        stocks.sort_unstable();
        self.stocks = stocks.into_iter().map(|(_, stock)| stock).collect();
        if gaps.rows > 0 {
            let place = |example: &Example| {
                let file = self.files.iter().position(|file| file.name == example.file);
                (file, example.line)
            };
            gaps.examples.sort_by_key(place);
            gaps.examples.truncate(EXAMPLES);
            self.problems.insert(Rule::FactorGap, gaps);
        }
        let order = [
            "preclose",
            "factor",
            "st",
            "tradestatus",
            "turn",
            "name",
            "list_date",
            "delist_date",
        ];
        self.optional
            .sort_by_key(|column| order.iter().position(|name| name == column));
    }

    fn why_unfit(&self, dropped: usize) -> Option<Unfit> {
        if self.problems.contains_key(&Rule::MissingColumns) {
            Some(Unfit::MissingColumns)
        } else if self.files.iter().all(|file| file.kind != Kind::Bars) {
            Some(Unfit::NoBarFile)
        } else if self.stocks.is_empty() {
            Some(Unfit::NoBars)
        } else if dropped > MOST_DROPPED {
            Some(Unfit::TooManyDropped(dropped))
        } else {
            None
        }
    }
}

/// Whether the four prices contradict each other.
pub(super) fn is_disordered(bar: &Bar) -> bool {
    bar.low > bar.open.min(bar.close) || bar.high < bar.open.max(bar.close)
}

fn yuan(li: i32) -> f64 {
    f64::from(li) / 1000.0
}

pub(super) fn prices(bar: &Bar) -> String {
    let [open, high, low, close] = [bar.open, bar.high, bar.low, bar.close].map(yuan);
    format!("open={open} high={high} low={low} close={close}")
}

fn average(bar: &Bar) -> String {
    let average = bar.amount / bar.volume as f64;
    format!("成交均价 {average:.3}，最低 {}，最高 {}", yuan(bar.low), yuan(bar.high))
}
