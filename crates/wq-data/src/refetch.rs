//! One stock of the data asked for again because the user finds it wrong: all of its days and its factors, whatever was
//! downloaded before. BaoStock's answers of now take the place of what the data has, as a version of its own if anything
//! is different; no other stock is touched. What BaoStock no longer gives stays as it is.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use serde_json::json;
use wq_source::protocol::PACKAGE_VERSION;
use wq_source::{Config, Query, Table};
use wq_store::Store;
use wq_store::date::iso;

use crate::downloads::Downloads;
use crate::merge::{self, Changes, Histories, Loss, Wanted};
use crate::stocks::{Came, whole};
use crate::update::pace::Pace;
use crate::update::{self, COMMIT, Failure, MERGE, Result, Watch, source, usable_overrides};

/// The list of stocks, the stock's days and its factors.
const SECONDS: f64 = 5.0;

/// What came of it.
#[derive(Debug, Default)]
pub struct Refetched {
    /// The version it made; None where nothing is different.
    pub version: Option<u64>,
    pub changes: Changes,
    /// The days that BaoStock gives no row of now: they are as they were.
    pub kept: Vec<i32>,
    /// The factors are as they were, for BaoStock's lack an event that the stock's prices show.
    pub factors_kept: bool,
    /// The requests sent, logins included.
    pub requests: u64,
}

/// Ask again for a stock of root's data at a time, in seconds since 1970.
pub fn refetch(root: &Path, code: &str, config: Config, now: i64, watch: Arc<dyn Watch>) -> Result<Refetched> {
    let store = Store::open(root)?;
    usable_overrides(root)?;
    let mut pace = Pace::new(Arc::clone(&watch));
    pace.plan(&[("refetch_stock", SECONDS), MERGE, COMMIT]);
    pace.at("refetch_stock", 0.0, json!({"code": code}));
    let mut downloads = Downloads::open(root, config, pace, &watch)?;
    let done = run(root, store, code, &mut downloads);
    let requests = downloads.source.requests();
    let done = Refetched { requests, ..done? };
    if done.version.is_some() {
        let _ = update::check(root, now, &*watch); // the rows are there whatever comes of it
    }
    Ok(done)
}

fn run(root: &Path, store: Store, code: &str, downloads: &mut Downloads) -> Result<Refetched> {
    let basic = downloads.fresh_rows(&Query::stock_basic())?;
    let had = merge::days_with_rows(&store, code)?;
    let stock = wanted(&store, code, (&basic, &had))?;
    let rows = days(downloads, &stock, &had)?;
    let mut histories = Histories::again(&store, stock.clone(), (basic, PACKAGE_VERSION))?;
    histories.stock(code, &rows)?;
    if histories.is_empty() {
        let problem = format!("BaoStock 这次没有给出 {code} 的行情，数据没有改动，请过一会儿再试一次");
        return Err(Failure::Rejected(problem));
    }
    let kept = histories.kept()?;
    let (factors, factors_kept) = factors(downloads, &histories, (&store, &stock))?;

    downloads.go_on()?;
    downloads.pace.at("update_merge", 0.0, json!({}));
    let plan = histories.finish(&factors)?;
    let mut done = Refetched {
        changes: plan.changes(&store, code)?,
        kept,
        factors_kept,
        ..Refetched::default()
    };
    if !done.changes.is_empty() {
        drop(store);
        let (watch, pace) = (Arc::clone(&downloads.watch), &mut downloads.pace);
        done.version = Some(update::commit(root, plan, (pace, "update_commit"), &watch)?);
    }
    Ok(done)
}

/// The stock and its days: from the day on that the data owes them, or has a row of an earlier one.
fn wanted(store: &Store, code: &str, (basic, had): (&Table, &[i32])) -> Result<Wanted> {
    let (days, owed) = (store.calendar(), merge::owed_since(store, basic)?);
    let first = owed.get(code).into_iter().chain(had.first()).min();
    Ok(Wanted {
        code: code.into(),
        first: first.copied().unwrap_or(days[0]),
        last: days[days.len() - 1],
    })
}

/// The stock's days as BaoStock has them now, asked for once more where some that the data has are missing.
fn days(downloads: &mut Downloads, stock: &Wanted, had: &[i32]) -> Result<Table> {
    let query = whole(stock);
    let mut rows = downloads.fresh(&query)?;
    if !Came::of(&rows, had).missing.is_empty() {
        let fuller = downloads.ask(|source, _| source.if_fuller(&query, rows.len()))?;
        rows = fuller.unwrap_or(rows);
    }
    downloads.checked(&query, merge::check_history(&stock.code, &rows))?;
    Ok(rows)
}

/// The stock's factors, and whether they are the data's own: BaoStock's now lack an event, asked for twice, that the
/// stock's prices show.
fn factors(
    downloads: &mut Downloads,
    histories: &Histories<'_>,
    (store, stock): (&Store, &Wanted),
) -> Result<(BTreeMap<String, Table>, bool)> {
    let query = source::factors(&stock.code, &iso(stock.last));
    let mut ask = || {
        let table = downloads.fresh(&query)?;
        downloads.checked(&query, merge::check_factors(&stock.code, &table))?;
        let loss = histories.loss(&table)?;
        Ok::<_, Failure>((table, loss))
    };
    let (mut table, mut loss) = ask()?;
    if loss != Loss::Nothing {
        (table, loss) = ask()?;
    }
    let codes = [stock.code.clone()];
    match loss {
        Loss::Unexplained => Ok((merge::stored_tables(store, &codes)?, true)),
        _ => Ok((codes.into_iter().map(|code| (code, table.clone())).collect(), false)),
    }
}
