//! The factor tables of an update. A stock's table holds its events of all years, so it is asked for once, up to the
//! update's last day, and each version reads the rows up to its own. One kept from an update that stopped serves too,
//! as long as it lacks no event of the days.

use std::collections::BTreeMap;

use serde_json::json;
use wq_source::Table;
use wq_store::Store;
use wq_store::date::{iso, parse_iso};

use super::source::{self, Source};
use super::{Result, Update, part};
use crate::merge::{self, to_baostock};

/// The days a version's factor tables are for.
pub(super) struct Span<'a> {
    /// The last day of the version before it, its own and the update's.
    pub before: i32,
    pub last: i32,
    pub end: i32,
    /// The events of each of its own days.
    pub events: &'a BTreeMap<i32, Table>,
}

impl Update<'_> {
    /// The stocks' factor tables as of the last day of the version that comes after store's. Of a stock without an
    /// answer it is what store has: the merge adds the events of the days.
    pub(super) fn factor_tables(
        &mut self,
        store: &Store,
        stocks: &[String],
        span: &Span,
    ) -> Result<BTreeMap<String, Table>> {
        let (stored, total) = (merge::stored_tables(store, stocks)?, stocks.len());
        let found = self.downloads.each(total, |job, n, done| {
            let progress = json!({"done": done, "total": total});
            job.pace.at("update_factors", part(done, total), progress);
            let code = &stocks[n];
            let known = stored.get(code).map_or(0, Table::len);
            Ok(as_of(whole_table(&mut job.source, (code, known), span)?, span.last))
        })?;
        let known = |(code, table): (&String, Option<Table>)| {
            let table = table.or_else(|| stored.get(code).cloned())?;
            Some((code.clone(), table))
        };
        Ok(stocks.iter().zip(found).filter_map(known).collect())
    }
}

/// A stock's factor table up to the version's last day or a later one. One that lacks events the data has or the days
/// brought is asked for once more. The data has a first row besides the events.
fn whole_table(source: &mut Source, (code, known): (&str, usize), span: &Span) -> Result<Table> {
    let query = source::factors(code, &iso(span.end));
    let is_whole = |table: &Table| has_events(table, code, span.events) && table.len() + 1 >= known;
    if let Some(day) = source.asked_until(&query).filter(|&day| day >= span.before) {
        let table = source.get(source::factors(code, &iso(day)))?;
        if is_whole(&table) {
            return Ok(table);
        }
    }
    let table = source.fresh(query.clone())?;
    if is_whole(&table) {
        return Ok(table);
    }
    Ok(source.if_fuller(&query, table.len())?.unwrap_or(table))
}

/// Whether a stock's table has all of its events of some days.
fn has_events(table: &Table, code: &str, events: &BTreeMap<i32, Table>) -> bool {
    let code = to_baostock(code);
    let rows = events.values().flat_map(|day| &day.rows);
    let mut dates = rows.filter(|row| row.first() == Some(&code)).map(|row| row.get(1));
    dates.all(|date| table.rows.iter().any(|row| row.get(1) == date))
}

/// A factor table without the events after a day.
fn as_of(mut table: Table, last: i32) -> Table {
    let is_later = |row: &Vec<String>| row.get(1).and_then(|day| parse_iso(day)).is_some_and(|day| day > last);
    table.rows.retain(|row| !is_later(row));
    table
}

#[cfg(test)]
mod tests {
    use super::*;

    fn events(of: &[(&str, &str)]) -> Table {
        let row = |(code, date): &(&str, &str)| [code, date, "", "1.0", ""].map(String::from).to_vec();
        Table {
            fields: Vec::new(),
            rows: of.iter().map(row).collect(),
        }
    }

    #[test]
    fn a_table_serves_where_it_has_all_of_the_stock_s_events_of_the_days() {
        let days = [
            events(&[("sh.600000", "2026-01-05"), ("sh.600001", "2026-01-05")]),
            events(&[("sh.600000", "2026-01-06")]),
        ];
        let days: BTreeMap<i32, Table> = (0..).zip(days).collect();
        let serves = |code: &str, of: &[(&str, &str)]| has_events(&events(of), code, &days);
        let (first, second) = (("sh.600000", "2026-01-05"), ("sh.600000", "2026-01-06"));
        assert!(serves("600000.SH", &[first, second]) && serves("600002.SH", &[]));
        assert!(!serves("600000.SH", &[first]) && !serves("600000.SH", &[second]));
    }

    #[test]
    fn a_table_as_of_a_day_has_the_events_up_to_it() {
        let of = |days: &[&str]| events(&days.iter().map(|day| ("sh.600000", *day)).collect::<Vec<_>>());
        let day = parse_iso("2026-01-06").unwrap();
        let all = of(&["2026-01-05", "2026-01-06", "2026-01-07", "no day"]);
        assert_eq!(as_of(all, day), of(&["2026-01-05", "2026-01-06", "no day"]));
    }
}
