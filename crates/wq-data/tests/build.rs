//! The first build against a fake BaoStock server: whatever happens to it on the way, the data ends as a build of all
//! the days makes it, and no stock is asked for twice.

mod market;

use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use market::server::{Exchange, Listener, asked};
use market::*;
use serde_json::Value;
use wq_data::build::{Before, Left, Restarted, left, unfinished};
use wq_data::merge::{MergeError, Stop};
use wq_data::update::{Failure, Step, Watch};
use wq_source::fake::{Action, Fault};
use wq_store::date::iso;
use wq_store::{BUILD, BuildPlan, TRADING_DAYS, Unfinished, read_check, read_manifest, read_version};

const HISTORIES: &str = "query_history_k_data_plus";
const FACTOR_TABLES: &str = "query_adjust_factor";
/// The day in whose morning most builds are asked for: their last day is the one before.
const T: usize = 20;

/// The data files, which carry their contents' digest in their names, and what the version says but the time it was
/// made at.
fn data(root: &Path) -> (BTreeSet<String>, Value) {
    let mut names = BTreeSet::new();
    let mut folders: Vec<_> = ["axis", "grid", "meta", "issues"].map(|name| root.join(name)).into();
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            match path.is_dir() {
                true => folders.push(path),
                false => drop(names.insert(path.strip_prefix(root).unwrap().display().to_string())),
            }
        }
    }
    let mut version = serde_json::to_value(read_version(root, 1).unwrap()).unwrap();
    version["created_at"].take();
    (names, version)
}

/// How often each stock's days and its factors were asked for, of the requests from the n-th on.
fn stocks_asked(exchange: &Exchange, from: usize) -> BTreeMap<String, usize> {
    let mut asked = BTreeMap::new();
    for request in &exchange.server.requests()[from..] {
        if let HISTORIES | FACTOR_TABLES = request.method() {
            let stocks = |field: &&String| field.starts_with("sh.6") || field.starts_with("sz.");
            for code in request.fields.iter().filter(stocks) {
                *asked.entry(format!("{} {code}", request.method())).or_default() += 1;
            }
        }
    }
    asked
}

fn sent(exchange: &Exchange) -> usize {
    exchange.server.requests().len()
}

#[test]
fn a_build_stopped_anywhere_and_gone_on_with_is_one_never_stopped() {
    let exchange = Exchange::of(monthly());
    let build = |home: &Home, watch| exchange.build_for(home, T, &index_and_list(), watch);
    let straight = Home::empty(&exchange.market);
    build(&straight, Arc::<Listener>::default()).unwrap();
    assert_same(
        &straight,
        &Home::built(&exchange.market, &index_and_list(), 0..T).holds(),
        "never stopped",
    );
    assert!(
        read_check(&straight.root, 1).unwrap().is_some(),
        "checked, though no day is added"
    );
    let whole = data(&straight.root);
    let every: Vec<String> = stocks_asked(&exchange, 0)
        .into_keys()
        .filter(|key| key.starts_with(HISTORIES))
        .collect();
    let mut counted = 0;
    for patience in 0.. {
        let (home, from) = (Home::empty(&exchange.market), sent(&exchange));
        let how = format!("stopped at question {patience}");
        match build(&home, Listener::stopping(patience)) {
            Err(Failure::Stopped) => {}
            Err(failure) => panic!("{how}: {failure:?}"),
            Ok(_) => {
                assert!(patience > 60, "{how}");
                break;
            }
        }
        assert!(read_manifest(&home.root).unwrap().is_none(), "{how}");
        assert!(matches!(unfinished(&home.root), Ok(Some(_))) || patience == 0, "{how}");
        let (left, then) = (
            left(&home.root, &asked(1, &index_and_list()), exchange.morning(T)),
            sent(&exchange),
        );
        build(&home, Arc::<Listener>::default()).unwrap();
        let asked = stocks_asked(&exchange, then);
        let of = |method: &str| asked.keys().filter(|key| key.starts_with(method)).count();
        match left {
            None => assert_eq!(of(HISTORIES), every.len(), "{how}"),
            Some(left) => {
                assert_eq!((left.stocks, left.written), (every.len(), false), "{how}");
                assert_eq!(
                    (left.stocks - left.already, left.factors),
                    (of(HISTORIES), of(FACTOR_TABLES)),
                    "{how}"
                );
                counted += 1;
            }
        }
        assert_eq!(data(&home.root), whole, "{how}");
        assert!(!home.root.join(BUILD).exists(), "{how}");
        let twice: Vec<_> = stocks_asked(&exchange, from)
            .into_iter()
            .filter(|(_, n)| *n > 1)
            .collect();
        assert!(twice.is_empty(), "{how}: {twice:?}");
    }
    assert!(counted > every.len(), "counted {counted} times");
}

