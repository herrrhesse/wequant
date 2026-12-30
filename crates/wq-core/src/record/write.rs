use std::collections::{BTreeMap, BTreeSet};

use wq_store::{Code, Error, Result, TableData, code_bytes};

use super::{Decision, Exit, Frames, MarketDay, Sell};

/// The parts of frames in a record file, by name: the codes and the texts that the tables count in, then the tables.
/// Equal frames have equal parts, whatever the panel they were made on.
pub fn parts(frames: &Frames) -> Result<Vec<(&'static str, Vec<u8>)>> {
    let sheets = sheets(frames);
    let columns = || sheets.iter().flat_map(|sheet| &sheet.columns);
    let (mut stocks, mut texts) = (BTreeMap::new(), BTreeSet::new());
    for (_, column) in columns() {
        match column {
            Column::Stock(cols) => stocks.extend(cols.iter().map(|&col| (frames.codes[col].as_str(), 0))),
            Column::Text(names) => texts.extend(names.iter().flatten().copied()),
            _ => {}
        }
    }
    for (place, code) in stocks.values_mut().enumerate() {
        *code = place as i32;
    }
    let texts: Vec<&str> = texts.into_iter().collect();
    if texts.len() > i16::MAX as usize {
        return Err(Error::Invalid(format!(
            "{} different texts are too many for a record",
            texts.len()
        )));
    }
    let no_code = |code: &str| Error::Invalid(format!("{code:?} is no code"));
    let codes = stocks.keys().map(|code| code_bytes(code).ok_or_else(|| no_code(code)));
    let codes = codes.collect::<Result<Vec<Code>>>()?;
    let end = |sum: &mut u32, text: &&str| {
        *sum += text.len() as u32;
        Some(*sum)
    };
    let ends: Vec<u32> = texts.iter().scan(0, end).collect();
    let mut parts = vec![
        ("codes", TableData::new(codes.len()).column("code", &codes)?.bytes()),
        ("texts", TableData::new(texts.len()).column("end", &ends)?.bytes()),
        ("utf8", texts.concat().into_bytes()),
    ];
    for sheet in &sheets {
        let mut table = TableData::new(sheet.rows);
        for (name, column) in &sheet.columns {
            table = match column {
                Column::Day(rows) => table.column(name, &each(rows, |&row| frames.dates[row]))?,
                Column::Stock(cols) => table.column(name, &each(cols, |&col| stocks[frames.codes[col].as_str()]))?,
                Column::Text(names) => table.column(name, &each(names, |&name| place(&texts, name)))?,
                Column::Date(days) => table.column(name, days)?,
                Column::Real(values) => table.column(name, values)?,
                Column::Flag(values) => table.column(name, &each(values, |value| value.map_or(-1, i8::from)))?,
                Column::Count(values) => table.column(name, &counts(name, values)?)?,
            };
        }
        parts.push((sheet.name, table.bytes()));
    }
    Ok(parts)
}

fn each<T, U>(values: &[T], of: impl Fn(&T) -> U) -> Vec<U> {
    values.iter().map(of).collect()
}

/// Where name is in texts; -1 for none.
fn place(texts: &[&str], name: Option<&str>) -> i16 {
    name.map_or(-1, |name| texts.partition_point(|text| *text < name) as i16)
}

fn counts(name: &str, values: &[Option<u32>]) -> Result<Vec<i32>> {
    let counted = values.iter().map(|value| value.map_or(Ok(-1), i32::try_from));
    let too_large = |_| Error::Invalid(format!("a value of {name} is too large for a record"));
    counted.collect::<std::result::Result<_, _>>().map_err(too_large)
}

enum Column<'a> {
    /// Rows of [`Frames::dates`].
    Day(Vec<usize>),
    /// Columns of [`Frames::codes`].
    Stock(Vec<usize>),
    Date(Vec<i32>),
    Text(Vec<Option<&'a str>>),
    /// NaN without a value.
    Real(Vec<f64>),
    Count(Vec<Option<u32>>),
    Flag(Vec<Option<bool>>),
}

struct Sheet<'a> {
    name: &'static str,
    rows: usize,
    columns: Vec<(String, Column<'a>)>,
}

/// A table under way: each method adds a column of what it says of every row.
struct Rows<'a, T> {
    rows: &'a [T],
    sheet: Sheet<'a>,
}

impl<'a, T> Rows<'a, T> {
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

    fn day(self, row: impl Fn(&T) -> usize) -> Self {
        let rows = each(self.rows, row);
        self.column("date", Column::Day(rows))
    }

    fn stock(self, col: impl Fn(&T) -> usize) -> Self {
        let cols = each(self.rows, col);
        self.column("code", Column::Stock(cols))
    }

    fn date(self, name: &str, day: impl Fn(&T) -> i32) -> Self {
        let days = each(self.rows, day);
        self.column(name, Column::Date(days))
    }

    fn text(self, name: &str, text: impl Fn(&'a T) -> Option<&'a str>) -> Self {
        let texts = self.rows.iter().map(text).collect();
        self.column(name, Column::Text(texts))
    }

    fn real(self, name: &str, value: impl Fn(&T) -> f64) -> Self {
        let values = each(self.rows, value);
        self.column(name, Column::Real(values))
    }

    fn maybe(self, name: &str, value: impl Fn(&T) -> Option<f64>) -> Self {
        self.real(name, |row| value(row).unwrap_or(f64::NAN))
    }

    fn count(self, name: &str, value: impl Fn(&T) -> Option<u32>) -> Self {
        let values = each(self.rows, value);
        self.column(name, Column::Count(values))
    }

    fn flag(self, name: &str, value: impl Fn(&T) -> Option<bool>) -> Self {
        let values = each(self.rows, value);
        self.column(name, Column::Flag(values))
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
        daily = daily.column("benchmark", Column::Real(closes.clone()));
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
    let verdicts = Rows::of("verdicts", &frames.verdicts).text("name", |name| Some(name));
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
    for i in 0..frames.verdicts.len() {
        rows = rows.flag(&format!("v{i}"), |made| made.verdicts[i]);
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
