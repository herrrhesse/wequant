//! The stocks a version does without some days of, because BaoStock did not give them: its source names them, each
//! version after it too, until an update that asks again gets their days. Its cells say which days are still missing,
//! whichever way the others came.

use std::collections::{BTreeMap, HashMap};

use serde_json::{Value, json};
use wq_store::date::{iso, parse_iso};
use wq_store::fields::NA_I32;
use wq_store::version::VersionDoc;
use wq_store::{AbsentRows, Store};

use super::Plan;
use super::error::Result;
use super::late::SUSPENDED;
use super::scope::Wanted;

const KEY: &str = "lacking";

/// A stock, and the first and the last of its days BaoStock did not give.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lacking {
    pub code: String,
    /// None where BaoStock gave none.
    pub name: Option<String>,
    pub first: i32,
    pub last: i32,
}

/// The stocks a store's version lacks some days of that BaoStock may have, by code.
pub fn lacking(store: &Store) -> Result<Vec<Lacking>> {
    let absent = AbsentRows::read(store.root()).unwrap_or_default(); // without the file they are asked for again
    let mut gaps = gaps_of(store, &named(store.doc()))?;
    gaps.iter_mut()
        .for_each(|(stock, days)| days.retain(|&day| !AbsentRows::have(&absent, &stock.code, day)));
    Ok(gaps.into_iter().filter_map(narrowed).collect())
}

/// The stocks a store's version lacks some days of that BaoStock does not have: the user had it asked for them.
pub fn absent(store: &Store) -> Result<Vec<Lacking>> {
    let rows = AbsentRows::read(store.root()).unwrap_or_default();
    let names = store.securities()?.iter().flatten();
    let names: HashMap<&str, &Option<String>> = names.map(|s| (s.code.as_str(), &s.name)).collect();
    let stocks = rows.into_iter().map(|rows| Lacking {
        name: names.get(rows.code.as_str()).copied().cloned().flatten(),
        code: rows.code,
        first: rows.first,
        last: rows.last,
    });
    let gaps = gaps_of(store, &stocks.collect::<Vec<_>>())?;
    Ok(gaps.into_iter().filter_map(narrowed).collect())
}

/// A stock with the first and last of the days it lacks; None where it lacks none.
fn narrowed((stock, days): (Lacking, Vec<i32>)) -> Option<Lacking> {
    let (first, last) = (*days.first()?, *days.last()?);
    Some(Lacking { first, last, ..stock })
}

/// Of some stocks the days a store's version has no row of, among those each is said to lack.
pub fn gaps_of(store: &Store, stocks: &[Lacking]) -> Result<Vec<(Lacking, Vec<i32>)>> {
    let codes: Vec<&str> = stocks.iter().map(|stock| stock.code.as_str()).collect();
    let empty = empty_days(store, &codes)?;
    let of = |(stock, mut days): (&Lacking, Vec<i32>)| {
        days.retain(|day| (stock.first..=stock.last).contains(day));
        (stock.clone(), days)
    };
    Ok(stocks.iter().zip(empty).map(of).collect())
}

/// The days each stock has no row of, until it is delisted: all of them for one the store does not have.
pub fn empty_days(store: &Store, codes: &[&str]) -> Result<Vec<Vec<i32>>> {
    if codes.is_empty() {
        return Ok(Vec::new());
    }
    let (close, tradestatus) = (store.field::<i32>("close")?, store.field::<i8>("tradestatus")?);
    let columns = store.codes().iter().enumerate();
    let columns: HashMap<&str, usize> = columns.map(|(col, code)| (code.as_str(), col)).collect();
    let securities = store.securities()?;
    let days = |code: &&str| {
        let Some(&col) = columns.get(code) else {
            return store.calendar().to_vec();
        };
        let delisted = securities[col].as_ref().and_then(|stock| stock.delist_date.as_ref());
        let lacks = |row| close.get(row, col) == NA_I32 && tradestatus.get(row, col) != SUSPENDED;
        let days = store.calendar().iter().enumerate();
        let days = days.filter(|&(row, &day)| lacks(row) && delisted.is_none_or(|end| iso(day) < *end));
        days.map(|(_, &day)| day).collect()
    };
    Ok(codes.iter().map(days).collect())
}

