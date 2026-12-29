//! Rows BaoStock has only after an update asked for their day, against a fake BaoStock server: the next update fills them
//! in, and the data end as one build of all the days makes them.

mod market;

use std::any::Any;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use market::server::*;
use market::*;
use wq_data::merge::{self, Late, gaps};
use wq_data::update::{Failure, Step, Watch, update};
use wq_source::fake::{Action, Fault};
use wq_store::date::iso;
use wq_store::scope::Scope;

const HISTORIES: &str = "query_history_k_data_plus";

/// The market without a stock's rows of some days.
fn without(code: &str, days: &[usize]) -> Market {
    let mut market = monthly();
    let stock = market.stocks.iter_mut().find(|stock| stock.code == code).unwrap();
    stock.absent.extend(days);
    market
}

/// Data of the first five days, then an update to day 9 while the stock's rows of some days are not there.
fn behind<'a>(right: &'a Exchange, scope: &Scope, code: &str, days: &[usize]) -> Home<'a> {
    let home = Home::built(&right.market, scope, 0..5);
    let done = Exchange::of(without(code, days)).update(&home, 9);
    assert_eq!((done.days.len(), done.filled.len()), (5, 0));
    home
}

/// The stocks whose histories were asked for since so many requests.
fn asked(exchange: &Exchange, from: usize) -> Vec<String> {
    let sent = histories(&exchange.server.requests()[from..]);
    sent.into_iter().map(|(code, _)| code).collect()
}

/// 600010.SH goes ex on day 9, the last one; 600020.SH is suspended on day 8; 600030.SH goes ex on day 8, whose preclose
/// BaoStock leaves out, so that it is derived from the bar before.
#[test]
fn rows_that_come_late_are_filled_in_by_the_next_update() {
    let right = Exchange::of(monthly());
    let cases: [(Scope, &str, &[usize], usize); 6] = [
        (index(), "600010.SH", &[9], 11),
        (index(), "600010.SH", &[8, 9], 9), // no new day: they come after the stock's last bar
        (index(), "600020.SH", &[8], 11),
        (index(), "600030.SH", &[7], 11),
        (index(), "600030.SH", &[6, 8], 11),
        (list(), "300010.SZ", &[7], 11),
    ];
    for (scope, code, missing, then) in cases {
        let how = format!("{code} on {missing:?}");
        let whole = Home::built(&right.market, &scope, 0..=then).holds();
        let home = behind(&right, &scope, code, missing);
        let from = so_far(&right);
        let done = right.update(&home, then);
        let filled = missing.iter().map(|&t| (right.market.days[t], vec![code.to_string()]));
        assert_eq!(done.filled, filled.collect::<BTreeMap<_, _>>(), "{how}");
        assert_eq!(done.version, Some(home.store().id()), "{how}");
        assert_eq!(home.store().doc().reason.code, "late_rows", "{how}");
        assert_eq!(
            asked(&right, from).iter().filter(|c| **c == theirs(code)).count(),
            if scope == list() { 2 } else { 1 },
            "{how}"
        );
        assert_same(&home, &whole, &how);
    }
}

/// On these days stocks are suspended, one is delisted and one leaves the index; day 10 is not published.
#[test]
fn data_that_lack_no_row_are_asked_nothing_more_about() {
    let exchange = Exchange::of(monthly());
    let home = Home::built(&exchange.market, &index(), 0..5);
    exchange.update(&home, 9);
    exchange.publish(9);
    let from = so_far(&exchange);
    let done = exchange.update(&home, 11);
    assert_eq!((done.version, done.waiting), (None, Some(exchange.market.days[10])));
    exchange.publish(DAYS - 1);
    assert_eq!(exchange.update(&home, 13).filled, BTreeMap::new());
    assert_eq!(asked(&exchange, from), [] as [String; 0]);
}

