//! A wider data scope (wequant.data.build.extend): the days a version has of more stocks, in [`pieces`](crate::pieces)
//! from the newest back ([`merge::shares`]), until it has them from its first day on.

use std::collections::HashSet;
use std::iter::repeat_n;
use std::path::Path;
use std::sync::Arc;

use wq_source::protocol::PACKAGE_VERSION;
use wq_source::{Config, Query, RawCache, Table};
use wq_store::Store;
use wq_store::date::iso;
use wq_store::scope::Scope;

use crate::downloads::{FACTOR_SECONDS, MERGE_SECONDS, history_seconds};
use crate::merge::codes::board;
use crate::merge::{self, Histories, MergeError, Share, is_beijing, to_baostock};
use crate::pieces::{Added, Pieces, TRADING_DAYS, first_of, years_of};
use crate::update::pace::Expected;
use crate::update::{Result, Watch};

/// Add the scope's stocks to root's version, back to its first day, now being in seconds since 1970; name is what the
/// user calls the scope. added hears of each piece once it is there: a failure after it leaves it.
pub fn extend(
    root: &Path,
    config: Config,
    (scope, name): (&Scope, &str),
    now: i64,
    watch: Arc<dyn Watch>,
    mut added: impl FnMut(Added),
) -> Result<()> {
    if merge::is_held(&Store::open(root)?, scope)? {
        return Ok(());
    }
    let mut pieces = Pieces::begin(root, config, now, watch)?;
    pieces.know_stocks()?;
    while let Some(piece) = piece(&mut pieces, (scope, name))? {
        added(piece);
        pieces.check();
    }
    Ok(())
}

/// The newest years the version lacks of the scope's stocks, as a version of their own; None once it has them all.
fn piece(pieces: &mut Pieces, (scope, name): (&Scope, &str)) -> Result<Option<Added>> {
    let store = Store::open(pieces.root)?;
    let shares = merge::shares(&store, scope, &pieces.basic, first_of)?;
    let Some(share) = shares.first() else {
        return Ok(None);
    };
    let days = &store.calendar()[share.days.clone()];
    let mut about = years_of(days);
    about["name"] = name.into();
    pieces.downloads.pace.about(about);
    pieces.downloads.pace.plan(&expected(&shares, &store));

    let begin = |pieces: &Pieces| {
        let basic = (Table::clone(&pieces.basic), PACKAGE_VERSION);
        Ok(Histories::widening(&store, (scope, name), days[0], basic)?)
    };
    let wanted = begin(pieces)?.stocks().to_vec();
    let plan = pieces.plan((&store, &[]), &wanted, begin)??;
    let (first, last, stocks) = (days[0], days[days.len() - 1], store.codes().len());
    drop(store);
    let version = pieces.commit(plan)?;
    let brought = Store::open(pieces.root)?.doc().reason.params["days"].as_u64();
    let brought = (first, last, brought.unwrap_or_default() as usize);
    pieces.added(version, brought, stocks).map(Some)
}

/// The stages ahead: those of the first share, and the later ones.
fn expected(shares: &[Share], store: &Store) -> Vec<Expected> {
    let mut stocks = store.codes().len();
    let mut each = shares.iter().map(|share| {
        stocks += share.new;
        stages(share, stocks * store.calendar().len())
    });
    let mut ahead = each.next().map_or(Vec::new(), Vec::from);
    ahead.push(("later", each.flatten().map(|(_, seconds)| seconds).sum()));
    ahead
}

/// The stages of one share, in a version of so many cells.
fn stages(share: &Share, cells: usize) -> [Expected; 4] {
    let asked = share.stocks.len() as f64;
    let years = share.rows as f64 / TRADING_DAYS as f64;
    let stocks = asked * history_seconds(years / asked.max(1.0));
    let merge = cells as f64 * MERGE_SECONDS;
    [
        ("build_stocks", stocks),
        ("build_factors", share.new as f64 * FACTOR_SECONDS),
        ("build_merge", merge),
        ("build_commit", merge),
    ]
}

