//! What the account of a run relied on that its data do not vouch for: fills at the limit of a stock that may be ST,
//! holdings valued long after their last bar, and delistings. What the decisions alone relied on is told elsewhere.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use wq_rules::Board;
use wq_rules::book::RuleBook;
use wq_rules::limits::{down_price, up_price};
use wq_store::Matrix;
use wq_store::date::iso;

use crate::account::{Cleared, Ledger, Market};
use crate::expr::Value;
use crate::panel::{Delisted, Reader};
use crate::warning::Warning;

/// Trading days without a bar after which a holding's value at its last close is told.
pub const STALE_DAYS: usize = 20;

/// The warnings that apply to a run's ledger on its market; st_known says where a stock's ST state is known, preclose is
/// in yuan.
pub fn account_warnings(
    market: &Market<'_>,
    st_known: &Matrix<bool>,
    preclose: &Reader<'_>,
    ledger: &Ledger,
) -> Vec<Warning> {
    let found = [
        st_band_fills(market, st_known, preclose, ledger),
        stale_holdings(market, ledger),
        delisted_holdings(market, ledger),
        delisting_approximate(market, ledger),
    ];
    found.into_iter().flatten().collect()
}

/// Fills at the ST band's limit price of main-board stocks whose ST state is unknown: were they ST, they would not have
/// filled.
fn st_band_fills(
    market: &Market<'_>,
    st_known: &Matrix<bool>,
    preclose: &Reader<'_>,
    ledger: &Ledger,
) -> Option<Warning> {
    let book = RuleBook::packaged();
    let li = |yuan: f64| (yuan * 1000.0).round() as i64;
    let (mut buys, mut sells) = (0, 0);
    for order in ledger.orders.iter().filter(|order| order.shares > 0.0) {
        let (row, col) = (order.row, order.col);
        let (board, before) = (market.boards[col], preclose.get(row, col));
        let limited = board == Board::Main && market.limit_up.get(row, col).is_finite() && before.is_finite();
        if !limited || st_known.get(row, col) {
            continue;
        }
        let day = market.dates[row];
        let (Some(band), Some(lot), Some(price)) = (book.band(board, day), book.lot(board, day), order.price) else {
            continue;
        };
        if band.st_bp >= band.normal_bp {
            continue;
        }
        let sell = order.side == "sell";
        let limit = if sell { down_price } else { up_price };
        if li(price) == limit(li(before), band.st_bp, lot.tick) {
            *(if sell { &mut sells } else { &mut buys }) += 1;
        }
    }
    let text = format!("{buys} buys at the +ST-band price and {sells} sells at the -ST-band price where ST is unknown");
    let params = [("buys", whole(buys)), ("sells", whole(sells))];
    (buys + sells > 0).then(|| warning("st_band_fills", text, params))
}

/// Stocks held at a close more than STALE_DAYS rows after their last bar, and the share of equity in them on the worst
/// day and on the last.
fn stale_holdings(market: &Market<'_>, ledger: &Ledger) -> Option<Warning> {
    let mut last_bar: HashMap<usize, usize> = HashMap::new();
    let mut codes = BTreeSet::new();
    let mut worth: BTreeMap<usize, f64> = BTreeMap::new();
    for held in &ledger.positions {
        let bar = last_bar.entry(held.col).or_insert(held.row); // a holding begins on a day with a bar
        if market.traded.get(held.row, held.col) {
            *bar = held.row;
        }
        if held.row - *bar > STALE_DAYS {
            codes.insert(held.col);
            *worth.entry(held.row).or_default() += held.value;
        }
    }
    let equity: HashMap<usize, f64> = ledger.daily.iter().map(|day| (day.row, day.equity)).collect();
    let shares: Vec<(usize, f64)> = worth
        .into_iter()
        .map(|(row, value)| (row, value / equity[&row]))
        .collect();
    let mut worst = *shares.first()?;
    for &(row, share) in &shares {
        if share > worst.1 {
            worst = (row, share);
        }
    }
    let last = ledger.daily.last()?.row;
    let now = shares
        .last()
        .filter(|(row, _)| *row == last)
        .map_or(0.0, |(_, share)| *share);
    let day = |row: usize| iso(market.dates[row]);
    let text = format!(
        "{} codes were held more than {STALE_DAYS} trading days after their last bar, valued at their last close: at \
         most {} of equity on {}, {} on the last day {}",
        codes.len(),
        percent(worst.1),
        day(worst.0),
        percent(now),
        day(last)
    );
    let params = [
        ("codes", whole(codes.len())),
        ("stale_days", whole(STALE_DAYS)),
        ("share", Value::Float(now)),
        ("day", Value::Str(day(last))),
        ("worst_share", Value::Float(worst.1)),
        ("worst_day", Value::Str(day(worst.0))),
    ];
    Some(warning("stale_holdings", text, params))
}

