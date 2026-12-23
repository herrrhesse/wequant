//! data build-estimate (wequant/service/build.py): what a first build of a scope takes in time and on the disk, before
//! anything is downloaded.

use wq_store::date::parse_iso;
use wq_store::fields::FIELDS;
use wq_store::scope::Scope;

use super::scopes::member_floors;
use crate::Context;
use crate::models::{BuildEstimate, BuildEstimateRequest, DataScope, Years};
use crate::operations::Answer;

/// A year's trading days, for an estimate before the calendar is known.
const TRADING_DAYS: i64 = 243;
/// One stock's history over 1, 3 and 5 years, in seconds (measured 2026-11-14 for 3 years).
const SECONDS_PER_HISTORY: [f64; 3] = [2.0, 3.9, 5.8];
/// One stock's whole factor history (measured 2026-11-14).
const SECONDS_PER_FACTOR: f64 = 0.51;
/// The offered indexes' bars and monthly member lists.
const SECONDS_INDEXES: f64 = 180.0;

/// SH/SZ stocks listed in the last 1, 3 and 5 years (stock_basic, 2026-11-14).
const ALL_STOCKS: [i64; 3] = [5_250, 5_330, 5_418];
/// Every SH/SZ stock BaoStock lists, delisted ones included (2026-11-14).
const EVER_LISTED: i64 = 5_566;
/// Stocks that were members at some time in the last 1, 3 and 5 years (monthly lists, 2026-11-14): of CSI 300, of CSI
/// 500, of either.
const CSI300_STOCKS: [i64; 3] = [331, 380, 440];
const CSI500_STOCKS: [i64; 3] = [603, 776, 933];
const BOTH_STOCKS: [i64; 3] = [892, 1_042, 1_176];

/// The first day a backfill reaches back to, without an index whose member lists start later.
const OLDEST: &str = "2000-01-01";
/// A stock's day as BaoStock sends it, compressed: 36 bytes measured (2026-12-11).
const BYTES_PER_REPLY_ROW: i64 = 40;
/// A stock's factor history and the unfilled ends of its two files.
const BYTES_PER_STOCK: i64 = 8_192;
/// What does not grow with the stocks: lists of stocks and members, the indexes' bars, the version's own tables.
const BYTES_FIXED: i64 = 20_000_000;

/// How long a first build of a scope takes and how much of the disk; sends no request.
// TODO: once data_build is ported, already counts the stocks whose downloads the build would use again (those of the
// same first and last day), and requests, seconds and bytes leave them out; it leaves app_only::DIFFERENT_FIELDS.
pub fn data_build_estimate(request: BuildEstimateRequest, context: &Context) -> Answer<BuildEstimate> {
    let BuildEstimateRequest { years, scope } = request;
    let picked = scope_of(&scope);
    let stocks = scope_size(&picked, years);
    let days = years.count() * TRADING_DAYS;
    let seconds = stocks as f64 * of(SECONDS_PER_HISTORY, years) + stocks as f64 * SECONDS_PER_FACTOR + SECONDS_INDEXES;
    Ok(BuildEstimate {
        years: years.count(),
        stocks,
        days,
        requests: 2 * stocks + 2 * 12 * years.count() + 10,
        seconds: seconds.round_ties_even() as i64,
        already: 0,
        member_floors: member_floors(&picked),
        bytes: Some(bytes(stocks, days)),
        history_bytes: Some(history_bytes(&picked, years, &(context.fresh.now)())),
        scope,
    })
}

fn scope_of(scope: &DataScope) -> Scope {
    let indexes: Vec<String> = scope.indexes.iter().map(|index| index.as_str().to_string()).collect();
    let stocks: Vec<String> = scope.stocks.iter().map(|code| code.0.clone()).collect();
    Scope::new(scope.all, &indexes, &stocks).expect("the request's checks are the scope's")
}

/// A measured value over the last 1, 3 or 5 years.
fn of<T: Copy>(measured: [T; 3], years: Years) -> T {
    match years {
        Years::One => measured[0],
        Years::Three => measured[1],
        Years::Five => measured[2],
    }
}

/// The stocks a first build of the last years of a scope fetches, from measured counts and the list.
fn scope_size(scope: &Scope, years: Years) -> i64 {
    match members(scope) {
        _ if scope.all => of(ALL_STOCKS, years),
        found => found.map_or(0, |counts| of(counts, years)) + scope.stocks.len() as i64,
    }
}

/// The member counts of the indexes a scope names; None when it names none.
fn members(scope: &Scope) -> Option<[i64; 3]> {
    match (scope.covers("000300.SH"), scope.covers("000905.SH")) {
        _ if scope.all => None,
        (true, true) => Some(BOTH_STOCKS),
        (true, false) => Some(CSI300_STOCKS),
        (false, true) => Some(CSI500_STOCKS),
        (false, false) => None,
    }
}

/// What so many stocks take over so many trading days: the version's grids, which hold every stock on every day, and
/// the downloads it was made from, which stay.
fn bytes(stocks: i64, days: i64) -> i64 {
    stocks * days * (bytes_per_cell() + BYTES_PER_REPLY_ROW) + stocks * BYTES_PER_STOCK + BYTES_FIXED
}

/// A stock's day in the version's grids.
fn bytes_per_cell() -> i64 {
    let cell: usize = FIELDS.iter().map(|field| field.dtype.size()).sum();
    cell as i64
}

/// The day a backfill reaches back to: the latest first member list of the scope's indexes, else OLDEST.
fn oldest_day(scope: &Scope) -> String {
    let floors = member_floors(scope).into_iter().map(|floor| floor.date.to_string());
    floors.max().unwrap_or_else(|| OLDEST.into())
}

/// What the years before the build's take: their own days, and the build's for the stocks they bring, which get their
/// whole history. Those of a scope of every stock were delisted before the build: BaoStock has no row to send for its
/// days. An index is taken to have gained new members as fast as in the last 5 years.
fn history_bytes(scope: &Scope, years: Years, now: &str) -> i64 {
    let day = |iso: &str| i64::from(parse_iso(iso).expect("a date"));
    let earlier = (day(&now[..10]) - day(&oldest_day(scope)) - years.count() * 365).max(0);
    let stocks = match members(scope) {
        _ if scope.all => EVER_LISTED,
        Some([one, _, five]) => five + (five - one) * earlier / (4 * 365) + scope.stocks.len() as i64,
        None => scope.stocks.len() as i64,
    };
    let new = (stocks - scope_size(scope, years)) * years.count() * TRADING_DAYS;
    let row = if scope.all { 0 } else { BYTES_PER_REPLY_ROW };
    bytes(stocks, earlier * TRADING_DAYS / 365) + new * (bytes_per_cell() + row)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_history_goes_back_to_the_later_first_member_list() {
        let of = |all: bool, indexes: &[&str]| {
            let indexes: Vec<String> = indexes.iter().map(|index| index.to_string()).collect();
            let listed = if all { vec![] } else { vec!["600000.SH".to_string()] };
            oldest_day(&Scope::new(all, &indexes, &listed).unwrap())
        };
        assert_eq!(of(true, &[]), "2000-01-01");
        assert_eq!(of(false, &[]), "2000-01-01");
        assert_eq!(of(false, &["000300.SH"]), "2006-01-04");
        assert_eq!(of(false, &["000905.SH"]), "2007-01-15");
        assert_eq!(of(false, &["000300.SH", "000905.SH"]), "2007-01-15");
    }
}
