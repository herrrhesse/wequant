//! Rows that came late. BaoStock has a row of every stock for each trading day, a suspended one's too: where the data
//! has neither a bar nor a suspension, the row was not there yet when the day was asked for, or of no use. Once it is
//! there those cells are filled, and no other one is touched.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::json;
use wq_source::Table;
use wq_store::date::iso;
use wq_store::fields::NA_I32;
use wq_store::version::Reason;
use wq_store::{Security, Store};

use super::codes::is_beijing;
use super::error::Result;
use super::lacking::{Lacking, empty_days};
use super::own::{Seam, own_until};
use super::refill::Refill;
use super::snapshot::Row;
use super::{Plan, history, snapshot};

/// What tradestatus says of a suspended stock.
pub(super) const SUSPENDED: i8 = 0;

/// The days each stock lacks its row of.
pub type Gaps = BTreeMap<String, Vec<i32>>;

/// The cells that lack their row on some days of store's version, one after the other: from the stock's first bar on and
/// before it is delisted. A stock with no row on any of the days nor on the one before them is taken for gone. The
/// user's own days are as the user gave them.
pub fn gaps(store: &Store, days: &[i32]) -> Result<Gaps> {
    let seam = Seam::of(store)?;
    let own = own_until(store.doc()).map_or(0, |until| days.partition_point(|&day| day <= until));
    let days = &days[own..];
    let (close, tradestatus) = (store.field::<i32>("close")?, store.field::<i8>("tradestatus")?);
    let row = |day: &i32| store.calendar().binary_search(day).expect("a day of the version");
    let (Some(first), Some(last)) = (days.first().map(row), days.last().map(row)) else {
        return Ok(Gaps::new());
    };
    let lacks = |row, col| close.get(row, col) == NA_I32 && tradestatus.get(row, col) != SUSPENDED;
    let mut gaps = Gaps::new();
    for (col, security) in store.securities()?.iter().enumerate() {
        let ended = |s: &Security| is_beijing(&s.code) || seam.as_ref().is_some_and(|seam| seam.leaves_out(&s.code));
        let Some(security) = security.as_ref().filter(|s| !ended(s)) else {
            continue;
        };
        if (first.saturating_sub(1)..=last).all(|row| lacks(row, col)) {
            continue;
        }
        let lacking = (first..=last).filter(|&row| lacks(row, col));
        let lacking = lacking.map(|row| store.calendar()[row]);
        let lacking: Vec<i32> = lacking.filter(|&day| is_alive(security, day)).collect();
        if !lacking.is_empty() {
            gaps.insert(security.code.clone(), lacking);
        }
    }
    Ok(gaps)
}

/// The cells without their row on the days of the stocks BaoStock gave no whole answer of, from each one's first bar
/// on.
pub fn gaps_of(store: &Store, stocks: &[Lacking]) -> Result<Gaps> {
    let codes: Vec<&str> = stocks.iter().map(|stock| stock.code.as_str()).collect();
    let empty = empty_days(store, &codes)?;
    let securities = store.securities()?.iter().flatten();
    let first_bars: HashMap<&str, &str> = securities.map(|s| (s.code.as_str(), s.first_date.as_str())).collect();
    let of = |(stock, days): (&Lacking, Option<Vec<i32>>)| {
        let (first_bar, mut days) = (first_bars.get(stock.code.as_str())?, days?);
        days.retain(|day| (stock.first..=stock.last).contains(day) && *first_bar <= iso(*day).as_str());
        (!days.is_empty()).then(|| (stock.code.clone(), days))
    };
    Ok(stocks.iter().zip(empty).filter_map(of).collect())
}

/// Whether the stock had its first bar by the day, and is not delisted by then.
fn is_alive(security: &Security, day: i32) -> bool {
    let day = iso(day);
    security.first_date <= day && security.delist_date.as_ref().is_none_or(|end| day < *end)
}

/// The filling of some gaps under way: feed it what BaoStock says now, then finish it into a plan.
pub struct Late<'a> {
    refill: Refill<'a>,
    gaps: Gaps,
    filled: BTreeMap<i32, Vec<String>>,
}

impl<'a> Late<'a> {
    /// Of store's version, by BaoStock client.
    pub fn begin(store: &'a Store, client: &str, gaps: Gaps) -> Result<Late<'a>> {
        let days: Vec<i32> = gaps.values().flatten().copied().collect();
        Ok(Late {
            refill: Refill::begin(store, client, &days)?,
            gaps,
            filled: BTreeMap::new(),
        })
    }

    /// A stock's rows, of its gaps or of other days too.
    pub fn stock(&mut self, code: &str, rows: &Table) -> Result<()> {
        let days = self.refill.days().to_vec();
        let read = history::read(code, &days, rows, self.refill.source())?;
        for (at, row) in read.days {
            self.fill(days[at], row.as_ref());
        }
        Ok(())
    }

    /// Every stock's rows of a day.
    pub fn day(&mut self, day: i32, rows: &Table) -> Result<()> {
        let read = snapshot::read(day, Some(rows), self.refill.source())?;
        read.rows.iter().for_each(|row| self.fill(day, Some(row)));
        Ok(())
    }

    /// Put a row in its cell where that is a gap. One without a usable bar that says nothing of a suspension fills none.
    fn fill(&mut self, day: i32, row: Option<&Row>) {
        let Some(row) = row.filter(|row| self.gaps.get(&row.code).is_some_and(|days| days.contains(&day))) else {
            return;
        };
        if row.bar.is_some() || row.status.is_some_and(|status| status.tradestatus == SUSPENDED) {
            self.refill.put(day, row);
            self.filled.entry(day).or_default().push(row.code.clone());
        }
    }

    /// The stocks filled so far, by day.
    pub fn filled(&self) -> &BTreeMap<i32, Vec<String>> {
        &self.filled
    }

    /// The plan of the version with the cells filled, which its source names.
    pub fn finish(self) -> Result<Plan> {
        let stocks: BTreeSet<&String> = self.filled.values().flatten().collect();
        let reason = Reason {
            code: "late_rows".into(),
            params: json!({ "count": stocks.len(), "days": self.filled.len() }),
        };
        let filled: BTreeMap<String, &Vec<String>> =
            self.filled.iter().map(|(&day, codes)| (iso(day), codes)).collect();
        let ranges = self.refill.added_to();
        self.refill.plan((reason, json!({ "filled": filled })), Some(&ranges))
    }
}
