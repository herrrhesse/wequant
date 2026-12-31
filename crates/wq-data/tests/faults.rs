//! Jobs against a fake BaoStock server that goes wrong: what is put aside, waited for and gone without, and that the
//! data end as they do without any fault.

mod market;

use std::any::Any;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use market::server::*;
use market::*;
use wq_data::Wait;
use wq_data::build::{self, build};
use wq_data::merge::lacking;
use wq_data::update::{Failure, Step, Watch, update};
use wq_source::fake::{Action, Fault, Unruly};
use wq_source::{Config, Trouble};
use wq_store::scope::Scope;

/// The last day of a build.
const T: usize = 14;

/// Writes down each wait, and takes no time over it.
#[derive(Default)]
struct Waits(Mutex<Vec<Wait>>);

impl Watch for Waits {
    fn report(&self, _: Step) {}

    fn wait(&self, _: Duration) -> bool {
        true
    }

    fn hold(&self, wait: &Wait) -> Option<Duration> {
        self.0.lock().unwrap().push(wait.clone());
        Some(wait.time)
    }

    fn commit(&self) -> Option<Box<dyn Any>> {
        Some(Box::new(()))
    }
}

impl Waits {
    /// What was wrong at each, and how many minutes it took.
    fn minutes(&self) -> Vec<(Trouble, u64)> {
        let waits = self.0.lock().unwrap();
        waits
            .iter()
            .map(|wait| (wait.trouble, wait.time.as_secs() / 60))
            .collect()
    }
}

/// A build of the days up to T.
fn build_of(exchange: &Exchange, home: &Home, scope: &Scope, watch: Arc<dyn Watch>) -> Result<build::Outcome, Failure> {
    exchange.build_at(home, exchange.evening(T), &asked(1, scope), watch)
}

/// What the data of a scope up to a day are without any fault.
fn whole(exchange: &Exchange, scope: &Scope, last: usize) -> BTreeMap<String, String> {
    Home::built(&exchange.market, scope, 0..=last).holds()
}

/// The stocks whose days were asked for since so many requests, in that order.
fn stocks_since(exchange: &Exchange, from: usize) -> Vec<String> {
    let sent = histories(&exchange.server.requests()[from..]);
    sent.into_iter().map(|(code, _)| code).collect()
}

fn codes(home: &Home) -> Vec<String> {
    let lacking = lacking(&home.store()).unwrap();
    lacking.into_iter().map(|stock| stock.code).collect()
}

/// One request in three goes wrong: broken off, half answered, not answered, garbled, a system error, the login taken,
/// or an answer that lacks rows. Every day has its update, and the last one two more.
#[test]
fn a_server_that_goes_wrong_all_the_time_gives_the_data_of_one_that_never_does() {
    let (exchange, scope) = (Exchange::of(monthly()), index_and_list());
    exchange.server.be_unruly(Unruly { seed: 10, one_in: 3 });
    let config = || Config {
        timeout: Duration::from_millis(300),
        truce: Duration::ZERO, // every login elsewhere is long after the one before
        ..exchange.server.config()
    };
    let (home, watch) = (Home::empty(&exchange.market), Arc::new(Waits::default()));
    let evening = || exchange.evening(T);
    build(&home.root, config(), &asked(1, &scope), evening, watch.clone(), |_| ()).unwrap();
    let (mut late, mut without) = (0, codes(&home));
    for t in (T + 1..DAYS).chain([DAYS - 1; 2]) {
        let done = update(&home.root, config(), exchange.evening(t), watch.clone()).unwrap();
        assert!(done.unfinished.is_none() && done.rejected.is_none(), "{done:?}");
        late += done.filled.len() + done.recovered.len();
        without.extend(codes(&home));
    }
    assert!(
        !watch.minutes().is_empty() && late > 0 && !without.is_empty(),
        "the seed is no hard one"
    );
    assert_same(&home, &whole(&exchange, &scope, DAYS - 1), "after all the faults");
    assert_eq!((exchange.server.most_open(), codes(&home)), (1, Vec::new()));
}

/// From the n-th request on BaoStock says that this computer is on its blacklist. The next job asks once.
#[test]
fn nothing_more_is_asked_of_a_server_that_blocks_this_computer() {
    for n in [1, 5, 20] {
        let exchange = Exchange::of(monthly());
        let blocked = Action::Error {
            code: "10001011".into(),
            message: "黑名单用户".into(),
        };
        exchange.server.fault(Fault::all_from(n, blocked));
        let home = Home::empty(&exchange.market);
        for sent in [n, n + 1] {
            let watch = Arc::new(Waits::default());
            let ended = build_of(&exchange, &home, &index(), watch.clone());
            let Err(Failure::Source(error)) = &ended else {
                panic!("{ended:?}");
            };
            assert_eq!((error.trouble(), watch.minutes()), (Some(Trouble::Blocked), Vec::new()));
            assert_eq!(so_far(&exchange), sent, "from {n}");
        }
    }
}

