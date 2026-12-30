use std::cell::Cell;

use wq_store::{Code, Error, PartTable, RecordFile, Result, code_str};

use super::{Decision, Exit, Judged, MarketDay, Name, Sell, Step, Use};
use crate::account::{Cleared, Day, Holding, Ledger, Order, Reason, Status, Treatment};
use crate::strategy::Pick;

/// The tables of an open record. A day is its row in dates, the run's days; a stock its column in codes, those that
/// the record names. A part that is missing, or holds what no record of this format does, is damage.
pub struct Tables<'f> {
    file: &'f RecordFile,
    /// The run's days, the base day first.
    pub dates: Vec<i32>,
    pub codes: Vec<String>,
    texts: Vec<Name>,
}

impl<'f> Tables<'f> {
    pub fn of(file: &'f RecordFile) -> Result<Tables<'f>> {
        let dates = table(file, "daily")?.column("date")?;
        if !dates.is_sorted_by(|a, b| a < b) {
            return Err(file.damaged("its days do not follow each other"));
        }
        let codes: Vec<Code> = table(file, "codes")?.column("code")?;
        Ok(Tables {
            file,
            dates,
            codes: codes.iter().map(|code| code_str(code).to_string()).collect(),
            texts: texts(file)?,
        })
    }

    /// The account's days, holdings, orders and delisted holdings.
    pub fn ledger(&self) -> Result<Ledger> {
        Ok(Ledger {
            daily: self.daily()?,
            positions: self.positions()?,
            orders: self.orders()?,
            delisted: self.delisted()?,
        })
    }

    pub fn daily(&self) -> Result<Vec<Day>> {
        let of = self.columns("daily")?;
        let (equity, cash) = (of.reals("equity")?, of.reals("cash")?);
        let (bought, sold) = (of.reals("bought")?, of.reals("sold")?);
        of.each(|row| {
            Ok(Day {
                row,
                equity: equity(row),
                cash: cash(row),
                bought: bought(row),
                sold: sold(row),
            })
        })
    }

    /// The benchmark's close on each day, NaN where it has none; None for a run without a benchmark.
    pub fn benchmark(&self) -> Result<Option<Vec<f64>>> {
        let daily = self.columns("daily")?;
        let has = daily.table.has("benchmark");
        has.then(|| daily.table.column("benchmark")).transpose()
    }

    pub fn positions(&self) -> Result<Vec<Holding>> {
        let of = self.columns("positions")?;
        let (rows, cols) = (of.rows()?, of.cols()?);
        let (shares, value) = (of.reals("shares")?, of.reals("value")?);
        of.each(|i| {
            Ok(Holding {
                row: rows(i)?,
                col: cols(i)?,
                shares: shares(i),
                value: value(i),
            })
        })
    }

    pub fn orders(&self) -> Result<Vec<Order>> {
        let of = self.columns("orders")?;
        let (rows, cols) = (of.rows()?, of.cols()?);
        let (status, side, reason) = (of.names("status")?, of.names("side")?, of.texts("reason")?);
        let (requested, shares, price) = (of.reals("requested")?, of.reals("shares")?, of.reals("price")?);
        let (value, day_amount) = (of.reals("value")?, of.reals("day_amount")?);
        let (commission, stamp_tax) = (of.reals("commission")?, of.reals("stamp_tax")?);
        let (transfer_fee, slippage) = (of.reals("transfer_fee")?, of.reals("slippage")?);
        of.each(|i| {
            Ok(Order {
                row: rows(i)?,
                col: cols(i)?,
                status: of.known("status", &status(i)?, &Status::ALL, Status::name)?,
                side: of.known("side", &side(i)?, &["buy", "sell"], |side| side)?,
                requested: requested(i),
                shares: shares(i),
                price: real(price(i)),
                value: value(i),
                day_amount: real(day_amount(i)),
                commission: commission(i),
                stamp_tax: stamp_tax(i),
                transfer_fee: transfer_fee(i),
                slippage: slippage(i),
                reason: match &reason(i)? {
                    Some(name) => Some(of.known("reason", name, &Reason::ALL, Reason::name)?),
                    None => None,
                },
            })
        })
    }

    pub fn delisted(&self) -> Result<Vec<Cleared>> {
        let of = self.columns("delisted")?;
        let (rows, cols, treatment) = (of.rows()?, of.cols()?, of.names("treatment")?);
        let (shares, value, cash) = (of.reals("shares")?, of.reals("value")?, of.reals("cash")?);
        let cleared = [Treatment::WriteDown, Treatment::Exit];
        of.each(|i| {
            Ok(Cleared {
                row: rows(i)?,
                col: cols(i)?,
                treatment: of.known("treatment", &treatment(i)?, &cleared, Treatment::name)?,
                shares: shares(i),
                value: value(i),
                cash: cash(i),
            })
        })
    }

    /// Each decision day's targets by rank, then its backups by rank: those of the days and stocks asked for.
    pub fn picks(&self, is_asked: impl Fn(usize, usize) -> bool) -> Result<Vec<Pick>> {
        let of = self.columns("picks")?;
        let (rows, cols, role) = (of.rows()?, of.cols()?, of.names("role")?);
        let (rank, score, capped) = (of.numbers("rank")?, of.reals("score")?, of.truths("capped")?);
        let (weight, raw_weight) = (of.reals("weight")?, of.reals("raw_weight")?);
        of.those(is_asked, |i| {
            Ok(Pick {
                row: rows(i)?,
                col: cols(i)?,
                role: of.known("role", &role(i)?, &["target", "backup"], |role| role)?,
                rank: rank(i)?,
                score: score(i),
                weight: real(weight(i)),
                raw_weight: real(raw_weight(i)),
                capped: capped(i)?,
            })
        })
    }

    pub fn funnel(&self) -> Result<Vec<Step>> {
        let of = self.columns("funnel")?;
        let (rows, step) = (of.rows()?, of.names("step")?);
        let (passed, left) = (of.numbers("passed")?, of.counts("left")?);
        of.each(|i| {
            Ok(Step {
                row: rows(i)?,
                step: step(i)?,
                passed: passed(i)?,
                left: left(i),
            })
        })
    }

    /// What the universe, each pool item and each step said of each of the decisions.
    pub fn verdicts(&self) -> Result<Vec<Judged>> {
        let (of, detail) = (self.columns("verdicts")?, self.columns("detail")?);
        let name = of.names("name")?;
        of.each(|i| {
            let verdict = format!("v{i}");
            let verdict = detail.flags(&verdict)?;
            Ok(Judged {
                name: name(i)?,
                verdicts: detail.each(|k| Ok(verdict(k)))?,
            })
        })
    }

    /// Each decision day's held, targeted and backup stocks: those of the days and stocks asked for.
    pub fn decisions(&self, is_asked: impl Fn(usize, usize) -> bool) -> Result<Vec<Decision>> {
        let of = self.columns("detail")?;
        let (rows, cols, action) = (of.rows()?, of.cols()?, of.names("action")?);
        let (scored, rank, held) = (of.truths("scored")?, of.counts("rank")?, of.truths("held")?);
        let (kind, step) = (of.texts("sell_kind")?, of.texts("sell_step")?);
        let (sell_rank, limit) = (of.counts("sell_rank")?, of.counts("sell_limit")?);
        let sell = |i, kind| -> Result<Sell> {
            Ok(Sell {
                kind,
                step: step(i)?,
                rank: sell_rank(i),
                limit: limit(i),
            })
        };
        of.those(is_asked, |i| {
            Ok(Decision {
                row: rows(i)?,
                col: cols(i)?,
                scored: scored(i)?,
                rank: rank(i),
                held: held(i)?,
                action: action(i)?,
                sell: kind(i)?.map(|kind| sell(i, kind)).transpose()?,
            })
        })
    }

    pub fn anomalies(&self) -> Result<Vec<Use>> {
        let of = self.columns("anomalies")?;
        let (rows, cols, date) = (of.rows()?, of.cols()?, of.dates("anomaly_date")?);
        let (channel, kind) = (of.names("channel")?, of.names("kind")?);
        let (class, level) = (of.names("class")?, of.names("level")?);
        let (root, full_history) = (of.texts("root")?, of.flags("full_history")?);
        let (decision, status) = (of.texts("decision")?, of.texts("order_status")?);
        let (value, share, seq) = (of.reals("value")?, of.reals("share")?, of.numbers("seq")?);
        of.each(|i| {
            Ok(Use {
                row: rows(i)?,
                col: cols(i)?,
                channel: channel(i)?,
                anomaly_date: date(i),
                kind: kind(i)?,
                class: class(i)?,
                level: level(i)?,
                root: root(i)?,
                full_history: full_history(i),
                decision: decision(i)?,
                order_status: status(i)?,
                seq: seq(i)?,
                value: real(value(i)),
                share: real(share(i)),
            })
        })
    }

    /// None for a strategy without a market condition.
    pub fn market(&self) -> Result<Option<Vec<MarketDay>>> {
        if !self.has("market") {
            return Ok(None);
        }
        let of = self.columns("market")?;
        let (rows, holds, reason) = (of.rows()?, of.flags("holds")?, of.texts("reason")?);
        let (looked, action) = (of.truths("looked")?, of.texts("action")?);
        let days = of.each(|i| {
            Ok(MarketDay {
                row: rows(i)?,
                holds: holds(i),
                reason: reason(i)?,
                looked: looked(i)?,
                action: action(i)?,
            })
        });
        days.map(Some)
    }

    fn has(&self, name: &str) -> bool {
        self.file.parts().iter().any(|part| part.name == name)
    }

    /// Those of the days and stocks asked for; None for a strategy that marks nothing to be sold.
    pub fn exits(&self, is_asked: impl Fn(usize, usize) -> bool) -> Result<Option<Vec<Exit>>> {
        if !self.has("exits") {
            return Ok(None);
        }
        let of = self.columns("exits")?;
        let (rows, cols, rule, first) = (of.rows()?, of.cols()?, of.names("rule")?, of.dates("first")?);
        let (value, cost) = (of.reals("value")?, of.reals("cost")?);
        let (close, peak) = (of.reals("close")?, of.reals("peak")?);
        let (days, limit) = (of.counts("days")?, of.counts("limit")?);
        let (name, period) = (of.texts("name")?, of.texts("period")?);
        let exits = of.those(is_asked, |i| {
            Ok(Exit {
                row: rows(i)?,
                col: cols(i)?,
                rule: rule(i)?,
                first: first(i),
                value: real(value(i)),
                cost: cost(i),
                close: real(close(i)),
                peak: peak(i),
                days: days(i),
                limit: limit(i),
                name: name(i)?,
                period: period(i)?,
            })
        });
        exits.map(Some)
    }

    fn columns(&self, name: &str) -> Result<Columns<'_>> {
        let table = table(self.file, name)?;
        Ok(Columns { tables: self, table })
    }
}