/// A full disk or a failing one.
#[test]
fn a_history_cut_short_on_the_disk_is_not_there_and_is_asked_for_again() {
    let exchange = Exchange::of(monthly());
    let home = Home::empty(&exchange.market);
    exchange
        .build_for(&home, T, &index(), Listener::stopping(60))
        .unwrap_err();
    let code = stocks_asked(&exchange, 0)
        .into_keys()
        .find(|key| key.starts_with(HISTORIES))
        .unwrap();
    let folder = home
        .root
        .join("raw/baostock/history")
        .join(code.split_once(' ').unwrap().1);
    let file = fs::read_dir(folder).unwrap().next().unwrap().unwrap().path();
    let bytes = fs::read(&file).unwrap();
    fs::write(&file, &bytes[..bytes.len() - 1]).unwrap();
    let from = sent(&exchange);
    exchange
        .build_for(&home, T, &index(), Arc::<Listener>::default())
        .unwrap();
    assert_eq!(stocks_asked(&exchange, from).get(&code), Some(&1), "{code}");
}

/// The days closed since are added as an update adds them.
#[test]
fn a_build_gone_on_with_on_later_days_asks_for_no_stock_it_has() {
    let exchange = Exchange::of(monthly());
    let whole = Home::built(&exchange.market, &index_and_list(), 0..DAYS).holds();
    for patience in [45, 60] {
        let (home, from) = (Home::empty(&exchange.market), sent(&exchange));
        let stopped = exchange.build_for(&home, T, &index_and_list(), Listener::stopping(patience));
        assert!(matches!(stopped, Err(Failure::Stopped)), "{patience}: {stopped:?}");
        let had: BTreeSet<String> = stocks_asked(&exchange, from).into_keys().collect();
        assert!(had.len() > 1, "{patience}: {had:?}");
        let then = sent(&exchange);
        let evening = exchange.evening(DAYS - 1);
        let done = exchange.build_at(&home, evening, &asked(1, &index_and_list()), Arc::<Listener>::default());
        let since = done.unwrap().since.unwrap().unwrap();
        assert_eq!(since.days, exchange.market.days[T..], "{patience}");
        let again = stocks_asked(&exchange, then);
        let days = |key: &&String| had.contains(*key) && key.starts_with(HISTORIES);
        assert_eq!(again.keys().find(days), None, "{patience}");
        assert_same(&home, &whole, &format!("{patience}"));
    }
}

/// Publishes a day once it was asked so often whether to go on.
struct Late {
    after: usize,
    asked: AtomicUsize,
    published: Arc<AtomicUsize>,
}

impl Watch for Late {
    fn report(&self, _: Step) {}

    fn wait(&self, time: Duration) -> bool {
        if time.is_zero() && self.asked.fetch_add(1, Ordering::SeqCst) == self.after {
            self.published.store(DAYS - 1, Ordering::SeqCst);
        }
        true
    }

    fn commit(&self) -> Option<Box<dyn Any>> {
        Some(Box::new(()))
    }
}

/// BaoStock is late with the build's last day: whenever it comes, either every stock has its row or none.
#[test]
fn a_last_day_published_while_the_stocks_are_downloaded_is_missing_of_none() {
    let exchange = Exchange::of(monthly());
    let whole = Home::built(&exchange.market, &index_and_list(), 0..T).holds();
    let mut ends = BTreeSet::new();
    for after in (0..90).step_by(3) {
        exchange.publish(T - 2);
        let home = Home::empty(&exchange.market);
        let watch = Arc::new(Late {
            after,
            asked: AtomicUsize::new(0),
            published: Arc::clone(&exchange.published),
        });
        let done = exchange.build_for(&home, T, &index_and_list(), watch).unwrap();
        ends.insert(read_version(&home.root, done.version.unwrap()).unwrap().calendar.last);
        exchange.publish(DAYS - 1);
        let now = exchange.morning(T);
        wq_data::update::update(&home.root, exchange.server.config(), now, Arc::<Listener>::default()).unwrap();
        assert_same(&home, &whole, &format!("published at question {after}"));
    }
    let day = |t: usize| Some(iso(exchange.market.days[t]));
    assert_eq!(ends, BTreeSet::from([day(T - 2), day(T - 1)]));
}

