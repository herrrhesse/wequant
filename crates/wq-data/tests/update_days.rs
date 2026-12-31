//! An update of many days, which come as several versions, against a fake BaoStock server: however many days a version
//! adds and wherever the update stops, the data ends as one version of them all makes it.

mod market;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use market::server::*;
use market::*;
use serde_json::{Value, json};
use wq_data::build::{Asked, build};
use wq_data::update::{Failure, MOST_DAYS, Outcome, Step, update, update_by};
use wq_source::fake::{Action, Answer, Answers, FakeServer, Fault, Received};
use wq_source::{FetchOptions, Query, RawCache, Session};
use wq_store::date::{iso, parse_iso};
use wq_store::scope::Scope;
use wq_store::{Store, read_check};

const SNAPSHOTS: &str = "query_daily_history_k_AStock";
const MEMBER_LISTS: &str = "query_hs300_stocks";
/// The last day of the data before the update, and how many it adds.
const BASE: usize = 4;
const NEW: usize = DAYS - 1 - BASE;

/// The index's lists change on five days in the middle of a month, and name a stock there is not.
fn changing() -> Market {
    let mut market = complete();
    market.lists.iter_mut().for_each(|(_, list)| list.push("999999.SH"));
    market
}

fn before<'a>(exchange: &'a Exchange, scope: &Scope) -> Home<'a> {
    Home::built(&exchange.market, scope, 0..=BASE)
}

/// Everything the version says, its problems included. But for two things that depend on which days came together, as
/// with daily updates: a code in the member lists that is no stock's is recorded by each version, and the first bar of
/// a stock without one yet is not known.
fn all_of(home: &Home) -> BTreeMap<String, String> {
    let mut found = home.holds();
    let mut problems = home.store().issues().unwrap();
    problems.retain(|issue| issue.kind != "invalid_member_code");
    for issue in &mut problems {
        if issue.kind == "before_first_bar" {
            let mut detail: Value = serde_json::from_str(issue.detail.as_ref().unwrap()).unwrap();
            detail.as_object_mut().unwrap().remove("first_date").unwrap();
            issue.detail = Some(detail.to_string());
        }
        let key = format!("{} {} {}", issue.kind, issue.code, issue.date);
        found.insert(key, format!("{issue:?}"));
    }
    found
}

fn assert_all_same(home: &Home, whole: &BTreeMap<String, String>, how: &str) {
    assert_equal(&all_of(home), whole, how);
    assert!(wq_store::validate(&home.root).ok(), "{how}");
}

fn updated(exchange: &Exchange, home: &Home, most: usize) -> Outcome {
    let done = exchange.update_by(home, (most, DAYS - 1), quiet()).unwrap();
    assert!(done.unfinished.is_none(), "{done:?}");
    done
}

#[test]
fn versions_of_however_many_days_hold_what_one_version_of_them_all_does() {
    let exchange = Exchange::of(changing());
    for scope in [index_and_list(), list(), Scope::every_stock()] {
        let home = before(&exchange, &scope);
        let once = updated(&exchange, &home, NEW);
        let whole = all_of(&home);
        for most in 1..NEW {
            let (home, how) = (before(&exchange, &scope), format!("{most} days a version of {scope:?}"));
            let done = updated(&exchange, &home, most);
            assert_all_same(&home, &whole, &how);
            assert_eq!((&done.days, &done.indexes), (&once.days, &once.indexes), "{how}");
            let versions = 1 + NEW.div_ceil(most) as u64 + u64::from(done.joined > 0);
            assert_eq!((done.joined, home.store().id()), (once.joined, versions), "{how}");
        }
    }
}

/// Neither of the list's stocks has a row on seven days, more than two versions of them.
#[test]
fn days_on_which_no_stock_of_a_list_has_a_row_do_not_end_the_update() {
    let mut market = market();
    let listed = market.stocks.iter_mut().filter(|stock| stock.code.starts_with('3'));
    listed.for_each(|stock| stock.absent = (8..15).collect());
    let exchange = Exchange::of(market);
    let home = before(&exchange, &list());
    let done = updated(&exchange, &home, 3);
    assert_eq!((done.days.len(), done.waiting), (NEW, None));
    let whole = before(&exchange, &list());
    updated(&exchange, &whole, NEW);
    assert_all_same(&home, &all_of(&whole), "three days a version");
}