/// The third of eight stocks fails twice at first, and is there when it is asked for after the last one.
#[test]
fn a_stock_that_fails_is_put_aside_until_the_others_are_there() {
    let exchange = Exchange::of(monthly());
    let broken = Fault::new(HISTORIES, Action::Close).with_field("sh.600030");
    exchange.server.fault(broken.times(2));
    let (home, watch) = (Home::empty(&exchange.market), Arc::new(Waits::default()));
    build_of(&exchange, &home, &index(), watch.clone()).unwrap();
    let mut asked = stocks_since(&exchange, 0);
    asked.dedup();
    assert_eq!(asked.iter().filter(|code| *code == "sh.600030").count(), 2, "{asked:?}");
    assert_eq!(asked.last().unwrap(), "sh.600030");
    assert_eq!((watch.minutes(), codes(&home)), (Vec::new(), Vec::new()));
    assert_same(&home, &whole(&exchange, &index(), T), "one put aside");
}

/// A stock that never comes is left out of the first version, which names it; the next update brings all of its days.
#[test]
fn a_version_goes_without_one_stock_and_the_next_update_brings_it() {
    let exchange = Exchange::of(monthly());
    let broken = Fault::new(HISTORIES, Action::Close).with_field("sh.600030");
    exchange.server.fault(broken.times(4));
    let home = Home::empty(&exchange.market);
    let morning = exchange.morning(T + 1); // no update follows the build at once
    exchange.build_at(&home, morning, &asked(1, &index()), quiet()).unwrap();
    assert_eq!(codes(&home), ["600030.SH"]);
    let done = exchange.update(&home, T + 1);
    assert_eq!(done.recovered.into_iter().collect::<Vec<_>>(), ["600030.SH"]);
    assert_eq!(codes(&home), [] as [String; 0]);
    assert_same(&home, &whole(&exchange, &index(), T + 1), "once it came");
}

/// Two stocks of eight are more than a version goes without. Started again, the build asks for those two alone.
#[test]
fn a_build_that_lacks_too_many_stocks_ends_and_goes_on_with_them() {
    let exchange = Exchange::of(monthly());
    for code in ["sh.600030", "sh.600040"] {
        let broken = Fault::new(HISTORIES, Action::Close).with_field(code);
        exchange.server.fault(broken.times(4));
    }
    let home = Home::empty(&exchange.market);
    let ended = build_of(&exchange, &home, &index(), quiet());
    let Err(Failure::Missing { stocks, of }) = &ended else {
        panic!("{ended:?}");
    };
    let missing: Vec<&str> = stocks.iter().map(|stock| stock.code.as_str()).collect();
    assert_eq!((missing, *of), (vec!["600030.SH", "600040.SH"], 8));
    let from = so_far(&exchange);
    build_of(&exchange, &home, &index(), quiet()).unwrap();
    assert_eq!(stocks_since(&exchange, from), ["sh.600030", "sh.600040"]);
    assert_same(&home, &whole(&exchange, &index(), T), "gone on with");
}

/// The first stock's history is the twelfth request. The next ten fail, two for each of five stocks. So does that of
/// the first stock, which BaoStock answered before: four times, after a minute and after another two. Then the five are
/// asked for again before the rest, as none of them is to blame.
#[test]
fn five_stocks_failing_in_a_row_are_a_server_that_is_down_and_waited_for() {
    let exchange = Exchange::of(monthly());
    let broken = Fault::new(HISTORIES, Action::Close).times(10 + 6);
    exchange.server.fault(Fault { from: 13, ..broken });
    let (home, watch) = (Home::empty(&exchange.market), Arc::new(Waits::default()));
    build_of(&exchange, &home, &index(), watch.clone()).unwrap();
    let minutes: Vec<u64> = watch.minutes().into_iter().map(|(_, minutes)| minutes).collect();
    assert_eq!(minutes, [1, 2, 5]);
    let mut asked = stocks_since(&exchange, 0);
    asked.dedup();
    let first = ["010", "020", "030", "040", "050", "070"].map(|end| format!("sh.600{end}"));
    let rest = ["sz.000010", "sz.000020"].map(String::from);
    assert_eq!(asked, [&first[..], &first, &rest].concat());
    assert_same(&home, &whole(&exchange, &index(), T), "once it was back");
}

/// Six of the twelve stocks have their row of a day only later: it is taken for not published, and nothing of it kept.
#[test]
fn a_day_of_which_too_few_stocks_are_there_waits_for_the_next_update() {
    let mut half = monthly();
    for stock in half.stocks.iter_mut().filter(|stock| stock.is_listed(T)).take(6) {
        stock.absent.push(T);
    }
    let (half, right) = (Exchange::of(half), Exchange::of(monthly()));
    let home = Home::built(&right.market, &index(), 0..T);
    let done = half.update(&home, T);
    let listed = right.market.snapshot(T).len();
    assert_eq!((done.version, done.waiting), (None, Some(right.market.days[T])));
    assert_eq!(done.partly, Some((listed - 6, listed)));
    let done = right.update(&home, T);
    assert_eq!((done.days.len(), done.waiting, done.partly), (1, None, None));
    assert_same(&home, &whole(&right, &index(), T), "once the day was whole");
}