/// How much work an extension is; without a stock, it only makes the scope wider.
#[derive(Clone, Debug, PartialEq)]
pub struct Work {
    /// The stocks to ask for, and those of them the version has not.
    pub stocks: usize,
    pub new: usize,
    /// How often one of them is asked for, each once a piece, and the days BaoStock then has of them, all together.
    pub histories: usize,
    pub rows: usize,
    pub seconds: f64,
}

/// What adding the scope's stocks to store would take, by the list of stocks downloaded last; without one, by its own
/// stocks and, for every stock, as many others as listed_by says were listed by each day. None once the data's scope
/// has them from its first day on.
pub fn ahead(store: &Store, scope: &Scope, listed_by: impl Fn(i32) -> usize) -> wq_store::Result<Option<Work>> {
    if merge::is_held(store, scope).map_err(unusable)? {
        return Ok(None);
    }
    let shares = |basic: &Table| merge::shares(store, scope, basic, first_of);
    let shares = match list_kept(store).map(|kept| shares(&kept)) {
        Some(Ok(shares)) => shares,
        _ => {
            let mut known = stored(store)?;
            if scope.all {
                known.rows.extend(others(store, &known, listed_by));
            }
            shares(&known).map_err(unusable)?
        }
    };
    Ok(Some(Work {
        stocks: shares
            .iter()
            .flat_map(|share| &share.stocks)
            .collect::<HashSet<_>>()
            .len(),
        new: shares.iter().map(|share| share.new).sum(),
        histories: shares.iter().map(|share| share.stocks.len()).sum(),
        rows: shares.iter().map(|share| share.rows).sum(),
        seconds: expected(&shares, store).iter().map(|(_, seconds)| seconds).sum(),
    }))
}

/// The list of stocks downloaded last, if it is still there.
pub(crate) fn list_kept(store: &Store) -> Option<Table> {
    let kept = RawCache::in_data_dir(store.root()).get(&Query::stock_basic());
    kept.ok().flatten()
}

/// The version's stocks as BaoStock would list them.
pub(crate) fn stored(store: &Store) -> wq_store::Result<Table> {
    let listed = store.securities()?.iter().flatten();
    let rows = listed.filter(|stock| !is_beijing(&stock.code)).map(|stock| {
        let listed = stock.list_date.as_ref().unwrap_or(&stock.first_date).clone();
        let delisted = stock.delist_date.clone().unwrap_or_default();
        let name = stock.name.clone().unwrap_or_default();
        vec![to_baostock(&stock.code), name, listed, delisted, "1".into(), "1".into()]
    });
    Ok(Table {
        fields: merge::names::FIELDS.map(String::from).to_vec(),
        rows: rows.collect(),
    })
}

/// Stocks without a name, listed on the days by which the market had more than those known; one at least, as no one can
/// say without a list that none is lacking.
fn others(store: &Store, known: &Table, listed_by: impl Fn(i32) -> usize) -> Vec<Vec<String>> {
    let mut listed: Vec<&str> = known.rows.iter().map(|row| row[2].as_str()).collect();
    listed.sort_unstable();
    let mut days: Vec<i32> = Vec::new();
    for &day in store.calendar() {
        let there = listed.partition_point(|listed| *listed <= iso(day).as_str()) + days.len();
        days.extend(repeat_n(day, listed_by(day).saturating_sub(there)));
    }
    if days.is_empty() {
        days.extend(store.calendar().last());
    }
    let codes: HashSet<&str> = known.rows.iter().map(|row| row[0].as_str()).collect();
    let free = (600_000..700_000).filter(|n| board(&format!("{n}.SH")).is_some());
    let free = free.map(|n| format!("sh.{n}")).filter(|code| !codes.contains(&**code));
    let row = |(code, day)| vec![code, "".into(), iso(day), "".into(), "1".into(), "1".into()];
    free.zip(days).map(row).collect()
}

fn unusable(error: MergeError) -> wq_store::Error {
    match error {
        MergeError::Store(error) => error,
        MergeError::Stop(stop) => wq_store::Error::Invalid(stop.to_string()),
    }
}