/// But for the factor table of 000020.SZ, which has neither an event nor a bar before the last days: an answer without
/// rows is not kept, so each version asks for it, like each daily update.
#[test]
fn more_versions_ask_for_no_more_than_one_of_all_the_days() {
    let exchange = Exchange::of(changing());
    let count = |scope: &Scope, most: usize| {
        let (home, from) = (before(&exchange, scope), so_far(&exchange));
        updated(&exchange, &home, most);
        let sent = &exchange.server.requests()[from..];
        [
            SNAPSHOTS,
            EVENTS,
            FACTOR_TABLES,
            MEMBER_LISTS,
            "query_stock_basic",
            "query_trade_dates",
            "login",
        ]
        .map(|method| {
            let asked = sent.iter().filter(|request| request.method() == method);
            asked
                .filter(|request| !request.fields.contains(&"sz.000020".into()))
                .count()
        })
    };
    let every = Scope::every_stock();
    assert_eq!(count(&every, 4), count(&every, NEW));
    let (from, home) = (so_far(&exchange), before(&exchange, &list()));
    updated(&exchange, &home, 4);
    assert_eq!(histories(&exchange.server.requests()[from..]).len(), 2, "one a stock");
}

/// Told to stop at every so many questions.
#[test]
fn an_update_stopped_among_its_versions_says_what_is_left_and_the_next_one_goes_on() {
    let exchange = Exchange::of(changing());
    let home = before(&exchange, &index_and_list());
    updated(&exchange, &home, NEW);
    let whole = all_of(&home);
    let mut left = BTreeSet::new();
    for patience in (0..).step_by(37) {
        let how = format!("stopped at question {patience}");
        let home = before(&exchange, &index_and_list());
        let listener = Listener::stopping(patience);
        let done = exchange.update_by(&home, (5, DAYS - 1), Arc::clone(&listener));
        let there = home.span().1;
        assert!(wq_store::validate(&home.root).ok(), "{how}");
        let last = iso(exchange.market.days[there]);
        let problems = home.store().issues().unwrap();
        assert!(problems.iter().all(|issue| issue.date <= last), "{how}: {problems:?}");
        match done {
            Err(Failure::Stopped) => assert_eq!(home.store().id(), 1, "{how}"),
            Err(failure) => panic!("{how}: {failure:?}"),
            Ok(done) => {
                assert_eq!((done.days.len(), done.left), (there - BASE, DAYS - 1 - there), "{how}");
                let stopped = matches!(done.unfinished, Some(Failure::Stopped));
                assert!(
                    stopped || (done.unfinished.is_none() && done.left == 0),
                    "{how}: {done:?}"
                );
                left.insert(done.left);
            }
        }
        if !listener.was_stopped() {
            break;
        }
        exchange.update_by(&home, (5, DAYS - 1), quiet()).unwrap();
        assert_all_same(&home, &whole, &how);
    }
    assert_eq!(left, [0, 4, 9, 14].into());
}

/// The rows of the thirteenth day are another day's: those of the days before it are there, and none is asked for
/// again but its own.
#[test]
fn a_day_refused_leaves_the_versions_before_it_and_is_asked_for_again() {
    let mut market = market();
    market.mixed = Some((12, 11));
    let exchange = Exchange::of(market);
    let home = before(&exchange, &index());
    let done = exchange
        .update_by(&home, (5, DAYS - 1), Listener::in_a_hurry())
        .unwrap();
    assert!(matches!(done.unfinished, Some(Failure::Rejected(_))), "{done:?}");
    assert_eq!((home.span().1, done.left, done.rejected), (BASE + 5, NEW - 5, None));
    let lists = exchange.server.count(MEMBER_LISTS);
    assert_eq!(lists, 1, "January's: the last day's is for the later versions");
    let from = so_far(&exchange);
    let _ = exchange.update_by(&home, (5, DAYS - 1), quiet());
    let sent = &exchange.server.requests()[from..];
    let days: Vec<_> = sent.iter().filter(|request| request.method() == SNAPSHOTS).collect();
    assert_eq!(days.len(), 1);
    assert!(days[0].fields.contains(&iso(exchange.market.days[12])));
}