/// The stocks downloaded before the pause lack the day that was published during it, those after it would not.
#[test]
fn a_build_that_took_an_earlier_last_day_goes_on_with_that_one() {
    let exchange = Exchange::of(monthly());
    exchange.publish(T - 2);
    let home = Home::empty(&exchange.market);
    let stopped = exchange.build_for(&home, T, &index_and_list(), Listener::stopping(15));
    assert!(matches!(stopped, Err(Failure::Stopped)), "{stopped:?}");
    let histories = |from| {
        let asked = stocks_asked(&exchange, from).into_keys();
        asked.filter(|key| key.starts_with(HISTORIES)).collect::<BTreeSet<_>>()
    };
    let had = histories(0);
    exchange.publish(DAYS - 1);
    let then = sent(&exchange);
    let done = exchange.build_for(&home, T, &index_and_list(), Arc::<Listener>::default());
    assert_eq!(
        done.unwrap().since.unwrap().unwrap().days,
        [exchange.market.days[T - 1]]
    );
    let rest = histories(then);
    assert!(had.len() > 1 && rest.len() > 1, "{had:?}, then {rest:?}");
    assert!(had.is_disjoint(&rest), "{had:?}, then {rest:?}");
    let whole = Home::built(&exchange.market, &index_and_list(), 0..T).holds();
    assert_same(&home, &whole, "published during the pause");
}

#[test]
fn a_build_asked_for_again_with_another_scope_keeps_its_days_and_downloads() {
    let exchange = Exchange::of(monthly());
    let (home, from) = (Home::empty(&exchange.market), sent(&exchange));
    let stopped = exchange.build_for(&home, T, &index(), Listener::stopping(60));
    assert!(matches!(stopped, Err(Failure::Stopped)), "{stopped:?}");
    let had = stocks_asked(&exchange, from);
    let had = had.keys().filter(|key| key.starts_with(HISTORIES)).count();
    assert!(had > 1);
    let of = |years| left(&home.root, &asked(years, &index_and_list()), exchange.morning(T + 1));
    let (found, then) = (of(1).unwrap(), sent(&exchange));
    assert_eq!((found.already, of(3)), (had, None), "other years are other days");
    let done = exchange.build_for(&home, T + 1, &index_and_list(), Arc::<Listener>::default());
    let more = stocks_asked(&exchange, then);
    let more = more.keys().filter(|key| key.starts_with(HISTORIES)).count();
    assert_eq!(found.stocks, had + more);
    assert_eq!(done.unwrap().since.unwrap().unwrap().days, [exchange.market.days[T]]);
    let twice = stocks_asked(&exchange, from)
        .into_iter()
        .find(|(key, n)| *n > 1 && key.starts_with(HISTORIES));
    assert_eq!(twice, None);
    let whole = Home::built(&exchange.market, &index_and_list(), 0..T + 1).holds();
    assert_same(&home, &whole, "more stocks");
}

/// The process ended before manifest.json was there. What is asked for now is not what the version was made for: it
/// stays as it is, and no stock is asked for.
#[test]
fn a_version_that_only_lacks_the_manifest_is_completed_as_it_was_asked_for() {
    let exchange = Exchange::of(monthly());
    let whole = Home::built(&exchange.market, &index(), 0..T + 1).holds();
    for with_plan in [true, false] {
        let home = Home::empty(&exchange.market);
        let stopped = exchange.build_for(&home, T, &index(), Listener::stopping(20));
        assert!(matches!(stopped, Err(Failure::Stopped)), "{stopped:?}");
        let plan = fs::read(home.root.join(BUILD)).unwrap();
        exchange
            .build_for(&home, T, &index(), Arc::<Listener>::default())
            .unwrap();
        let before = data(&home.root);
        fs::remove_file(home.root.join("manifest.json")).unwrap();
        if with_plan {
            fs::write(home.root.join(BUILD), plan).unwrap();
        }

        let from = sent(&exchange);
        let (evening, other) = (exchange.evening(T), asked(3, &list()));
        let stocks = read_version(&home.root, 1).unwrap().codes as usize;
        let written = Left {
            stocks,
            already: stocks,
            factors: 0,
            written: true,
        };
        assert_eq!(left(&home.root, &other, evening), Some(written));
        let done = exchange
            .build_at(&home, evening, &other, Arc::<Listener>::default())
            .unwrap();
        let was = Before {
            years: Some(1),
            scope: Some(index()),
            pool_name: None,
        };
        assert_eq!((done.completed, done.version), (Some(was), Some(1)));
        assert_eq!(done.since.unwrap().unwrap().days, [exchange.market.days[T]]);
        assert_eq!(data(&home.root).1, before.1);
        let histories = |key: &&String| key.starts_with(HISTORIES);
        assert_eq!(stocks_asked(&exchange, from).keys().find(histories), None);
        assert_same(&home, &whole, "completed");
    }
}