/// 600010.SH has no row from day 6 on.
#[test]
fn a_row_that_is_still_not_there_makes_no_version_and_is_given_up_after_five_days() {
    let days: Vec<usize> = (6..DAYS).collect();
    let exchange = Exchange::of(without("600010.SH", &days));
    let home = Home::built(&exchange.market, &index(), 0..6);
    for (t, requests) in [(6, 0), (7, 1), (8, 1), (9, 1), (10, 1), (11, 1), (12, 0), (13, 0)] {
        let from = so_far(&exchange);
        let done = exchange.update(&home, t);
        assert!(done.filled.is_empty() && done.unfilled.is_none(), "{done:?}");
        assert_ne!(home.store().doc().reason.code, "late_rows", "day {t}");
        let of_it = asked(&exchange, from).into_iter().filter(|code| code == "sh.600010");
        assert_eq!(of_it.count(), requests, "day {t}");
    }
}

/// Says to stop once the late rows are looked for.
#[derive(Default)]
struct StopsThere(AtomicBool);

impl Watch for StopsThere {
    fn report(&self, step: Step) {
        self.0.fetch_or(step.stage == "update_late", Ordering::SeqCst);
    }

    fn wait(&self, _: Duration) -> bool {
        !self.0.load(Ordering::SeqCst)
    }

    fn commit(&self) -> Option<Box<dyn Any>> {
        self.wait(Duration::ZERO).then(|| Box::new(()) as Box<dyn Any>)
    }
}

/// The connection breaks at the stock's history, four times: once more than it is tried again. Or the update is stopped.
#[test]
fn an_update_that_cannot_fill_a_row_in_succeeds_and_the_next_one_fills_it() {
    let right = Exchange::of(monthly());
    let whole = Home::built(&right.market, &index(), 0..=11).holds();
    for stopped in [false, true] {
        let home = behind(&right, &index(), "600010.SH", &[8]);
        let done = if stopped {
            let evening = right.evening(11);
            update(
                &home.root,
                right.server.config(),
                evening,
                Arc::new(StopsThere::default()),
            )
            .unwrap()
        } else {
            let broken = Fault::new(HISTORIES, Action::Close).with_field("sh.600010");
            right.server.fault(broken.times(4));
            right.update(&home, 11)
        };
        match done.unfilled {
            Some(Failure::Stopped) => assert!(stopped),
            Some(Failure::Source(_)) => assert!(!stopped),
            other => panic!("{other:?}"),
        }
        assert!(done.unfinished.is_none() && done.rejected.is_none() && done.filled.is_empty());
        assert_eq!((done.days.len(), home.span().1), (2, 11));
        assert_eq!(right.update(&home, 11).filled.len(), 1);
        assert_same(&home, &whole, "two updates");
    }
}

/// BaoStock now gives another close for day 8, which the data have, than it did.
#[test]
fn a_day_s_rows_fill_the_gaps_as_a_stock_s_do_and_change_no_other_cell() {
    let right = Exchange::of(monthly());
    let whole = Home::built(&right.market, &index(), 0..=9).holds();
    let days = right.market.dates(&[5, 6, 7, 8, 9]);
    for by_day in [false, true] {
        let home = behind(&right, &index(), "600010.SH", &[7, 9]);
        let store = home.store();
        let found = gaps(&store, &days).unwrap();
        assert_eq!(
            found,
            BTreeMap::from([("600010.SH".to_string(), vec![days[2], days[4]])])
        );
        let mut late = Late::begin(&store, CLIENT, found).unwrap();
        let mut history = right.market.history("600010.SH", days[2], days[4]);
        let close = HISTORY.iter().position(|field| *field == "close").unwrap();
        history.rows[1][close] = "1.0000".into();
        match by_day {
            true => [7, 9]
                .into_iter()
                .for_each(|t| late.day(right.market.days[t], &right.market.snapshot(t)).unwrap()),
            false => late.stock("600010.SH", &history).unwrap(),
        }
        merge::commit(&home.root, late.finish().unwrap(), None).unwrap();
        assert_same(&home, &whole, &format!("by day: {by_day}"));
        let filled = home.store().doc().source["filled"].clone();
        assert_eq!(filled[iso(days[2])], serde_json::json!(["600010.SH"]));
    }
}
