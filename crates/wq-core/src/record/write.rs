use std::collections::{BTreeSet, HashMap, HashSet};

use rayon::prelude::*;
use wq_store::{Code, Error, Result, TableData, code_bytes};

use super::{Decision, Exit, Frames, MarketDay, Sell};

/// The parts of frames in a record file, by name: the codes and the texts that the tables count in, then the tables.
/// Equal frames have equal parts, whatever the panel they were made on.
pub fn parts(frames: &Frames) -> Result<Vec<(&'static str, Vec<u8>)>> {
    let sheets = sheets(frames);
    let shared = Shared::of(&sheets, frames)?;
    let mut parts = shared.parts()?;
    for sheet in &sheets {
        parts.push((sheet.name, sheet.table(&shared, frames)?.bytes()));
    }
    Ok(parts)
}

/// What the tables count in.
struct Shared<'a> {
    /// The place of each stock of the panel among the codes; None for one that no table names.
    stocks: Vec<Option<i32>>,
    codes: Vec<Code>,
    /// In order, each once.
    texts: Vec<&'a str>,
    /// Where each is among them.
    places: HashMap<&'a str, i16>,
}

impl<'a> Shared<'a> {
    fn of(sheets: &[Sheet<'a>], frames: &Frames) -> Result<Shared<'a>> {
        let columns = || {
            sheets
                .iter()
                .flat_map(|sheet| sheet.columns.iter().map(|(_, of)| (sheet.rows, of)))
        };
        let mut is_named = vec![false; frames.codes.len()];
        for (rows, column) in columns() {
            if let Column::Stock(col) = column {
                (0..rows).for_each(|row| is_named[col(row)] = true);
            }
        }
        let texts: Vec<_> = columns().filter_map(|(rows, column)| column.texts(rows)).collect();
        let texts: Vec<HashSet<&str>> = texts.into_par_iter().map(|texts| texts.collect()).collect();
        let texts: BTreeSet<&str> = texts.into_iter().flatten().collect();
        if texts.len() > i16::MAX as usize {
            return Err(Error::Invalid(format!(
                "{} different texts are too many for a record",
                texts.len()
            )));
        }
        let mut named: Vec<usize> = (0..is_named.len()).filter(|&col| is_named[col]).collect();
        named.sort_by_key(|&col| &frames.codes[col]);
        let mut stocks = vec![None; is_named.len()];
        for (place, &col) in named.iter().enumerate() {
            stocks[col] = Some(place as i32);
        }
        let code = |&col: &usize| {
            let code = &frames.codes[col];
            code_bytes(code).ok_or_else(|| Error::Invalid(format!("{code:?} is no code")))
        };
        Ok(Shared {
            stocks,
            codes: named.iter().map(code).collect::<Result<_>>()?,
            places: texts.iter().zip(0..).map(|(&text, place)| (text, place)).collect(),
            texts: texts.into_iter().collect(),
        })
    }

    fn parts(&self) -> Result<Vec<(&'static str, Vec<u8>)>> {
        let end = |sum: &mut u32, text: &&str| {
            *sum += text.len() as u32;
            Some(*sum)
        };
        let ends: Vec<u32> = self.texts.iter().scan(0, end).collect();
        Ok(vec![
            (
                "codes",
                TableData::new(self.codes.len()).column("code", &self.codes)?.bytes(),
            ),
            ("texts", TableData::new(ends.len()).column("end", &ends)?.bytes()),
            ("utf8", self.texts.concat().into_bytes()),
        ])
    }
}

/// What a table says of a row.
type Of<'a, T> = Box<dyn Fn(usize) -> T + Sync + 'a>;

enum Column<'a> {
    /// Rows of [`Frames::dates`].
    Day(Of<'a, usize>),
    /// Columns of [`Frames::codes`].
    Stock(Of<'a, usize>),
    Date(Of<'a, i32>),
    Text(Of<'a, Option<&'a str>>),
    /// NaN without a value.
    Real(Of<'a, f64>),
    Count(Of<'a, Option<u32>>),
    Flag(Of<'a, Option<bool>>),
}

impl<'a> Column<'a> {
    /// What each of the rows says; None for a column of something else.
    fn texts(&self, rows: usize) -> Option<impl Iterator<Item = &'a str> + Send> {
        match self {
            Column::Text(text) => Some((0..rows).filter_map(text)),
            _ => None,
        }
    }
}

struct Sheet<'a> {
    name: &'static str,
    rows: usize,
    columns: Vec<(String, Column<'a>)>,
}

impl Sheet<'_> {
    fn table(&self, shared: &Shared<'_>, frames: &Frames) -> Result<TableData> {
        let columns = self
            .columns
            .par_iter()
            .map(|(name, column)| self.column(name, column, shared, frames));
        let columns: Vec<TableData> = columns.collect::<Result<_>>()?;
        Ok(columns.into_iter().fold(TableData::new(self.rows), TableData::beside))
    }

    fn column(&self, name: &str, column: &Column<'_>, shared: &Shared<'_>, frames: &Frames) -> Result<TableData> {
        let table = TableData::new(self.rows);
        match column {
            Column::Day(row) => table.column(name, &self.each(|i| frames.dates[row(i)])),
            Column::Stock(col) => table.column(name, &self.each(|i| shared.stocks[col(i)].expect("a stock it names"))),
            Column::Text(text) => table.column(name, &self.each(|i| text(i).map_or(-1, |text| shared.places[text]))),
            Column::Date(day) => table.column(name, &self.each(day)),
            Column::Real(value) => table.column(name, &self.each(value)),
            Column::Flag(value) => table.column(name, &self.each(|i| value(i).map_or(-1, i8::from))),
            Column::Count(value) => {
                let count = |i| value(i).map_or(Ok(-1), i32::try_from);
                let counts: std::result::Result<Vec<i32>, _> = (0..self.rows).map(count).collect();
                let too_large = |_| Error::Invalid(format!("a value of {name} is too large for a record"));
                table.column(name, &counts.map_err(too_large)?)
            }
        }
    }

    fn each<T>(&self, of: impl Fn(usize) -> T) -> Vec<T> {
        (0..self.rows).map(of).collect()
    }
}

/// A table under way: each method adds a column of what it says of every row.
struct Rows<'a, T> {
    rows: &'a [T],
    sheet: Sheet<'a>,
}

impl<'a, T: Sync> Rows<'a, T> {
    fn of(name: &'static str, rows: &'a [T]) -> Rows<'a, T> {
        let columns = Vec::new();
        Rows {
            rows,
            sheet: Sheet {
                name,
                rows: rows.len(),
                columns,
            },
        }
    }

    fn column(mut self, name: &str, column: Column<'a>) -> Self {
        self.sheet.columns.push((name.into(), column));
        self
    }

    fn each<U>(&self, of: impl Fn(&'a T) -> U + Sync + 'a) -> Of<'a, U> {
        let rows = self.rows;
        Box::new(move |i| of(&rows[i]))
    }

    fn day(self, row: impl Fn(&T) -> usize + Sync + 'a) -> Self {
        let row = self.each(row);
        self.column("date", Column::Day(row))
    }

    fn stock(self, col: impl Fn(&T) -> usize + Sync + 'a) -> Self {
        let col = self.each(col);
        self.column("code", Column::Stock(col))
    }

    fn date(self, name: &str, day: impl Fn(&T) -> i32 + Sync + 'a) -> Self {
        let day = self.each(day);
        self.column(name, Column::Date(day))
    }

    fn text(self, name: &str, text: impl Fn(&'a T) -> Option<&'a str> + Sync + 'a) -> Self {
        let text = self.each(text);
        self.column(name, Column::Text(text))
    }

    fn real(self, name: &str, value: impl Fn(&T) -> f64 + Sync + 'a) -> Self {
        let value = self.each(value);
        self.column(name, Column::Real(value))
    }

    fn maybe(self, name: &str, value: impl Fn(&T) -> Option<f64> + Sync + 'a) -> Self {
        self.real(name, move |row| value(row).unwrap_or(f64::NAN))
    }

    fn count(self, name: &str, value: impl Fn(&T) -> Option<u32> + Sync + 'a) -> Self {
        let value = self.each(value);
        self.column(name, Column::Count(value))
    }

    fn flag(self, name: &str, value: impl Fn(&T) -> Option<bool> + Sync + 'a) -> Self {
        let value = self.each(value);
        self.column(name, Column::Flag(value))
    }
}

fn sheets(frames: &Frames) -> Vec<Sheet<'_>> {
    let ledger = &frames.ledger;
    let mut daily = Rows::of("daily", &ledger.daily)
        .day(|day| day.row)
        .real("equity", |day| day.equity)
        .real("cash", |day| day.cash)
        .real("bought", |day| day.bought)
        .real("sold", |day| day.sold);
    if let Some(closes) = &frames.benchmark {
        daily = daily.column("benchmark", Column::Real(Box::new(|i| closes[i])));
    }
    let positions = Rows::of("positions", &ledger.positions)
        .day(|held| held.row)
        .stock(|held| held.col)
        .real("shares", |held| held.shares)
        .real("value", |held| held.value);
    let orders = Rows::of("orders", &ledger.orders)
        .day(|order| order.row)
        .stock(|order| order.col)
        .text("status", |order| Some(order.status.name()))
        .text("side", |order| Some(order.side))
        .real("requested", |order| order.requested)
        .real("shares", |order| order.shares)
        .maybe("price", |order| order.price)
        .real("value", |order| order.value)
        .maybe("day_amount", |order| order.day_amount)
        .real("commission", |order| order.commission)
        .real("stamp_tax", |order| order.stamp_tax)
        .real("transfer_fee", |order| order.transfer_fee)
        .real("slippage", |order| order.slippage)
        .text("reason", |order| order.reason.map(|reason| reason.name()));
    let delisted = Rows::of("delisted", &ledger.delisted)
        .day(|cleared| cleared.row)
        .stock(|cleared| cleared.col)
        .text("treatment", |cleared| Some(cleared.treatment.name()))
        .real("shares", |cleared| cleared.shares)
        .real("value", |cleared| cleared.value)
        .real("cash", |cleared| cleared.cash);
    let picks = Rows::of("picks", &frames.picks)
        .day(|pick| pick.row)
        .stock(|pick| pick.col)
        .text("role", |pick| Some(pick.role))
        .count("rank", |pick| Some(pick.rank))
        .real("score", |pick| pick.score)
        .maybe("weight", |pick| pick.weight)
        .maybe("raw_weight", |pick| pick.raw_weight)
        .flag("capped", |pick| Some(pick.capped));
    let funnel = Rows::of("funnel", &frames.funnel)
        .day(|step| step.row)
        .text("step", |step| Some(&step.step))
        .count("passed", |step| Some(step.passed))
        .count("left", |step| step.left);
    let anomalies = Rows::of("anomalies", &frames.anomalies)
        .day(|found| found.row)
        .stock(|found| found.col)
        .text("channel", |found| Some(&found.channel))
        .date("anomaly_date", |found| found.anomaly_date)
        .text("kind", |found| Some(&found.kind))
        .text("class", |found| Some(&found.class))
        .text("level", |found| Some(&found.level))
        .text("root", |found| found.root.as_deref())
        .flag("full_history", |found| found.full_history)
        .text("decision", |found| found.decision.as_deref())
        .text("order_status", |found| found.order_status.as_deref())
        .maybe("value", |found| found.value)
        .maybe("share", |found| found.share)
        .count("seq", |found| Some(found.seq));
    let verdicts = Rows::of("verdicts", &frames.verdicts).text("name", |of| Some(&of.name));
    let mut sheets = vec![
        daily.sheet,
        positions.sheet,
        orders.sheet,
        delisted.sheet,
        picks.sheet,
        funnel.sheet,
        verdicts.sheet,
        detail(frames),
        anomalies.sheet,
    ];
    sheets.extend(frames.exits.as_deref().map(exits));
    sheets.extend(frames.market.as_deref().map(market));
    sheets
}

fn detail(frames: &Frames) -> Sheet<'_> {
    fn sell(made: &Decision) -> Option<&Sell> {
        made.sell.as_ref()
    }
    let mut rows = Rows::of("detail", &frames.decisions)
        .day(|made| made.row)
        .stock(|made| made.col);
    for (i, of) in frames.verdicts.iter().enumerate() {
        rows = rows.column(&format!("v{i}"), Column::Flag(Box::new(|k| of.verdicts[k])));
    }
    rows.flag("scored", |made| Some(made.scored))
        .count("rank", |made| made.rank)
        .flag("held", |made| Some(made.held))
        .text("action", |made| Some(&made.action))
        .text("sell_kind", |made| sell(made).map(|sell| &*sell.kind))
        .text("sell_step", |made| sell(made).and_then(|sell| sell.step.as_deref()))
        .count("sell_rank", |made| sell(made).and_then(|sell| sell.rank))
        .count("sell_limit", |made| sell(made).and_then(|sell| sell.limit))
        .sheet
}

fn market(days: &[MarketDay]) -> Sheet<'_> {
    Rows::of("market", days)
        .day(|day| day.row)
        .flag("holds", |day| day.holds)
        .text("reason", |day| day.reason.as_deref())
        .flag("looked", |day| Some(day.looked))
        .text("action", |day| day.action.as_deref())
        .sheet
}

fn exits(exits: &[Exit]) -> Sheet<'_> {
    Rows::of("exits", exits)
        .day(|exit| exit.row)
        .stock(|exit| exit.col)
        .text("rule", |exit| Some(&exit.rule))
        .date("first", |exit| exit.first)
        .maybe("value", |exit| exit.value)
        .real("cost", |exit| exit.cost)
        .maybe("close", |exit| exit.close)
        .real("peak", |exit| exit.peak)
        .count("days", |exit| exit.days)
        .count("limit", |exit| exit.limit)
        .text("name", |exit| exit.name.as_deref())
        .text("period", |exit| exit.period.as_deref())
        .sheet
}
