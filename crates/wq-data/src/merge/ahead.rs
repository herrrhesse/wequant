//! What an update still has to ask BaoStock for once it has the days' rows, their adjustment events and the member
//! lists (wequant.data.update: _factor_codes and _joining).

use std::collections::{BTreeSet, HashMap};

use wq_source::Table;
use wq_store::Store;
use wq_store::date::parse_iso;

use super::codes::{board, from_baostock};
use super::error::Result;
use super::scope::{Kept, due, owed};
use super::{Day, Members, RawInput, check_fields, days, joining_since, layers_of, lists, member_spans};

/// The requests ahead of an update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ahead {
    /// The stocks whose factor tables the merge reads: those of the version or of the days' rows with an event on the
    /// days, and those with a row that are new to the version; of the stocks the update keeps.
    pub factors: Vec<String>,
    /// How many stocks will lack days before their first bar: their histories come after the update.
    pub joining: usize,
}

/// What the merge of days into store's version asks for beyond raw, whose factors are still empty. Stops where the
/// merge would for the days or a table's fields.
pub fn ahead(store: &Store, raw: &RawInput, days: &[i32]) -> Result<Ahead> {
    check_fields(raw.stock_basic.as_ref(), &raw.index_bars, lists(&raw.members))?;
    let days = days::check(store.calendar(), days)?;
    let last = days[days.len() - 1];
    let Members { spans, before, .. } = member_spans(store, &store.issues()?, raw, (&days, ""))?;
    let kept = Kept::of(store, &spans, last)?;
    let securities: HashMap<&str, Option<i32>> = store
        .securities()?
        .iter()
        .flatten()
        .map(|s| (s.code.as_str(), parse_iso(&s.first_date)))
        .collect();
    let stored = |code: &str| securities.contains_key(code);
    let mut given = codes(raw.histories.values(), 1);
    given.extend(raw.snapshots.values().flat_map(Day::codes).map(str::to_string));
    let events = codes(raw.daily_factors.values(), 0);
    let with_event = events.into_iter().filter(|code| given.contains(code) || stored(code));
    let new = given.iter().filter(|code| !stored(code)).cloned();
    let factors: BTreeSet<String> = with_event.chain(new).filter(|code| kept.has(code)).collect();

    let (none, layers) = (Table::default(), layers_of(store)?);
    let basic = raw.stock_basic.as_ref().unwrap_or(&none);
    let since = joining_since(store.doc()).map_or(before, |since| since.min(before));
    let on = |day| due(&layers, day, basic, &spans);
    let mut first_rows: HashMap<&str, i32> = HashMap::new(); // a scope that is lists alone brings no new stock
    for (&day, rows) in &raw.snapshots {
        for code in rows.codes() {
            first_rows.entry(code).or_insert(day);
        }
    }
    let new = first_rows.into_iter();
    let bars: HashMap<&str, i32> = new
        .chain(securities.iter().filter_map(|(&code, &first)| Some((code, first?))))
        .collect();
    let (calendar, _) = days::merged(store.calendar(), &days);
    Ok(Ahead {
        factors: factors.into_iter().collect(),
        joining: owed(
            (&on(since), &on(last)),
            |code| bars.get(code).copied(),
            &calendar,
            basic,
        )
        .len(),
    })
}

/// The stocks in a column of some tables.
fn codes<'a>(tables: impl Iterator<Item = &'a Table>, column: usize) -> BTreeSet<String> {
    let texts = tables.flat_map(|table| &table.rows).filter_map(|row| row.get(column));
    let codes = texts.filter_map(|text| from_baostock(text));
    codes.filter(|code| board(code).is_some()).collect()
}