fn table<'f>(file: &'f RecordFile, name: &str) -> Result<PartTable<'f>> {
    file.table(name)?
        .ok_or_else(|| file.damaged(format!("it has no table {name}")))
}

/// The texts, each from the end of the one before it.
fn texts(file: &RecordFile) -> Result<Vec<Name>> {
    let ends: Vec<u32> = table(file, "texts")?.column("end")?;
    let utf8 = file
        .part("utf8")?
        .and_then(|bytes| String::from_utf8(bytes.into_owned()).ok());
    let utf8 = utf8.ok_or_else(|| file.damaged("it has no part utf8 of text"))?;
    let starts = [0].into_iter().chain(ends.iter().copied());
    let text = |(from, to): (u32, &u32)| utf8.get(from as usize..*to as usize).map(Name::from);
    let texts = starts.zip(&ends).map(text).collect::<Option<_>>();
    texts.ok_or_else(|| file.damaged("its texts do not end where it says"))
}

fn real(value: f64) -> Option<f64> {
    (!value.is_nan()).then_some(value)
}

/// The columns of a table, each as what it means in a row, which is read when it is asked for.
struct Columns<'t> {
    tables: &'t Tables<'t>,
    table: PartTable<'t>,
}

impl Columns<'_> {
    fn each<T>(&self, row: impl FnMut(usize) -> Result<T>) -> Result<Vec<T>> {
        (0..self.table.rows()).map(row).collect()
    }

    /// Of the rows whose day and stock are asked for.
    fn those<T>(&self, is_asked: impl Fn(usize, usize) -> bool, row: impl Fn(usize) -> Result<T>) -> Result<Vec<T>> {
        let (rows, cols, mut found) = (self.rows()?, self.cols()?, Vec::new());
        for i in 0..self.table.rows() {
            if is_asked(rows(i)?, cols(i)?) {
                found.push(row(i)?);
            }
        }
        Ok(found)
    }

    /// The column date, as rows of the run's days.
    fn rows(&self) -> Result<impl Fn(usize) -> Result<usize> + '_> {
        let (day, dates) = (self.table.values::<i32>("date")?, &self.tables.dates);
        let last = Cell::new(0); // rows of one day follow each other
        Ok(move |i| {
            let day = day(i);
            if dates.get(last.get()) != Some(&day) {
                last.set(dates.binary_search(&day).map_err(|_| self.none("date", &day))?);
            }
            Ok(last.get())
        })
    }

    /// The column code, as columns of the record's codes.
    fn cols(&self) -> Result<impl Fn(usize) -> Result<usize> + '_> {
        let (col, count) = (self.table.values::<i32>("code")?, self.tables.codes.len());
        Ok(move |i| {
            let found = usize::try_from(col(i)).ok().filter(|&col| col < count);
            found.ok_or_else(|| self.none("code", &col(i)))
        })
    }

    fn dates(&self, name: &str) -> Result<impl Fn(usize) -> i32 + '_> {
        self.table.values(name)
    }

    fn reals(&self, name: &str) -> Result<impl Fn(usize) -> f64 + '_> {
        self.table.values(name)
    }

    fn texts<'c>(&'c self, name: &'c str) -> Result<impl Fn(usize) -> Result<Option<Name>> + 'c> {
        let place = self.table.values::<i16>(name)?;
        Ok(move |i| match usize::try_from(place(i)) {
            Err(_) => Ok(None),
            Ok(at) => match self.tables.texts.get(at) {
                Some(text) => Ok(Some(text.clone())),
                None => Err(self.none(name, &at)),
            },
        })
    }

    fn names<'c>(&'c self, name: &'c str) -> Result<impl Fn(usize) -> Result<Name> + 'c> {
        let text = self.texts(name)?;
        Ok(move |i| text(i)?.ok_or_else(|| self.empty(name)))
    }

    fn counts(&self, name: &str) -> Result<impl Fn(usize) -> Option<u32> + '_> {
        let value = self.table.values::<i32>(name)?;
        Ok(move |i| u32::try_from(value(i)).ok())
    }

    fn numbers<'c>(&'c self, name: &'c str) -> Result<impl Fn(usize) -> Result<u32> + 'c> {
        let count = self.counts(name)?;
        Ok(move |i| count(i).ok_or_else(|| self.empty(name)))
    }

    fn flags(&self, name: &str) -> Result<impl Fn(usize) -> Option<bool> + '_> {
        let value = self.table.values::<i8>(name)?;
        Ok(move |i| Some(value(i)).filter(|&value| value >= 0).map(|value| value > 0))
    }

    fn truths<'c>(&'c self, name: &'c str) -> Result<impl Fn(usize) -> Result<bool> + 'c> {
        let flag = self.flags(name)?;
        Ok(move |i| flag(i).ok_or_else(|| self.empty(name)))
    }

    fn empty(&self, name: &str) -> Error {
        self.table.damaged(format!("has a row without {name}"))
    }

    /// Which of known text names.
    fn known<T: Copy>(&self, name: &str, text: &str, known: &[T], of: impl Fn(T) -> &'static str) -> Result<T> {
        let found = known.iter().copied().find(|&one| of(one) == text);
        found.ok_or_else(|| self.none(name, &text))
    }

    fn none(&self, name: &str, value: &impl std::fmt::Display) -> Error {
        self.table
            .damaged(format!("has a {name} {value} that this format does not know"))
    }
}
