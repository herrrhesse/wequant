//! The rows the data lacks anywhere, though the data scope picks the stock and it was listed then: looked for in the
//! whole data when the user asks, asked for stock by stock, and put into a version of their own. No other cell is
//! touched. What BaoStock does not have either is written down (wq_store::AbsentRows), so that no update asks for it.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use serde_json::json;
use wq_source::protocol::PACKAGE_VERSION;
use wq_source::{Config, Query, Table};
use wq_store::date::{parse_iso, timestamp};
use wq_store::{AbsentRows, Store};

use crate::downloads::{Downloads, FACTOR_SECONDS};
use crate::extend;
use crate::merge::{self, Histories, Lacking, Wanted};
use crate::stocks::{Days, Listed, whole};
use crate::update::pace::{Expected, Pace};
use crate::update::{self, COMMIT, MERGE, Result, SECONDS_PER_STOCK, Watch, patiently, usable_overrides};

/// So many stocks' missing days are looked for at a time.
const AT_A_TIME: usize = 500;

/// What a fill did.
#[derive(Debug, Default)]
pub struct Filled {
    /// The version it made; None where no row came.
    pub version: Option<u64>,
    /// The days that came of each stock.
    pub filled: BTreeMap<String, Vec<i32>>,
    /// The stocks that still lack days, for BaoStock has not got them.
    pub absent: Vec<Lacking>,
    /// The stocks that still lack days, for no request about them was answered.
    pub unanswered: Vec<Lacking>,
    /// The requests sent, logins included.
    pub requests: u64,
}

/// A stock and the days it has no row of.
type Gap = (String, Vec<i32>);

/// What a fill would ask for.
#[derive(Debug, Default)]
pub struct Ahead {
    /// The stocks that lack days BaoStock may have, and how many days that is, all of them together.
    pub missing: Vec<Lacking>,
    pub days: usize,
    /// Those that lack days BaoStock did not have when it was last asked for them.
    pub absent: Vec<Lacking>,
    /// The stocks to ask for, of either kind.
    pub stocks: usize,
    pub seconds: f64,
}

/// What a fill of store's data would ask for, by the list of stocks downloaded last; without one, by its own stocks.
pub fn ahead(store: &Store) -> Result<Ahead> {
    let found = match extend::list_kept(store).map(|kept| gaps(store, &kept).map(|gaps| (gaps, kept))) {
        Some(Ok(found)) => found,
        _ => {
            let stored = extend::stored(store)?;
            (gaps(store, &stored)?, stored)
        }
    };
    let ((gaps, basic), noted) = (found, AbsentRows::read(store.root()).unwrap_or_default());
    let listed = Listed::of(&basic);
    let (mut missing, mut absent) = (Vec::new(), Vec::new());
    let stocks = gaps.len();
    for (code, days) in gaps {
        let (gone, open): (Vec<i32>, Vec<i32>) = days.iter().partition(|&&day| AbsentRows::have(&noted, &code, day));
        missing.push((code.clone(), open));
        absent.push((code, gone));
    }
    Ok(Ahead {
        days: missing.iter().map(|(_, days)| days.len()).sum(),
        missing: named(missing, &listed),
        absent: named(absent, &listed),
        stocks,
        seconds: expected(stocks).iter().map(|(_, seconds)| seconds).sum(),
    })
}

/// Fill the gaps of root's data at a time, in seconds since 1970.
pub fn fill(root: &Path, config: Config, now: i64, watch: Arc<dyn Watch>) -> Result<Filled> {
    let store = Store::open(root)?;
    usable_overrides(root)?;
    let mut pace = Pace::new(Arc::clone(&watch));
    pace.at("fill_find", 0.0, json!({}));
    let mut downloads = Downloads::open(root, config, pace, &watch)?;
    let done = run(root, store, now, &mut downloads);
    let requests = downloads.source.requests();
    let filled = Filled { requests, ..done? };
    if filled.version.is_some() {
        let _ = update::check(root, now, &*watch); // the rows are there whatever comes of it
    }
    Ok(filled)
}

fn run(root: &Path, store: Store, now: i64, downloads: &mut Downloads) -> Result<Filled> {
    let basic = downloads.fresh_rows(&Query::stock_basic())?;
    let (missing, listed) = (gaps(&store, &basic)?, Listed::of(&basic));
    if missing.is_empty() {
        return Ok(Filled::default());
    }
    let mut histories = Histories::filling(&store, missing.clone(), (basic.clone(), PACKAGE_VERSION))?;
    let stocks = histories.stocks().to_vec();
    let (answered, factors) = download(downloads, &mut histories, (store.calendar(), &listed))?;
    let is_answered = |gap: &Gap| answered.contains(&gap.0);
    let (mut absent, unanswered): (Vec<Gap>, Vec<Gap>) = missing.into_iter().partition(is_answered);
    let unanswered = named(unanswered, &listed);

    let filled = histories.filled()?;
    let mut version = None;
    if !filled.is_empty() {
        downloads.go_on()?;
        downloads.pace.at("update_merge", 0.0, json!({}));
        let mut plan = histories.finish(&factors)?;
        plan.lacks(&unanswered);
        drop(store);
        let (watch, pace) = (Arc::clone(&downloads.watch), &mut downloads.pace);
        version = Some(update::commit(root, plan, (pace, "update_commit"), &watch)?);
        absent = gaps(&Store::open(root)?, &basic)?;
        absent.retain(is_answered);
    }
    let absent = named(absent, &listed);
    for stock in stocks
        .iter()
        .filter(|stock| absent.iter().any(|a| a.code == stock.code))
    {
        downloads.source.forget(&whole(stock)); // the user's next fill asks again
    }
    note(root, &absent, &unanswered, (now, downloads))?;
    Ok(Filled {
        version,
        filled,
        absent,
        unanswered,
        requests: 0,
    })
}