/// One of its files is not what the version says: it is made anew from the downloads, or, where nothing says what the
/// build was asked for, left as it is.
#[test]
fn a_damaged_version_without_a_manifest_is_built_again_if_its_plan_is_there() {
    let exchange = Exchange::of(monthly());
    let home = Home::empty(&exchange.market);
    let build = |watch: Arc<Listener>| exchange.build_for(&home, T, &index(), watch);
    build(Listener::stopping(20)).unwrap_err();
    let plan = fs::read(home.root.join(BUILD)).unwrap();
    build(Arc::default()).unwrap();
    let whole = data(&home.root);
    let calendar = &read_version(&home.root, 1).unwrap().files["axis/calendar"].path;
    let mut bytes = fs::read(home.root.join(calendar)).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(home.root.join(calendar), bytes).unwrap();
    fs::remove_file(home.root.join("manifest.json")).unwrap();

    let refused = build(Arc::default());
    assert!(matches!(refused, Err(Failure::Merge(_))), "{refused:?}");
    assert_eq!(data(&home.root), whole);
    fs::write(home.root.join(BUILD), plan).unwrap();
    let done = build(Arc::default()).unwrap();
    assert_eq!(done.completed, None);
    assert_eq!(data(&home.root), whole);
    assert!(wq_store::validate(&home.root).ok());
}