/// The days one of a store's stocks has a row of: a bar, or a suspension.
pub fn days_with_rows(store: &Store, code: &str) -> Result<Vec<i32>> {
    let Some(col) = store.codes().iter().position(|c| c == code) else {
        return Ok(Vec::new());
    };
    let (close, tradestatus) = (store.field::<i32>("close")?, store.field::<i8>("tradestatus")?);
    let has = |row| close.get(row, col) != NA_I32 || tradestatus.get(row, col) == SUSPENDED;
    let days = store.calendar().iter().enumerate();
    Ok(days.filter(|&(row, _)| has(row)).map(|(_, &day)| day).collect())
}

/// Those a version names.
fn named(version: &VersionDoc) -> Vec<Lacking> {
    let read = |stock: &Value| {
        let day = |name: &str| parse_iso(stock[name].as_str()?);
        Some(Lacking {
            code: stock["code"].as_str()?.into(),
            name: stock["name"].as_str().map(String::from),
            first: day("first")?,
            last: day("last")?,
        })
    };
    let stocks = version.source.get(KEY).and_then(Value::as_array);
    stocks.into_iter().flatten().filter_map(read).collect()
}

/// Set what a version's source says; nothing where it lacks nothing.
pub(super) fn mark(source: &mut Value, lacking: &[Lacking]) {
    let stocks = lacking.iter().map(
        |stock| json!({"code": stock.code, "name": stock.name, "first": iso(stock.first), "last": iso(stock.last)}),
    );
    match (lacking.is_empty(), source.as_object_mut()) {
        (true, Some(source)) => drop(source.remove(KEY)),
        _ => source[KEY] = stocks.collect(),
    }
}

/// What is lacking once some stocks were asked for: of each the days given did not come, and what was lacking before of
/// others or on other days still is. calendar holds the trading days.
pub fn after(before: Vec<Lacking>, asked: &[(Wanted, Option<String>, Vec<i32>)], calendar: &[i32]) -> Vec<Lacking> {
    let mut stocks: BTreeMap<String, Lacking> = before.into_iter().map(|stock| (stock.code.clone(), stock)).collect();
    for (wanted, name, missing) in asked {
        let old = stocks.remove(&wanted.code);
        let still = |day: &&i32| {
            let was = old.as_ref().is_some_and(|old| (old.first..=old.last).contains(*day));
            was && !(wanted.first..=wanted.last).contains(*day)
        };
        let days: Vec<i32> = calendar.iter().filter(still).chain(missing).copied().collect();
        if let (Some(&first), Some(&last)) = (days.iter().min(), days.iter().max()) {
            let (code, name) = (wanted.code.clone(), name.clone().or_else(|| old.as_ref()?.name.clone()));
            stocks.insert(
                code.clone(),
                Lacking {
                    code,
                    name,
                    first,
                    last,
                },
            );
        }
    }
    stocks.into_values().collect()
}

impl Plan {
    /// The version lacks these stocks' days, and no others.
    pub(crate) fn lacks(&mut self, lacking: &[Lacking]) {
        mark(&mut self.record, lacking);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stock(code: &str, first: i32, last: i32) -> Lacking {
        Lacking {
            code: code.into(),
            name: None,
            first,
            last,
        }
    }

    /// The trading days are the even ones.
    #[test]
    fn a_stock_asked_for_lacks_what_did_not_come_and_what_was_not_asked() {
        let calendar: Vec<i32> = (1..=20).map(|n| n * 2).collect();
        let asked = |code: &str, first, last, missing: &[i32]| {
            let wanted = Wanted {
                code: code.into(),
                first,
                last,
            };
            (wanted, None, missing.to_vec())
        };
        let before = ["a", "b", "c", "d"].map(|code| stock(code, 10, 20)).to_vec();
        let asked = [
            asked("a", 2, 40, &[]),        // all came
            asked("b", 10, 13, &[]),       // the later days were not asked for
            asked("c", 10, 20, &[12, 14]), // some came
            asked("e", 2, 40, &[2]),
        ];
        let expected = [
            stock("b", 14, 20),
            stock("c", 12, 14),
            stock("d", 10, 20),
            stock("e", 2, 2),
        ];
        assert_eq!(after(before, &asked, &calendar), expected);
    }
}
