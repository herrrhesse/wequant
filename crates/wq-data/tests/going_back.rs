//! The user goes back to an older version because BaoStock had wrong rows of the days since, and has them right by now,
//! against two fake servers: the data then ends as if only the right rows had ever come, and what is asked for again is
//! what may have been wrong, once.

mod market;

use std::collections::BTreeMap;
use std::time::Duration;

use market::server::*;
use market::*;
use wq_data::update::Failure;
use wq_store::date::now_seconds;
use wq_store::scope::Scope;
use wq_store::{Action, Change, change, read_manifest};

const SNAPSHOTS: &str = "query_daily_history_k_AStock";
/// The last day of the first version, the same in both markets, and the last one the server had wrong.
const BASE: usize = 4;
const WRONG: usize = 13;

/// Wrong on some days after BASE, by WRONG: a stock's row is missing, one more has none, two go ex on other days, a
/// member list is another, and the index has no bar.
fn wrong() -> Market {
    let mut market = market();
    for stock in &mut market.stocks {
        match stock.code {
            "600010.SH" => stock.events = vec![3, 10, 13, 20],
            "600060.SH" => stock.events = vec![2, 8, 18],
            "600040.SH" => stock.absent = vec![7],
            "300010.SZ" => stock.absent = vec![9, 11],
            _ => {}
        }
    }
    let (_, list) = market.lists.iter_mut().find(|(day, _)| *day == 6).unwrap();
    list.push("600060.SH");
    market.unindexed = vec![6];
    market
}

fn servers() -> (Exchange, Exchange) {
    (Exchange::of(wrong()), Exchange::of(market()))
}

fn make(home: &Home, action: Action, version: u64) {
    let seen = read_manifest(&home.root).unwrap().unwrap().state();
    let asked = Change {
        action,
        version,
        seen: &seen,
        dry_run: false,
    };
    change(&home.root, asked, now_seconds()).unwrap();
}

