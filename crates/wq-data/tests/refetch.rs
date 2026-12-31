//! One stock asked for again by the user, against a fake BaoStock server. The home holds what BaoStock once gave, and
//! the server says something else now.

mod market;

use market::server::*;
use market::*;
use wq_data::merge::Changes;
use wq_data::refetch::{Refetched, refetch};
use wq_data::update::Failure;

/// The last day of the data.
const T: usize = 14;
/// It goes ex on days 3, 9 and 13.
const STOCK: &str = "600010.SH";

/// The market, with something else about the stock.
fn with(change: impl Fn(&mut Stock)) -> Market {
    let mut market = monthly();
    change(market.stocks.iter_mut().find(|stock| stock.code == STOCK).unwrap());
    market
}

fn again(exchange: &Exchange, home: &Home) -> Result<Refetched, Failure> {
    let config = exchange.server.config();
    refetch(&home.root, STOCK, config, exchange.evening(T), quiet())
}

/// Day 5 had another price, and day 6 was a suspension, so that day 7 went on from another close.
#[test]
fn a_stock_that_was_wrong_becomes_what_a_build_of_now_has() {
    let (once, now) = (
        with(|stock| {
            stock.mispriced = vec![5];
            stock.idle.push(6);
        }),
        Exchange::of(monthly()),
    );
    let home = Home::built(&once, &index_and_list(), 0..=T);
    let done = again(&now, &home).unwrap();
    let day = |t: usize| now.market.days[t];
    assert_eq!(done.changes.price, [day(5), day(6), day(7)], "{done:?}");
    assert_eq!(
        (&done.changes.volume[..], &done.changes.status[..]),
        (&[day(5), day(6)][..], &[day(6)][..])
    );
    assert_eq!(
        (done.version, &done.kept[..], done.factors_kept),
        (Some(2), &[][..], false)
    );
    assert_eq!(
        done.requests, 4,
        "a login, the list of stocks, the days and the factors"
    );
    assert_same(
        &home,
        &Home::built(&now.market, &index_and_list(), 0..=T).holds(),
        "refetched",
    );

    let done = again(&now, &home).unwrap();
    assert_eq!((done.version, done.changes), (None, Changes::default()));
    assert_eq!(home.store().id(), 2);
}

/// BaoStock has lost days 4 and 5 meanwhile, and gives day 6 another price.
#[test]
fn days_that_do_not_come_keep_their_rows() {
    let (once, now) = (
        monthly(),
        Exchange::of(with(|stock| {
            stock.absent = vec![4, 5];
            stock.mispriced = vec![6];
        })),
    );
    let home = Home::built(&once, &index(), 0..=T);
    let done = again(&now, &home).unwrap();
    assert_eq!(done.kept, once.dates(&[4, 5]));
    assert_eq!(done.changes.price, once.dates(&[6]));
    assert_same(
        &home,
        &Home::built(&with(|stock| stock.mispriced = vec![6]), &index(), 0..=T).holds(),
        "kept",
    );
}

#[test]
fn an_answer_without_a_row_changes_nothing() {
    let once = monthly();
    let home = Home::built(&once, &index(), 0..=T);
    let now = Exchange::of(with(|stock| stock.absent = (0..DAYS).collect()));
    let refused = again(&now, &home);
    assert!(
        matches!(&refused, Err(Failure::Rejected(problem)) if problem.contains(STOCK)),
        "{refused:?}"
    );
    assert_eq!(home.store().id(), 1);
}

/// The factor table lacks the event of day 9. The prices show it: the factors stay. They show none on day 10, where
/// the data has one: it goes.
#[test]
fn an_event_that_baostock_no_longer_has_stays_only_where_the_prices_show_it() {
    let scope = index();
    let right = monthly();
    let home = Home::built(&right, &scope, 0..=T);
    let done = again(&Exchange::of(with(|stock| stock.unpublished = vec![9])), &home).unwrap();
    assert_eq!((done.version, done.factors_kept), (None, true), "{done:?}");

    let wrong = with(|stock| stock.misdated = vec![10]);
    let home = Home::built(&wrong, &scope, 0..=T);
    let done = again(&Exchange::of(monthly()), &home).unwrap();
    assert_eq!((done.changes.factors, done.factors_kept), (true, false), "{done:?}");
    assert_same(&home, &Home::built(&right, &scope, 0..=T).holds(), "without the event");
}