#[test]
fn a_plan_that_is_gone_or_damaged_begins_with_today_and_a_newer_one_is_left_alone() {
    let exchange = Exchange::of(monthly());
    let build = |home: &Home, t| exchange.build_for(home, t, &list(), Arc::<Listener>::default());
    for text in [None, Some("{")] {
        let home = Home::empty(&exchange.market);
        exchange
            .build_for(&home, T, &list(), Listener::stopping(45))
            .unwrap_err();
        match text {
            None => fs::remove_file(home.root.join(BUILD)).unwrap(),
            Some(text) => fs::write(home.root.join(BUILD), text).unwrap(),
        }
        assert_eq!(unfinished(&home.root).unwrap(), Some(Unfinished::Downloading(None)));
        assert_eq!(left(&home.root, &asked(1, &list()), exchange.morning(T + 1)), None);
        assert_eq!(build(&home, T + 1).unwrap().restarted, Some(Restarted::Lost));
        assert_eq!(home.span(), (0, T), "yesterday is the last day");
    }
    let home = Home::empty(&exchange.market);
    fs::write(home.root.join(BUILD), r#"{"format": 2}"#).unwrap();
    let from = sent(&exchange);
    let refused = build(&home, T);
    let Err(Failure::Merge(MergeError::Stop(Stop::OtherFormat { .. }))) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(sent(&exchange), from);
    assert_eq!(fs::read(home.root.join(BUILD)).unwrap(), br#"{"format": 2}"#);
    assert_eq!(fs::read_dir(&home.root).unwrap().count(), 1);
}

/// Each query is tried four times, then again after a wait, five times: the sixth failure in a row ends the build, and
/// an answer in between begins the count anew.
#[test]
fn a_build_waits_for_baostock_as_long_as_it_gets_on() {
    let exchange = Exchange::of(monthly());
    let broken = |code: &str, waits: usize| {
        let fault = Fault::new(HISTORIES, Action::Close).with_field(&theirs(code));
        exchange.server.fault(fault.times(4 * waits));
    };
    let waits = |listener: &Listener| {
        let steps = listener.steps.lock().unwrap();
        let waits = steps.iter().filter(|step| step.stage == "build_reconnect");
        waits
            .map(|step| step.params["attempt"].as_u64().unwrap())
            .collect::<Vec<_>>()
    };
    let home = Home::empty(&exchange.market);
    broken("300010.SZ", 5);
    broken("300020.SZ", 6);
    let listener = Arc::new(Listener::default());
    let failed = exchange.build_for(&home, T, &list(), Arc::<Listener>::clone(&listener));
    assert!(matches!(failed, Err(Failure::Source(_))), "{failed:?}");
    assert_eq!(waits(&listener), [1, 2, 3, 4, 5, 1, 2, 3, 4, 5]);
    exchange
        .build_for(&home, T, &list(), Arc::<Listener>::default())
        .unwrap();

    let nobody = Home::empty(&exchange.market);
    exchange.server.fault(Fault::new("login", Action::Close).times(4 * 6));
    let listener = Arc::new(Listener::default());
    let failed = exchange.build_for(&nobody, T, &list(), Arc::<Listener>::clone(&listener));
    assert!(matches!(failed, Err(Failure::Source(_))), "{failed:?}");
    assert_eq!(waits(&listener), [1, 2, 3, 4, 5]);
}

/// Does not wait a minute.
struct Impatient;

impl Watch for Impatient {
    fn report(&self, _: Step) {}

    fn wait(&self, time: Duration) -> bool {
        time < Duration::from_secs(60)
    }

    fn commit(&self) -> Option<Box<dyn Any>> {
        Some(Box::new(()))
    }
}

#[test]
fn a_build_stopped_while_it_waits_for_baostock_asks_no_more() {
    let exchange = Exchange::of(monthly());
    let home = Home::empty(&exchange.market);
    exchange.server.fault(Fault::new(HISTORIES, Action::Close).times(4));
    let stopped = exchange.build_for(&home, T, &list(), Arc::new(Impatient));
    assert!(matches!(stopped, Err(Failure::Stopped)), "{stopped:?}");
    let asked = exchange.server.requests();
    assert_eq!(asked.iter().filter(|request| request.method() == HISTORIES).count(), 4);
}

/// Another program goes on using the account: waiting for it would only take the login from each other.
#[test]
fn a_login_taken_twice_ends_a_build_without_a_wait() {
    let exchange = Exchange::of(monthly());
    let home = Home::empty(&exchange.market);
    exchange.server.fault(Fault::new(HISTORIES, Action::Kick).times(2));
    let ended = exchange.build_for(&home, T, &list(), Arc::new(Impatient));
    assert!(
        matches!(ended, Err(Failure::Source(wq_source::Error::TakenOver))),
        "{ended:?}"
    );
}

/// Another version of BaoStock's answers: the next build asks for that one alone.
#[test]
fn a_stock_s_answer_with_other_fields_is_asked_for_again() {
    let (garbled, misfactored) = (Some("600030.SH"), Some("600030.SH"));
    let history = Market { garbled, ..monthly() };
    let factors = Market {
        misfactored,
        ..monthly()
    };
    for (market, method) in [(history, HISTORIES), (factors, "query_adjust_factor")] {
        let garbled = Exchange::of(market);
        let home = Home::empty(&garbled.market);
        let refused = garbled.build_for(&home, T, &index(), Arc::<Listener>::default());
        assert!(matches!(refused, Err(Failure::Rejected(_))), "{method}: {refused:?}");
        let had = stocks_asked(&garbled, 0);
        let exchange = Exchange::of(monthly());
        exchange
            .build_for(&home, T, &index(), Arc::<Listener>::default())
            .unwrap();
        let now = stocks_asked(&exchange, 0);
        let again: Vec<_> = had.keys().filter(|key| now.contains_key(*key)).collect();
        assert_eq!(again, [&format!("{method} sh.600030")]);
    }
}

/// Refused before the first stock.
#[test]
fn index_bars_with_other_fields_are_asked_for_again() {
    let misnamed = Exchange::of(Market {
        misnamed: Some(i32::MAX),
        ..monthly()
    });
    let home = Home::empty(&misnamed.market);
    let refused = misnamed.build_for(&home, T, &index(), Arc::<Listener>::default());
    assert!(matches!(refused, Err(Failure::Rejected(_))), "{refused:?}");
    assert!(stocks_asked(&misnamed, 0).is_empty());
    Exchange::of(monthly())
        .build_for(&home, T, &index(), Arc::<Listener>::default())
        .unwrap();
}

#[test]
fn a_build_of_stocks_without_a_bar_makes_no_version() {
    let exchange = Exchange::of(monthly());
    exchange.publish(0);
    let home = Home::empty(&exchange.market);
    let done = exchange
        .build_for(&home, T, &list(), Arc::<Listener>::default())
        .unwrap();
    assert_eq!((done.version, done.no_bars), (None, false), "none of the last days");
    exchange.publish(DAYS - 1);
    let suspended = scope(&[], &["000020.SZ"]);
    let done = exchange
        .build_for(&home, 10, &suspended, Arc::<Listener>::default())
        .unwrap();
    assert_eq!((done.version, done.no_bars), (None, true), "suspended throughout");
    assert!(read_manifest(&home.root).unwrap().is_none());
}

#[test]
fn days_that_cannot_be_added_after_a_build_leave_it_built() {
    let exchange = Exchange::of(monthly());
    let home = Home::empty(&exchange.market);
    let last = iso(exchange.market.days[T]);
    let fault = Fault::new("query_daily_history_k_AStock", Action::Close).with_field(&last);
    exchange.server.fault(fault.times(4));
    let evening = exchange.evening(T);
    let done = exchange
        .build_at(&home, evening, &asked(1, &index()), Arc::<Listener>::default())
        .unwrap();
    assert!(matches!(done.since, Some(Err(Failure::Source(_)))), "{done:?}");
    assert_eq!((done.version, home.span()), (Some(1), (0, T - 1)));
    exchange.update(&home, T);
    assert_eq!(home.span(), (0, T));
}

#[test]
fn a_mistake_in_the_overrides_file_is_found_before_anything_is_asked() {
    let exchange = Exchange::of(monthly());
    let home = Home::empty(&exchange.market);
    fs::create_dir_all(home.root.join("overrides")).unwrap();
    fs::write(home.root.join("overrides/delisting.toml"), "no toml").unwrap();
    let refused = exchange.build_for(&home, T, &list(), Arc::<Listener>::default());
    assert!(matches!(refused, Err(Failure::Merge(_))), "{refused:?}");
    assert_eq!((sent(&exchange), home.root.join(BUILD).exists()), (0, false));
}

/// Of a build with the days since; each stage comes with what the page's sentence for it names.
#[test]
fn the_share_done_never_goes_back_and_ends_at_the_whole() {
    let (labels, _) = wq_service::call_body(&wq_service::Context::default(), "labels", b"{}");
    let labels: Value = serde_json::from_str(&labels).unwrap();
    let sentences = labels["job_stages"].as_array().unwrap();
    let exchange = Exchange::of(monthly());
    let home = Home::empty(&exchange.market);
    exchange
        .server
        .fault(Fault::new("query_hs300_stocks", Action::Close).times(4));
    let listener = Arc::new(Listener::default());
    let evening = exchange.evening(T);
    let hears = Arc::<Listener>::clone(&listener);
    exchange.build_at(&home, evening, &asked(1, &index()), hears).unwrap();
    let steps = listener.steps.lock().unwrap();
    let shares: Vec<f64> = steps.iter().map(|step| step.fraction).collect();
    assert!(shares.is_sorted(), "{shares:?}");
    assert!((shares[shares.len() - 1] - 1.0).abs() < 1e-9, "{shares:?}");
    let mut stages = BTreeSet::new();
    for step in steps.iter().filter(|step| step.stage.starts_with("build_")) {
        let sentence = sentences.iter().find(|entry| entry["code"] == step.stage).unwrap();
        for name in sentence["params"].as_array().unwrap() {
            let given = step.params.get(name.as_str().unwrap());
            assert!(given.is_some_and(|value| !value.is_null()), "{name}: {step:?}");
        }
        stages.insert(step.stage);
    }
    let all = [
        "calendar",
        "commit",
        "factors",
        "indexes",
        "merge",
        "reconnect",
        "stocks",
    ];
    assert!(
        stages.into_iter().eq(all.map(|stage| format!("build_{stage}"))),
        "{all:?}"
    );
}

#[test]
fn a_build_writes_down_its_days_before_it_asks_for_anything() {
    let exchange = Exchange::of(monthly());
    let home = Home::empty(&exchange.market);
    exchange.server.fault(Fault::new("login", Action::Close).times(4 * 6));
    let mut wanted = asked(3, &index_and_list());
    wanted.pool_name = Some("我的".into());
    exchange
        .build_at(&home, exchange.morning(T), &wanted, Arc::<Listener>::default())
        .unwrap_err();
    let plan = BuildPlan::read(&home.root).unwrap().unwrap();
    assert_eq!(
        (plan.years, plan.scope, plan.pool_name),
        (3, index_and_list(), wanted.pool_name)
    );
    assert_eq!(plan.last, exchange.market.days[T] - 1);
    assert!(!home.root.join(TRADING_DAYS).exists());
}
