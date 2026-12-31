//! The years before a version's first day (wequant.data.build.backfill), in [`pieces`](crate::pieces) from the newest
//! back.

use std::path::Path;
use std::sync::Arc;

use wq_source::protocol::PACKAGE_VERSION;
use wq_source::{Config, Table};
use wq_store::date::timestamp;
use wq_store::{Store, TradingDays};

use crate::merge::{self, Histories, HistoryInput, MergeError, Stop, Wanted};
use crate::pieces::{Pieces, first_of, years_of};
use crate::update::{Failure, Result, Watch, calendar, patiently};

pub use crate::pieces::{Added, Size, YEARS, ahead};

/// Add the trading days from since to root's first one, for its oldest layer, now being in seconds since 1970. added
/// hears of each piece once it is there: a failure after it leaves it.
pub fn backfill(
    root: &Path,
    config: Config,
    since: i32,
    now: i64,
    watch: Arc<dyn Watch>,
    mut added: impl FnMut(Added),
) -> Result<()> {
    if Store::open(root)?.calendar()[0] <= since {
        return Ok(());
    }
    let mut pieces = Pieces::begin(root, config, now, watch)?;
    let days = days(&mut pieces, since)?;
    if days.is_empty() {
        return Ok(());
    }
    pieces.know_stocks()?;
    let mut left = days.len(); // the days not looked at yet
    while let Some(&last) = days[..left].last() {
        let from = days.partition_point(|&day| day < first_of(last));
        let store = Store::open(root)?;
        let end = days.partition_point(|&day| day < store.calendar()[0]);
        left = from;
        // where BaoStock had no row of any stock, those days belong to the next piece: it reaches up to the version
        let Some(piece) = piece(&mut pieces, store, &days[from..end], from)? else {
            continue;
        };
        added(piece);
        pieces.check();
    }
    Ok(())
}

/// The trading days to add, from since on. The data directory gets the calendar.
fn days(pieces: &mut Pieces, since: i32) -> Result<Vec<i32>> {
    let known = Store::open(pieces.root)?.calendar().to_vec();
    let answer = pieces.downloads.fresh_rows(&calendar::query(since, pieces.now))?;
    let published = calendar::published(&answer)
        .ok_or_else(|| Failure::Rejected("BaoStock 给的交易日历是空的，或者格式不对".into()))?;
    let at = timestamp(pieces.now);
    patiently(&*pieces.downloads.watch, || {
        TradingDays::publish(pieces.root, published.clone(), &known, "baostock", &at)
    })?;
    let wanted = |day: &i32| (since..known[0]).contains(day);
    Ok(published.days.into_iter().filter(wanted).collect())
}

/// The days, every one up to the version's first, as a version of their own; None where no stock has a row on them. So
/// many days are left after them.
fn piece(pieces: &mut Pieces, store: Store, days: &[i32], left: usize) -> Result<Option<Added>> {
    pieces.downloads.pace.about(years_of(days));
    let (input, wanted) = begin(pieces, &store, days, left)?;
    let plan = match pieces.plan((&store, days), &wanted, |_| {
        Ok(Histories::earlier(&store, days, input)?)
    })? {
        Err(MergeError::Stop(Stop::NoBars)) => return Ok(None),
        plan => plan?,
    };
    let (held, stocks) = (store.calendar().len(), store.codes().len());
    drop(store);
    let version = pieces.commit(plan)?;
    let store = Store::open(pieces.root)?;
    let new = &store.calendar()[..store.calendar().len() - held];
    let brought = (new[0], new[new.len() - 1], new.len());
    pieces.added(version, brought, stocks).map(Some)
}

/// What a merge of the days reads besides the stocks' own answers, and the stocks to ask for.
fn begin(pieces: &mut Pieces, store: &Store, days: &[i32], left: usize) -> Result<(HistoryInput, Vec<Wanted>)> {
    let mut size = Size {
        stocks: store.codes().len(),
        new: 0,
        days: days.len(),
        left,
        held: store.calendar().len(),
    };
    pieces.downloads.pace.plan(&size.expected());
    let (input, wanted) = pieces.begun(|pieces| {
        let input = input(pieces, days, store.calendar()[0])?;
        let wanted = Histories::earlier(store, days, input.clone())?.stocks().to_vec();
        Ok((input, wanted))
    })?;
    size.stocks = wanted.len();
    size.new = wanted.iter().filter(|stock| stock.last > days[days.len() - 1]).count();
    pieces.downloads.pace.plan(&size.expected());
    Ok((input, wanted))
}

/// What a merge of the days reads besides the stocks' own answers; until is the version's first day.
fn input(pieces: &mut Pieces, days: &[i32], until: i32) -> Result<HistoryInput> {
    let mut input = HistoryInput {
        client: PACKAGE_VERSION.into(),
        stock_basic: Table::clone(&pieces.basic),
        ..HistoryInput::default()
    };
    // as a build of all the days would: never as of the piece's own last day
    let asked = merge::days_to_ask(None, &[days, &[until]].concat());
    let range = (days[0], days[days.len() - 1]);
    pieces.downloads.indexes(range, (days, &asked), &mut input)?;
    Ok(input)
}
