//! What a build asked for now would still download: its own choice of days and stocks, looked up in the raw files.

use std::path::Path;

use wq_source::{Query, RawCache};
use wq_store::date::iso;
use wq_store::{TradingDays, Unfinished};

use super::{Asked, plan, unfinished};
use crate::merge::{self, HISTORY_FIELDS, HistoryInput};
use crate::update::source::{self, INDEXES};

/// The stocks of a build that was cut short.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Left {
    /// Those it downloads, the ones that are there included.
    pub stocks: usize,
    /// Those whose days are there.
    pub already: usize,
    /// Those whose factors are still to be asked for.
    pub factors: usize,
    /// The first version is written: only its last step is missing.
    pub written: bool,
}

/// What a build of root asked for at now, in seconds since 1970, finds of the one before; None where that has no stock
/// this one can use. Reads only, and of the stocks' files the first lines alone.
pub fn left(root: &Path, asked: &Asked, now: i64) -> Option<Left> {
    let found = match unfinished(root).ok()?? {
        Unfinished::Written(doc) => {
            let stocks = doc.codes as usize;
            return Some(Left {
                stocks,
                already: stocks,
                factors: 0,
                written: true,
            });
        }
        found => found,
    };
    let (plan, _) = plan::plan(root, Some(found), asked, now);
    let days = plan::days(&plan, TradingDays::read(root).ok()??.after(i32::MIN));
    if days.is_empty() {
        return None;
    }
    let files = RawCache::in_data_dir(root);
    // The lists were all there before the first stock was asked for; one without a row is not kept.
    let input = lists(&files, &days)?;
    let stocks = merge::first_stocks(&plan.scope, &days, &input).ok()?;
    let (first, last) = (iso(plan.first), iso(plan.last));
    let is_there = |code: &&String| files.is_whole(&source::bars(code, &HISTORY_FIELDS, &first, &last));
    let there: Vec<&String> = stocks.iter().filter(is_there).collect();
    let has_factors = |code: &&&String| files.is_whole(&source::factors(code, &last));
    let with_factors = there.iter().filter(has_factors).count();
    (!there.is_empty()).then(|| Left {
        stocks: stocks.len(),
        already: there.len(),
        factors: stocks.len() - with_factors,
        written: false,
    })
}

/// The answers a build picks its stocks by; None without that of all stocks.
fn lists(files: &RawCache, days: &[i32]) -> Option<HistoryInput> {
    let read = |query: Query| files.get(&query).ok().flatten();
    let asked = merge::days_to_ask(None, days);
    let members = INDEXES.map(|(index, list)| {
        let lists = asked.iter().filter_map(|&day| Some((day, read(list(&iso(day)))?)));
        (index.to_string(), lists.collect())
    });
    Some(HistoryInput {
        stock_basic: read(Query::stock_basic())?,
        members: members.into(),
        ..HistoryInput::default()
    })
}