/// Up to four of the last days are not published yet: the ones before them end the update, as they would one version;
/// also where all but the last fit one.
/// Nothing is asked for that BaoStock may answer otherwise once it has them.
#[test]
fn an_update_of_several_versions_ends_with_the_last_day_baostock_has() {
    let exchange = Exchange::of(changing());
    let cases = (DAYS - 5..DAYS - 1).map(|published| (published, 6));
    for (published, most) in cases.chain([(DAYS - 2, NEW - 1)]) {
        for scope in [index_and_list(), list()] {
            exchange.publish(published);
            let (home, once) = (before(&exchange, &scope), before(&exchange, &scope));
            let how = format!("{most} days a version up to day {published} of {scope:?}");
            let done = updated(&exchange, &home, most);
            updated(&exchange, &once, NEW);
            assert_all_same(&home, &all_of(&once), &how);
            let waiting = exchange.market.days[published + 1];
            assert_eq!((home.span().1, done.waiting), (published, Some(waiting)), "{how}");
            exchange.publish(DAYS - 1);
            updated(&exchange, &home, most);
            updated(&exchange, &once, NEW);
            assert_all_same(&home, &all_of(&once), &format!("{how}, then all"));
        }
    }
}

/// BaoStock lacks the rows of a day in the middle, the thirteenth. The index changes two days before it and on it: only
/// the list of the version's last day tells of the first change.
#[test]
fn a_day_without_a_row_ends_the_update_before_it() {
    let mut market = market();
    market.stocks.iter_mut().for_each(|stock| stock.absent.push(12));
    market.lists = vec![
        (0, vec!["600010.SH"]),
        (10, vec!["600010.SH", "600020.SH"]),
        (12, vec!["600010.SH"]),
    ];
    let exchange = Exchange::of(market);
    let home = before(&exchange, &index());
    let done = updated(&exchange, &home, 5);
    let waiting = Some(exchange.market.days[12]);
    assert_eq!((home.span().1, done.waiting, done.left), (11, waiting, 0));
    let once = before(&exchange, &index());
    updated(&exchange, &once, NEW);
    assert_all_same(&home, &all_of(&once), "five days a version");
}

/// The factor table of 600060.SH, which has an event on the nineteenth day, has other fields.
#[test]
fn what_a_version_was_made_of_stays_where_a_later_one_is_refused() {
    let mut market = market();
    market.misfactored = Some("600060.SH");
    let exchange = Exchange::of(market);
    let home = before(&exchange, &index());
    let done = exchange.update_by(&home, (12, DAYS - 1), quiet()).unwrap();
    assert!(matches!(done.unfinished, Some(Failure::Rejected(_))), "{done:?}");
    let files = RawCache::in_data_dir(&home.root);
    let kept = |t: usize| files.has(&Query::daily_adjust_factor(&iso(exchange.market.days[t])));
    assert_eq!([BASE + 1, BASE + 12, BASE + 13].map(kept), [true, true, false]);
}

/// As one version counts them, but for the code in the member lists that is no stock's: January's list is one
/// version's, the last day's another's, and each records it.
#[test]
fn an_update_counts_the_problems_of_all_its_versions() {
    let mut market = changing();
    let with_a_hole = market.stocks.iter_mut().find(|stock| stock.code == "300010.SZ");
    with_a_hole.unwrap().absent = vec![11];
    let exchange = Exchange::of(market);
    let once = updated(&exchange, &before(&exchange, &index_and_list()), NEW);
    let home = before(&exchange, &index_and_list());
    let done = updated(&exchange, &home, 5);
    let mut expected = once.issues.clone();
    assert_eq!(expected.insert("invalid_member_code".into(), 2), Some(1));
    assert_eq!(done.issues, expected);
    let state = ["close_preclose_off", "event_missing", "limit_breach"];
    assert!(state.iter().any(|kind| expected.contains_key(*kind)), "{expected:?}");
}