/// The stages ahead, with so many stocks to ask for.
fn expected(stocks: usize) -> Vec<Expected> {
    let count = stocks as f64;
    let asking = [
        ("fill_stocks", count * SECONDS_PER_STOCK),
        ("fill_factors", count * FACTOR_SECONDS),
    ];
    match stocks {
        0 => Vec::new(),
        _ => asking.into_iter().chain([MERGE, COMMIT]).collect(),
    }
}

/// Each stock with the first and last of its days; not those without one.
fn named(gaps: Vec<Gap>, listed: &Listed<'_>) -> Vec<Lacking> {
    let of = |(code, days): Gap| {
        Some(Lacking {
            name: listed.name(&code),
            first: *days.first()?,
            last: *days.last()?,
            code,
        })
    };
    gaps.into_iter().filter_map(of).collect()
}

/// Feed the histories with what BaoStock has of their stocks: the stocks it answered about, and the factor tables of
/// those it has rows of.
fn download(
    downloads: &mut Downloads,
    histories: &mut Histories<'_>,
    (days, listed): (&[i32], &Listed<'_>),
) -> Result<(HashSet<String>, BTreeMap<String, Table>)> {
    let stocks = histories.stocks().to_vec();
    downloads.pace.plan(&expected(stocks.len()));
    let about = Days {
        stages: ["fill_stocks", "fill_factors"],
        days,
        listed,
        published: true,
    };
    let history = |job: &mut Downloads, stock: &Wanted| job.history(&stock.code, &whole(stock));
    let mut came = downloads.histories(&stocks, &about, history, |_, _| {})?;
    let factors = downloads.factors((&stocks, &mut came), &about, |_| days[days.len() - 1], history)?;
    let mut answered = HashSet::new();
    for (stock, _) in stocks.iter().zip(&came).filter(|(_, came)| came.rows.is_some()) {
        downloads.go_on()?;
        if factors.contains_key(&stock.code) {
            histories.stock(&stock.code, &history(downloads, stock)?)?;
        }
        answered.insert(stock.code.clone());
    }
    Ok((answered, factors))
}

/// The rows a store lacks, stock by stock: of the days since each was owed on which it was listed, but for those on
/// which it was suspended before its first bar. The user's own stocks are as the user gave them.
fn gaps(store: &Store, basic: &Table) -> Result<Vec<Gap>> {
    let (days, listed) = (store.calendar(), Listed::of(basic));
    let mut owed: Vec<(String, i32)> = merge::owed_since(store, basic)?.into_iter().collect();
    owed.sort_unstable();
    let mut issues = store.issues()?;
    issues.retain(|issue| issue.kind == merge::BEFORE_FIRST_BAR);
    let suspended: HashSet<_> = issues
        .iter()
        .map(|issue| (issue.code.as_str(), parse_iso(&issue.date)))
        .collect();
    let mut gaps = Vec::new();
    for owed in owed.chunks(AT_A_TIME) {
        let codes: Vec<&str> = owed.iter().map(|(code, _)| code.as_str()).collect();
        for ((code, since), mut empty) in owed.iter().zip(merge::empty_days(store, &codes)?) {
            let wanted = Wanted {
                code: code.clone(),
                first: *since,
                last: days[days.len() - 1],
            };
            let listed = listed.days(&wanted, days);
            empty.retain(|day| listed.binary_search(day).is_ok() && !suspended.contains(&(code, Some(*day))));
            if !empty.is_empty() {
                gaps.push((code.clone(), empty));
            }
        }
    }
    Ok(gaps)
}

/// Write down what BaoStock does not have, and of the stocks it did not answer about now what it said before.
fn note(
    root: &Path,
    absent: &[Lacking],
    unanswered: &[Lacking],
    (now, downloads): (i64, &mut Downloads),
) -> Result<()> {
    let before = AbsentRows::read(root).unwrap_or_default().into_iter();
    let before = before.filter(|rows| unanswered.iter().any(|stock| stock.code == rows.code));
    let found = absent.iter().map(|stock| AbsentRows {
        code: stock.code.clone(),
        first: stock.first,
        last: stock.last,
    });
    let rows: Vec<AbsentRows> = found.chain(before).collect();
    patiently(&*downloads.watch, || {
        AbsentRows::publish(root, &rows, "baostock", &timestamp(now))
    })
}