/// The holdings cleared at their delisting day: what they were worth, and how many were mergers.
fn delisted_holdings(market: &Market<'_>, ledger: &Ledger) -> Option<Warning> {
    let mut before: HashMap<usize, f64> = HashMap::new(); // the equity at the close before each day
    for days in ledger.daily.windows(2) {
        before.insert(days[1].row, days[0].equity);
    }
    let amount: f64 = ledger.delisted.iter().map(|cleared| cleared.value).sum();
    let share = |cleared: &Cleared| cleared.value / before[&cleared.row];
    let largest = ledger.delisted.iter().map(share).fold(0.0, f64::max);
    let codes = stocks(market, ledger, |_| true);
    let mergers = stocks(market, ledger, |left| left.kind == "merger");
    let text = format!(
        "{codes} delisted holdings were cleared at the open of their delisting day, worth {} yuan at their last close, \
         the largest {} of the previous close's equity; {mergers} of them were classified as mergers or privatisations",
        thousands(amount),
        percent(largest)
    );
    let params = [
        ("codes", whole(codes)),
        ("amount", Value::Float(amount)),
        ("max_share", Value::Float(largest)),
        ("mergers", whole(mergers)),
    ];
    (codes > 0).then(|| warning("delisted_holdings", text, params))
}

/// The holdings written down on a day guessed from the stock's last date, and how many of them may only have been
/// suspended.
fn delisting_approximate(market: &Market<'_>, ledger: &Ledger) -> Option<Warning> {
    let guessed = stocks(market, ledger, |left| left.approximate);
    let maybe = stocks(market, ledger, |left| left.approximate && left.kind != "forced");
    let text = format!(
        "delisting days come from securities.last_date, not official dates: {guessed} holdings were written down to \
         zero on the first trading day after it, possibly before their official delisting or while only suspended; \
         {maybe} of them were not evidently forced delistings"
    );
    let params = [("earlier_codes", whole(guessed)), ("maybe_suspended", whole(maybe))];
    (guessed > 0).then(|| warning("delisting_approximate", text, params))
}

/// How many of the stocks cleared at their delisting are such.
fn stocks(market: &Market<'_>, ledger: &Ledger, such: impl Fn(&Delisted) -> bool) -> usize {
    let cleared: BTreeSet<usize> = ledger.delisted.iter().map(|cleared| cleared.col).collect();
    market
        .delistings
        .iter()
        .filter(|left| cleared.contains(&left.col) && such(left))
        .count()
}

fn warning<const N: usize>(code: &'static str, text: String, params: [(&str, Value); N]) -> Warning {
    let params = params
        .into_iter()
        .map(|(name, value)| (name.to_string(), value))
        .collect();
    Warning { code, text, params }
}

fn whole(n: usize) -> Value {
    Value::Int(n as i64)
}

fn percent(share: f64) -> String {
    format!("{:.1}%", share * 100.0)
}

/// Yuan to the fen, the thousands apart: 1,234,567.80.
fn thousands(yuan: f64) -> String {
    let text = format!("{yuan:.2}");
    let (whole, fen) = text.split_once('.').expect("two places");
    let digits = whole.len();
    let mut out = String::new();
    for (k, digit) in whole.chars().enumerate() {
        if k > 0 && (digits - k).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    format!("{out}.{fen}")
}