/// The update, of the sixth day and those after, asks for the lists as of January's first trading day, the fourteenth,
/// and of its last day. The days from the last one with a list on are one row and one problem, over several versions.
/// 中证500 has no list at all here, so no members.
#[test]
fn empty_member_lists_are_told_of_alike_in_however_many_versions() {
    for (unlisted, told) in [
        (vec![13], (5, 17)),
        (vec![DAYS - 1], (14, 23)),
        (vec![13, DAYS - 1], (5, 23)),
    ] {
        let exchange = Exchange::of(Market { unlisted, ..market() });
        let home = before(&exchange, &index());
        let once = updated(&exchange, &home, NEW);
        let mut rows = home.store().issues().unwrap();
        rows.retain(|issue| issue.kind == "members_unusable");
        let row = |code: &str, (first, last): (usize, usize), kept: bool| {
            let [first, last] = [first, last].map(|t| iso(exchange.market.days[t]));
            let detail = format!(r#"{{"check": "empty", "kept": {kept}, "last": "{last}"}}"#);
            (code.to_string(), first, detail)
        };
        let found: Vec<_> = rows
            .iter()
            .map(|row| (row.code.clone(), row.date.clone(), row.detail.clone().unwrap()))
            .collect();
        assert_eq!(found, [row(CSI300, told, true), row("000905.SH", (5, 23), false)]);
        let whole = all_of(&home);
        for most in [1, 4, 9] {
            let (home, how) = (before(&exchange, &index()), format!("{most} days a version, {told:?}"));
            let done = updated(&exchange, &home, most);
            assert_all_same(&home, &whole, &how);
            let counted = |done: &Outcome| done.issues["members_unusable"];
            assert_eq!((counted(&done), counted(&once)), (2, 2), "{how}: one for each index");
        }
    }
}

/// The index has no bar of the last day of the first version, and all the others.
#[test]
fn an_index_is_behind_by_the_last_day_of_the_update_alone() {
    for (unindexed, behind) in [(9, vec![]), (DAYS - 1, vec![CSI300.to_string()])] {
        let mut market = market();
        market.unindexed = vec![unindexed];
        let exchange = Exchange::of(market);
        let home = before(&exchange, &index());
        assert_eq!(updated(&exchange, &home, 5).indexes_behind, behind, "day {unindexed}");
    }
}

/// Two versions of six days and one of five; the last two days are not published yet.
#[test]
fn the_progress_is_of_all_the_days_and_names_the_last_one_stored() {
    let exchange = Exchange::of(market());
    let (home, listener) = (before(&exchange, &index()), quiet());
    exchange.publish(DAYS - 3);
    exchange.update_by(&home, (6, DAYS - 1), Arc::clone(&listener)).unwrap();
    let steps = listener.steps.lock().unwrap();
    let shares: Vec<f64> = steps.iter().map(|step| step.fraction).collect();
    assert!(shares.is_sorted(), "{shares:?}");
    assert!((shares[shares.len() - 1] - 1.0).abs() < 1e-9, "{shares:?}");

    let days: Vec<&Step> = steps.iter().filter(|step| step.stage == "update_snapshot").collect();
    let number = |step: &Step, name: &str| step.params[name].as_u64().unwrap() as usize;
    let of: BTreeSet<_> = days
        .iter()
        .map(|step| (number(step, "day_n"), number(step, "days")))
        .collect();
    let new = NEW - 2;
    assert_eq!(of, (1..=new).map(|n| (n, new)).collect());
    let all: usize = (BASE + 1..DAYS - 2).map(|t| exchange.market.snapshot(t).len()).sum();
    let rows: Vec<_> = days
        .iter()
        .map(|step| (number(step, "rows"), number(step, "rows_total")))
        .collect();
    let listed = exchange.market.stocks.len(); // before the first day there is only the list of stocks to go by
    assert_eq!((rows[0], rows[rows.len() - 1]), ((0, listed * new), (all, all)));
    let mut expected = rows[1..].iter().map(|(_, total)| *total as f64 / all as f64);
    assert!(expected.all(|share| (0.8..1.2).contains(&share)), "{rows:?}");
    assert!(days[days.len() - 1].fraction > 0.95, "{shares:?}");

    let mut last: Vec<&Value> = steps.iter().filter_map(|step| step.params.get("last_day")).collect();
    last.dedup();
    let stored = [10, 16, 21].map(|t| json!(iso(exchange.market.days[t])));
    assert_eq!(last, stored.iter().collect::<Vec<_>>());
    let first = steps.iter().find(|step| step.params.contains_key("last_day")).unwrap();
    assert!((first.fraction - 6.0 / new as f64).abs() < 0.06, "{first:?}");
}

/// Each version is checked before the next day is asked for, so that one left by a stop has its record.
#[test]
fn every_version_of_an_update_is_checked() {
    let exchange = Exchange::of(market());
    let home = before(&exchange, &index());
    let broken = Fault::new(SNAPSHOTS, Action::Close).with_field(&iso(exchange.market.days[15]));
    exchange.server.fault(broken.times(4));
    let done = exchange
        .update_by(&home, (5, DAYS - 1), Listener::in_a_hurry())
        .unwrap();
    assert!(matches!(done.unfinished, Some(Failure::Source(_))), "{done:?}");
    assert_eq!(home.store().id(), 3);
    for version in [2, 3] {
        assert!(read_check(&home.root, version).unwrap().is_some(), "version {version}");
    }
}

/// The connection breaks at the sixteenth day, among the days of the third version; four days more are published before
/// the next update. 600010.SH goes ex on one of them; the table of 600060.SH was not needed before, and that of
/// 000020.SZ had no row.
#[test]
fn the_factor_tables_of_an_update_that_stopped_serve_the_next_one() {
    let exchange = Exchange::of(changing());
    let home = before(&exchange, &Scope::every_stock());
    let broken = Fault::new(SNAPSHOTS, Action::Close).with_field(&iso(exchange.market.days[15]));
    exchange.server.fault(broken.times(4));
    exchange.publish(19);
    let done = exchange.update_by(&home, (5, 19), Listener::in_a_hurry()).unwrap();
    assert_eq!((home.span().1, done.left), (14, 5));

    exchange.publish(DAYS - 1);
    let from = so_far(&exchange);
    updated(&exchange, &home, 5);
    let sent = &exchange.server.requests()[from..];
    let tables = sent.iter().filter(|request| request.method() == FACTOR_TABLES);
    let mut stocks: Vec<&str> = tables.map(code_of).collect();
    stocks.sort();
    assert_eq!(stocks, ["sh.600010", "sh.600060", "sz.000020"]);
    let once = before(&exchange, &Scope::every_stock());
    updated(&exchange, &once, NEW);
    assert_all_same(&home, &all_of(&once), "gone on with later days");
}

fn code_of(request: &Received) -> &str {
    let code = |field: &&String| field.starts_with("sh.") || field.starts_with("sz.");
    request.fields.iter().find(code).unwrap()
}

/// 000020.SZ went ex before and has rows, but no bar yet: it is new to each update.
#[test]
fn a_factor_table_of_the_data_s_last_day_serves_the_next_update() {
    let mut market = monthly();
    let idle = market
        .stocks
        .iter_mut()
        .find(|stock| stock.code == "000020.SZ")
        .unwrap();
    idle.events = vec![2];
    let exchange = Exchange::of(market);
    let home = before(&exchange, &Scope::every_stock());
    let asked = |t: usize| {
        let from = so_far(&exchange);
        exchange.update(&home, t);
        let sent = &exchange.server.requests()[from..];
        let tables = sent.iter().filter(|request| request.method() == FACTOR_TABLES);
        tables.filter(|request| code_of(request) == "sz.000020").count()
    };
    assert_eq!([asked(10), asked(11)], [1, 0]);
}

/// 600060.SH goes ex on the third day and the ninth, and has its first row on the fourteenth. Its table was asked for
/// on the sixth, and the data are up to the thirteenth: nothing the update asks tells of the event between.
#[test]
fn a_factor_table_from_before_the_data_s_last_day_is_asked_for_again() {
    let mut market = monthly();
    let late = market
        .stocks
        .iter_mut()
        .find(|stock| stock.code == "600060.SH")
        .unwrap();
    (late.absent, late.events) = ((0..13).collect(), vec![2, 8]);
    let exchange = Exchange::of(market);
    let every = Scope::every_stock();
    let home = Home::built(&exchange.market, &every, 0..13);
    let table = Query::adjust_factor("sh.600060", "1990-12-19", &iso(exchange.market.days[5]));
    let mut session = Session::open(exchange.server.config()).unwrap();
    let files = RawCache::in_data_dir(&home.root);
    let kept = files.fetch(&mut session, &table, FetchOptions::default(), &mut |_| {});
    assert_eq!(kept.unwrap().len(), 1);
    drop(session);
    exchange.update(&home, DAYS - 1);
    let whole = Home::built(&exchange.market, &every, 0..DAYS);
    assert_same(&home, &whole.holds(), "with an old table");
}

/// The first year of a market of twelve stocks with every weekday a trading day, up to Friday 2024-01-05.
fn a_year(server: &FakeServer, nothing: &'static Market) -> Home<'static> {
    let home = Home::empty(nothing);
    build(
        &home.root,
        server.config(),
        &of_a_year(),
        || evening(0),
        quiet(),
        |_| (),
    )
    .unwrap();
    home
}

fn of_a_year() -> Asked {
    Asked {
        years: 1,
        scope: Scope::every_stock(),
        pool_name: None,
    }
}

/// 600000.SH goes ex every seventieth day, its factor growing by a tenth each time.
fn with_events(answers: Answers) -> Answers {
    let event = |day: i32| {
        let factor = format!("{:.6}", 1.1_f64.powi((day - 19_000) / 70));
        vec!["sh.600000".into(), iso(day), String::new(), factor, String::new()]
    };
    let events = move |days: std::ops::RangeInclusive<i32>| Answer {
        fields: FACTORS.map(String::from).to_vec(),
        rows: days.filter(|day| day % 70 == 0 && *day > 19_000).map(event).collect(),
        blank_when_empty: false,
    };
    let day = |text: &str| parse_iso(text).unwrap();
    Box::new(move |query| match query {
        Query::DailyAdjustFactor { date } => events(day(date)..=day(date)),
        Query::AdjustFactor { code, end_date, .. } if code == "sh.600000" => events(19_000..=day(end_date)),
        _ => answers(query),
    })
}

/// It goes ex in each of the three versions.
#[test]
fn a_stock_s_factor_table_is_asked_for_once_for_all_versions() {
    let server = FakeServer::answering(with_events(wq_data::fake::made_up(12)));
    let nothing = Box::leak(Box::new(market()));
    let (home, once) = (a_year(&server, nothing), a_year(&server, nothing));
    let (base, tables) = (home.store().id(), server.count(FACTOR_TABLES));
    let done = update(&home.root, server.config(), evening(720), quiet()).unwrap();
    assert_eq!((done.days.len(), home.store().id() - base), (720, 3));
    assert_eq!(server.count(FACTOR_TABLES) - tables, 1);
    update_by(720, &once.root, server.config(), evening(720), quiet()).unwrap();
    assert_all_same(&home, &all_of(&once), "three versions");
    let factors = home.holds()["600000.SH factors"].matches("20").count();
    assert!(factors > 12, "{factors}");
}

/// Seven o'clock in Shanghai so many weekdays after Friday 2024-01-05.
fn evening(days: usize) -> i64 {
    let friday = parse_iso("2024-01-05").unwrap();
    let mut weekdays = (friday..).filter(|day| (day + 3) % 7 < 5);
    i64::from(weekdays.nth(days).unwrap()) * 86_400 + 11 * 3600
}

#[test]
fn a_version_adds_at_most_250_days() {
    assert_eq!(MOST_DAYS, 250);
    let server = FakeServer::answering(wq_data::fake::made_up(12));
    let nothing = Box::leak(Box::new(market()));
    for (days, versions) in [(249, 1), (250, 1), (251, 2), (500, 2)] {
        let (home, once) = (a_year(&server, nothing), a_year(&server, nothing));
        let base = home.store().id();
        let done = update(&home.root, server.config(), evening(days), quiet()).unwrap();
        assert_eq!(done.days.len(), days);
        assert_eq!(home.store().id() - base, versions, "{days} days");
        update_by(days, &once.root, server.config(), evening(days), quiet()).unwrap();
        assert_all_same(&home, &all_of(&once), &format!("{days} days"));
    }
}

/// The first version was there without its manifest.json when the program ended; it is completed over a year later.
#[test]
fn a_build_gone_on_with_after_more_than_250_days_adds_them_as_an_update_does() {
    let server = FakeServer::answering(wq_data::fake::made_up(12));
    let nothing = market();
    let (home, asked) = (Home::empty(&nothing), of_a_year());
    let morning = evening(0) - 10 * 3600; // Friday's rows come by an update
    build(&home.root, server.config(), &asked, || morning, quiet(), |_| ()).unwrap();
    std::fs::remove_file(home.root.join("manifest.json")).unwrap();
    let done = build(&home.root, server.config(), &asked, || evening(300), quiet(), |_| ()).unwrap();
    let since = done.since.unwrap().unwrap();
    assert_eq!((since.days.len(), since.version, since.left), (301, Some(3), 0));
    let store = Store::open(&home.root).unwrap();
    assert_eq!(i64::from(*store.calendar().last().unwrap()), evening(300) / 86_400);
}
