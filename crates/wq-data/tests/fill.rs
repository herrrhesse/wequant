//! Rows the data lacks anywhere, looked for and asked for when the user wants it, against a fake BaoStock server.

mod market;

use std::any::Any;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use market::server::{asked as wanted, *};
use market::*;
use wq_data::Wait;
use wq_data::fill::{Filled, fill};
use wq_data::merge::{Lacking, absent, lacking};
use wq_data::update::{Step, Watch};
use wq_source::Config;
use wq_source::fake::{Action, Fault, Unruly};
use wq_store::AbsentRows;

/// The last day of the data.
const T: usize = 14;

/// The market without some rows of some stocks.
fn without(rows: &[(&str, Vec<usize>)]) -> Market {
    let mut market = monthly();
    for (code, days) in rows {
        let stock = market.stocks.iter_mut().find(|stock| stock.code == *code).unwrap();
        stock.absent.extend(days);
    }
    market
}

fn fill_from(exchange: &Exchange, home: &Home) -> Filled {
    fill(&home.root, exchange.server.config(), exchange.evening(T), quiet()).unwrap()
}

fn codes(stocks: Vec<Lacking>) -> Vec<String> {
    stocks.into_iter().map(|stock| stock.code).collect()
}

/// The stocks whose days were asked for since so many requests.
fn asked(exchange: &Exchange, from: usize) -> Vec<String> {
    let sent = histories(&exchange.server.requests()[from..]);
    sent.into_iter().map(|(code, _)| code).collect()
}

/// 600010.SH lacks its first three days, 600030.SH days 6 and 8, on which it goes ex, and 300010.SZ all of them.
#[test]
fn the_rows_missing_anywhere_come_in_one_version_and_nothing_else_is_asked_for() {
    let right = Exchange::of(monthly());
    let scope = index_and_list();
    let gaps = [
        ("600010.SH", vec![0, 1, 2]),
        ("600030.SH", vec![6, 8]),
        ("300010.SZ", (0..DAYS).collect()),
    ];
    let market = without(&gaps);
    let home = Home::built(&market, &scope, 0..=T);
    let before = home.store().id();
    let done = fill_from(&right, &home);
    assert_eq!((done.version, home.store().id()), (Some(before + 1), before + 1));
    let came = gaps.map(|(code, days)| (code.to_string(), market.dates(&days[..days.len().min(T + 1)])));
    assert_eq!(done.filled, BTreeMap::from(came));
    assert_eq!((done.absent, done.unanswered), (vec![], vec![]));
    assert_eq!(
        asked(&right, 0),
        ["sz.300010", "sh.600010", "sh.600030"].map(String::from)
    );
    assert_eq!(
        done.requests,
        1 + 1 + 3 + 3,
        "a login, the list of stocks, the days and the factors"
    );
    assert_same(&home, &Home::built(&right.market, &scope, 0..=T).holds(), "filled");

    let again = fill_from(&right, &home);
    assert_eq!((again.version, again.filled.len(), again.requests), (None, 0, 2));
}

/// 600030.SH does not come in the build, and it turns out that BaoStock does not have it.
#[test]
fn what_baostock_does_not_have_is_asked_for_again_by_the_user_alone() {
    let right = Exchange::of(monthly());
    let broken = Fault::new(HISTORIES, Action::Close).with_field("sh.600030");
    right.server.fault(broken.times(4));
    let home = Home::empty(&right.market);
    let morning = right.morning(T + 1); // no update follows the build at once
    right.build_at(&home, morning, &wanted(1, &index()), quiet()).unwrap();
    assert_eq!(codes(lacking(&home.store()).unwrap()), ["600030.SH"]);

    let without = Exchange::of(without(&[("600030.SH", (0..DAYS).collect())]));
    let done = fill_from(&without, &home);
    assert_eq!((done.version, codes(done.absent)), (None, vec!["600030.SH".into()]));
    let store = home.store();
    assert_eq!(
        (codes(lacking(&store).unwrap()), codes(absent(&store).unwrap())),
        (vec![], vec!["600030.SH".into()])
    );
    drop(store);
    let from = so_far(&without);
    without.update(&home, T + 1);
    assert_eq!(asked(&without, from), [] as [String; 0], "by an update");
    fill_from(&without, &home);
    assert_eq!(
        asked(&without, from),
        ["sh.600030"; 2],
        "by the user, and once more for sure"
    );

    let done = fill(&home.root, right.server.config(), right.evening(T + 1), quiet()).unwrap();
    assert!(
        done.version.is_some() && done.filled.contains_key("600030.SH"),
        "{done:?}"
    );
    assert_eq!(AbsentRows::read(&home.root).unwrap(), []);
    assert_same(
        &home,
        &Home::built(&right.market, &index(), 0..=T + 1).holds(),
        "once it had it",
    );
}

/// Of two stocks one is not answered: the version with the other one's rows says so, for the updates to ask.
#[test]
fn a_stock_not_answered_about_is_left_to_the_next_update() {
    let right = Exchange::of(monthly());
    let market = without(&[("600010.SH", vec![3]), ("600030.SH", vec![6])]);
    let home = Home::built(&market, &index(), 0..=T);
    let broken = Fault::new(HISTORIES, Action::Close).with_field("sh.600030");
    right.server.fault(broken.times(4));
    let done = fill_from(&right, &home);
    assert_eq!(
        (codes(done.unanswered), done.absent),
        (vec!["600030.SH".into()], vec![])
    );
    assert_eq!(codes(lacking(&home.store()).unwrap()), ["600030.SH"]);
    let done = right.update(&home, T + 1);
    assert_eq!(done.recovered.into_iter().collect::<Vec<_>>(), ["600030.SH"]);
    assert_same(
        &home,
        &Home::built(&right.market, &index(), 0..=T + 1).holds(),
        "after the update",
    );
}

/// The server of the faults' tests, one request in three going wrong. What BaoStock did not answer about comes with the
/// next try, in the end with everything.
#[test]
fn against_a_server_that_goes_wrong_the_same_rows_come() {
    let right = Exchange::of(monthly());
    let scope = index_and_list();
    let market = without(&[
        ("600010.SH", vec![0, 1, 2]),
        ("600030.SH", vec![6, 8]),
        ("300010.SZ", (0..DAYS).collect()),
    ]);
    let home = Home::built(&market, &scope, 0..=T);
    right.server.be_unruly(Unruly { seed: 3, one_in: 3 });
    let config = || Config {
        timeout: Duration::from_millis(300),
        truce: Duration::ZERO, // every login elsewhere is long after the one before
        ..right.server.config()
    };
    let done = (0..20).map(|_| fill(&home.root, config(), right.evening(T), Arc::new(Patient)).unwrap());
    let tries =
        done.take_while(|done| !done.filled.is_empty() || !done.unanswered.is_empty() || !done.absent.is_empty());
    assert!((1..20).contains(&tries.count()));
    assert_same(
        &home,
        &Home::built(&right.market, &scope, 0..=T).holds(),
        "after all the faults",
    );
}

/// Waits as long as it takes, in no time.
struct Patient;

impl Watch for Patient {
    fn report(&self, _: Step) {}

    fn wait(&self, _: Duration) -> bool {
        true
    }

    fn hold(&self, wait: &Wait) -> Option<Duration> {
        Some(wait.time)
    }

    fn commit(&self) -> Option<Box<dyn Any>> {
        Some(Box::new(()))
    }
}