/// Go back to a version; what is asked for next is of a later second, as the times kept are whole ones.
fn go_back(home: &Home, version: u64) {
    make(home, Action::Use, version);
    let at = now_seconds();
    while now_seconds() == at {
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn assert_as_right(home: &Home, right: &Home, how: &str) {
    assert_same(home, &right.holds(), how);
    assert_eq!(home.store().issues().unwrap(), right.store().issues().unwrap(), "{how}");
}

/// How often each day's rows were asked for, of the requests from the n-th on.
fn snapshots(exchange: &Exchange, from: usize) -> BTreeMap<String, usize> {
    let mut asked = BTreeMap::new();
    let of_days = |request: &&wq_source::fake::Received| request.method() == SNAPSHOTS;
    for request in exchange.server.requests()[from..].iter().filter(of_days) {
        *asked.entry(key(request)).or_default() += 1;
    }
    asked
}

#[test]
fn an_update_after_going_back_once_or_twice_takes_nothing_from_before() {
    let (wrong, right) = servers();
    for scope in [index_and_list(), list(), Scope::every_stock()] {
        let straight = Home::built(&right.market, &scope, 0..=BASE);
        right.update(&straight, DAYS - 1);
        for times in 1..=2 {
            let (home, how) = (
                Home::built(&wrong.market, &scope, 0..=BASE),
                format!("{times} of {scope:?}"),
            );
            for time in 0..times {
                wrong.update(&home, WRONG - time);
                go_back(&home, 1);
            }
            right.update(&home, DAYS - 1);
            assert_as_right(&home, &straight, &how);
        }
    }
}

#[test]
fn history_added_after_going_back_leaves_what_came_before_out_as_well() {
    let (wrong, right) = servers();
    let straight = Home::built(&right.market, &index_and_list(), 2..=BASE);
    right.backfill(&straight, BASE);
    right.update(&straight, DAYS - 1);
    let home = Home::built(&wrong.market, &index_and_list(), 2..=BASE);
    wrong.update(&home, WRONG);
    go_back(&home, 1);
    right.backfill(&home, BASE);
    right.update(&home, DAYS - 1);
    assert_as_right(&home, &straight, "");
}

/// The first version is kept as the reliable one while an update and stocks are added.
#[test]
fn stocks_added_after_going_back_are_asked_for_again_each_once() {
    let (wrong, right) = servers();
    let home = Home::built(&wrong.market, &index(), 0..=BASE);
    make(&home, Action::MarkReliable, 1);
    wrong.update(&home, WRONG);
    wrong.extend(&home, &Scope::every_stock(), WRONG);
    go_back(&home, 1);
    right.update(&home, WRONG + 2);
    let from = so_far(&right);
    right.extend(&home, &Scope::every_stock(), WRONG + 2);
    let asked = sent(&right, from);

    let straight = Home::built(&right.market, &index(), 0..=BASE);
    right.update(&straight, WRONG + 2);
    let from = so_far(&right);
    right.extend(&straight, &Scope::every_stock(), WRONG + 2);
    assert_as_right(&home, &straight, "");
    assert_eq!(
        asked.keys().collect::<Vec<_>>(),
        sent(&right, from).keys().collect::<Vec<_>>()
    );
    assert!(asked.values().all(|&times| times == 1), "{asked:?}");
}

/// The wrong list has 600060.SH in the index before 000010.SZ; it comes in later. The version with that stays, as the
/// user takes it for the reliable one, beside those made after going back.
#[test]
fn stocks_that_came_in_another_order_before_going_back_are_no_error() {
    let (wrong, right) = servers();
    let home = Home::built(&wrong.market, &index(), 0..=BASE);
    wrong.update(&home, WRONG);
    make(&home, Action::MarkReliable, 2);
    go_back(&home, 1);
    right.extend(&home, &Scope::every_stock(), BASE);
    right.update(&home, DAYS - 1);
    assert!(read_manifest(&home.root).unwrap().unwrap().kept().contains(&2));

    let straight = Home::built(&right.market, &index(), 0..=BASE);
    right.extend(&straight, &Scope::every_stock(), BASE);
    right.update(&straight, DAYS - 1);
    assert_as_right(&home, &straight, "");
}

#[test]
fn an_update_stopped_after_going_back_goes_on_with_what_it_has_asked_since() {
    let (wrong, right) = servers();
    let home = Home::built(&wrong.market, &index_and_list(), 0..=BASE);
    wrong.update(&home, WRONG);
    go_back(&home, 1);
    let mut stopped = 0;
    for patience in (0..).step_by(9) {
        match right.update_for(&home, DAYS - 1, Listener::stopping(patience)) {
            Err(Failure::Stopped) => stopped += 1,
            done if done.as_ref().unwrap().unfinished.is_some() => stopped += 1,
            _ => break,
        }
    }
    assert!(stopped > 3, "{stopped}");
    let asked = snapshots(&right, 0);
    assert_eq!(
        (asked.len(), asked.values().max()),
        (DAYS - 1 - BASE, Some(&1)),
        "{asked:?}"
    );
}

#[test]
fn going_back_and_undoing_it_keeps_every_answer() {
    let (_, right) = servers();
    let home = Home::built(&right.market, &index_and_list(), 0..=BASE);
    right.update(&home, BASE + 2);
    let stopped = right.update_for(&home, DAYS - 1, Listener::stopping(10));
    assert!(matches!(stopped, Err(Failure::Stopped)), "{stopped:?}");
    let before = snapshots(&right, 0).len();
    assert!((3..DAYS - 1 - BASE).contains(&before), "{before}");
    go_back(&home, 1);
    make(&home, Action::Use, 2);
    right.update(&home, DAYS - 1);
    let asked = snapshots(&right, 0);
    assert_eq!(
        (asked.len(), asked.values().max()),
        (DAYS - 1 - BASE, Some(&1)),
        "{asked:?}"
    );
}
