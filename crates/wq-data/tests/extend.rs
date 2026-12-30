//! More stocks for a version there is, against a fake BaoStock server: however they come, the data ends as a build of
//! the wider scope makes it, and no more is asked for than it lacks.

mod market;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use market::server::*;
use market::*;
use wq_data::extend::{Work, ahead};
use wq_data::update::Failure;
use wq_source::fake::{Answer, FakeServer};
use wq_source::{FetchOptions, Query, RawCache, Session};
use wq_store::date::year_of;
use wq_store::scope::{Scope, held};

/// The last day of a build that updates follow.
const T: usize = 17;

/// Built of all days up to day t in its evening.
fn whole<'a>(exchange: &'a Exchange, scope: &Scope, t: usize) -> Home<'a> {
    let home = Home::empty(&exchange.market);
    let done = exchange.build_at(&home, exchange.evening(t), &asked(20, scope), quiet());
    assert_eq!(done.unwrap().version, Some(1));
    home
}

/// What a build of the scope over all days holds.
fn holds(exchange: &Exchange, scope: &Scope) -> BTreeMap<String, String> {
    Home::built(&exchange.market, scope, 0..DAYS).holds()
}

/// What an extension is said to take, where the list of stocks was downloaded or the scope is not every stock.
fn said(home: &Home, scope: &Scope) -> Option<Work> {
    ahead(&home.store(), scope, |_| panic!("the stocks are known")).unwrap()
}

/// What the data has and what it is made wider by.
fn widenings() -> [(Scope, Scope); 3] {
    [(index(), Scope::every_stock()), (list(), index()), (index(), list())]
}

#[test]
fn more_stocks_come_five_years_at_a_time_from_the_newest_back_and_make_the_build_of_all() {
    let exchange = Exchange::of(over_years());
    for (scope, more) in widenings() {
        let how = format!("{scope:?} and {more:?}");
        let home = whole(&exchange, &scope, DAYS - 1);
        let (from, base, had) = (so_far(&exchange), home.store().id(), home.store().codes().len());
        let pieces = exchange.extend(&home, &more, DAYS - 1);
        assert_same(&home, &holds(&exchange, &scope.union(&more)), &how);
        let years: Vec<(i32, i32)> = pieces.iter().map(|p| (year_of(p.first), year_of(p.last))).collect();
        assert_eq!(years, [(2021, 2025), (2016, 2020), (2011, 2015), (2006, 2010)], "{how}");
        assert_eq!(
            pieces.iter().map(|p| p.version).collect::<Vec<_>>(),
            [1, 2, 3, 4].map(|n| base + n),
            "{how}"
        );
        assert_eq!(pieces.iter().map(|p| p.days).sum::<usize>(), DAYS, "{how}");
        let now = home.store().codes().len();
        assert_eq!(pieces.iter().map(|p| p.new).sum::<usize>(), now - had, "{how}");
        assert_eq!(pieces[3].stocks, now, "{how}");
        assert!(
            wq_store::read_check(&home.root, base + 4).unwrap().is_some(),
            "the last is checked"
        );
        assert_eq!(about(&sent(&exchange, from), FACTOR_TABLES).len(), now - had, "{how}");
        let requests = so_far(&exchange) - from;
        assert_eq!(
            pieces.iter().map(|p| p.requests as usize).sum::<usize>(),
            requests - 1,
            "all but the logout"
        );
    }
}

/// Where an extension is stopped: at a step of each kind, in the first piece and in a later one.
const STOPS: [(&str, i32, usize); 5] = [
    ("build_stocks", 2021, 3),
    ("build_factors", 2021, 2),
    ("build_merge", 2016, 2),
    ("build_stocks", 2011, 2),
    ("build_commit", 2006, 1),
];

#[test]
fn an_extension_stopped_anywhere_keeps_its_pieces_and_asks_for_nothing_twice() {
    let exchange = Exchange::of(over_years());
    let every = holds(&exchange, &Scope::every_stock());
    for (stage, year, n) in STOPS {
        let home = whole(&exchange, &list(), DAYS - 1);
        let (from, base) = (so_far(&exchange), home.store().id());
        let how = format!("stopped at {stage} of {year}");
        let stop = StopsAt::new(stage, year, n);
        let (pieces, done) = exchange.extend_for(&home, (&Scope::every_stock(), DAYS - 1), stop);
        assert!(matches!(done, Err(Failure::Stopped)), "{how}: {done:?}");
        assert_eq!(pieces.len() as i32, (2021 - year + 4) / 5, "{how}");
        assert_eq!(home.store().id(), base + pieces.len() as u64, "{how}");
        let mut before = exchange.server.requests();
        before.retain(|request| request.method() != "logout");
        let cut_off = key(before.last().unwrap());
        exchange.extend(&home, &Scope::every_stock(), DAYS - 1);
        assert_same(&home, &every, &how);
        let mut twice = sent(&exchange, from);
        twice.retain(|key, n| *n > 1 && *key != cut_off);
        assert!(twice.is_empty(), "{how}: {twice:?}");
    }
}

/// Stopped before its first version, and after it: the updates then bring days of the stocks the extension has asked
/// for already, and events after their factor tables.
#[test]
fn an_extension_gone_on_with_after_updates_has_their_days_of_its_stocks_too() {
    let exchange = Exchange::of(over_years());
    for (scope, more) in [(index(), Scope::every_stock()), (list(), index())] {
        let wide = holds(&exchange, &scope.union(&more));
        for (stage, year, n) in [
            ("build_stocks", 2016, 1),
            ("build_merge", 2011, 1),
            ("build_commit", 2006, 1),
        ] {
            let how = format!("{scope:?} and {more:?}, stopped at {stage} of {year}");
            let home = whole(&exchange, &scope, T);
            let (_, done) = exchange.extend_for(&home, (&more, T), StopsAt::new(stage, year, n));
            assert!(matches!(done, Err(Failure::Stopped)), "{how}: {done:?}");
            for t in T + 1..DAYS {
                exchange.update(&home, t);
            }
            exchange.extend(&home, &more, DAYS - 1);
            assert_same(&home, &wide, &how);
        }
    }
}

/// The first piece of either is there when the other begins.
#[test]
fn an_extension_and_a_backfill_in_turns_make_the_build_of_all() {
    let exchange = Exchange::of(over_years());
    for (scope, more) in [(index(), Scope::every_stock()), (list(), index())] {
        let wide = holds(&exchange, &scope.union(&more));
        let begun = || {
            let home = built(&exchange, &scope, DAYS - 1);
            let (pieces, _) = exchange.backfill_for(&home, (0, DAYS - 1), StopsAt::new("build_stocks", 2010, 1));
            assert_eq!(pieces.len(), 2);
            home
        };
        let how = format!("{scope:?} and {more:?}");
        let extended = |home: &Home| {
            let work = said(home, &more).unwrap();
            let from = so_far(&exchange);
            exchange.extend(home, &more, DAYS - 1);
            let asked = histories(&exchange.server.requests()[from..]).len();
            assert_eq!(work.histories, asked, "{how}: only what is lacking still");
        };
        let home = begun();
        extended(&home);
        exchange.backfill(&home, DAYS - 1);
        assert_same(&home, &wide, &format!("{how}: while the years come"));

        let home = begun();
        let (pieces, _) = exchange.extend_for(&home, (&more, DAYS - 1), StopsAt::new("build_stocks", 2016, 1));
        assert_eq!(pieces.len(), 1);
        exchange.backfill(&home, DAYS - 1);
        extended(&home);
        assert_same(&home, &wide, &format!("{how}: while the stocks come"));
    }
}

/// The first list is of day 13, in 2017; the data begins in 2006.
#[test]
fn an_index_that_begins_within_the_data_is_there_from_its_first_day_on() {
    let mut market = over_years();
    market.lists.retain(|(since, _)| *since >= 14);
    market.lists[0].0 = 13;
    let exchange = Exchange::of(market);
    let home = whole(&exchange, &list(), DAYS - 1);
    let pieces = exchange.extend(&home, &index(), DAYS - 1);
    assert_same(&home, &holds(&exchange, &index_and_list()), "begins later");
    assert_eq!(pieces.last().unwrap().first, exchange.market.days[0]);
    let from = so_far(&exchange);
    assert_eq!(exchange.extend(&home, &index(), DAYS - 1), []);
    assert_eq!(so_far(&exchange), from, "nothing is asked again");
}

/// 600070.SH was delisted in 2015 and 000010.SZ listed in 2012, 000020.SZ is not listed yet.
#[test]
fn years_in_which_no_stock_was_listed_belong_to_the_next_piece() {
    let mut market = over_years();
    let day = |year: i32| market.days.partition_point(|&day| year_of(day) < year);
    let (early, late) = (day(2015), day(2021));
    for stock in &mut market.stocks {
        match stock.code {
            "600070.SH" => stock.delisted = Some(early),
            "000010.SZ" => stock.listed = Some(late),
            _ => {}
        }
    }
    let exchange = Exchange::of(market);
    let more = scope(&[], &["600070.SH", "000010.SZ"]);
    let home = whole(&exchange, &list(), DAYS - 1);
    let from = so_far(&exchange);
    let pieces = exchange.extend(&home, &more, DAYS - 1);
    assert_same(&home, &holds(&exchange, &list().union(&more)), "with a hole");
    let years: Vec<(i32, i32)> = pieces.iter().map(|p| (year_of(p.first), year_of(p.last))).collect();
    assert_eq!(years, [(2021, 2025), (2011, 2020), (2006, 2010)]);
    let asked = sent(&exchange, from);
    let codes = |code: &str| about(&asked, HISTORIES).iter().filter(|key| key.contains(code)).count();
    assert_eq!((codes("sz.000010"), codes("sh.600070")), (1, 2));
}

/// 000010.SZ was listed in 2021, the data begins in 2006.
#[test]
fn a_stock_listed_late_is_there_from_the_first_day_on_in_one_version() {
    let mut market = over_years();
    let listed = market.days.partition_point(|&day| year_of(day) < 2021);
    let late = market.stocks.iter_mut().find(|stock| stock.code == "000010.SZ");
    late.unwrap().listed = Some(listed);
    let exchange = Exchange::of(market);
    let home = whole(&exchange, &list(), DAYS - 1);
    let more = scope(&[], &["000010.SZ"]);
    let pieces = exchange.extend(&home, &more, DAYS - 1);
    let years: Vec<(i32, i32)> = pieces.iter().map(|p| (year_of(p.first), year_of(p.last))).collect();
    assert_eq!(years, [(2006, 2025)]);
    assert_same(&home, &holds(&exchange, &list().union(&more)), "listed late");
}

/// 000010.SZ is listed on the second day after the extension.
#[test]
fn a_stock_not_listed_yet_is_the_data_s_once_it_is() {
    let mut market = over_years();
    let later = market.stocks.iter_mut().find(|stock| stock.code == "000010.SZ");
    later.unwrap().listed = Some(T + 2);
    let exchange = Exchange::of(market);
    let home = whole(&exchange, &list(), T);
    let more = scope(&[], &["000010.SZ"]);
    assert_eq!(said(&home, &more).unwrap().stocks, 0);
    let pieces = exchange.extend(&home, &more, T);
    assert_eq!(pieces.iter().map(|piece| piece.days).collect::<Vec<_>>(), [0]);
    (T + 1..DAYS).for_each(|t| drop(exchange.update(&home, t)));
    assert_same(&home, &holds(&exchange, &list().union(&more)), "listed later");
}

/// 300010.SZ has traded since the first day and 000010.SZ since day 7; BaoStock says that either was listed on the last
/// day but one.
#[test]
fn a_stock_whose_listing_date_is_too_late_comes_as_in_the_build_of_all() {
    for code in ["300010.SZ", "000010.SZ"] {
        let exchange = Exchange::of(Market {
            mislisted: Some((code, DAYS - 2)),
            ..over_years()
        });
        let home = whole(&exchange, &index(), DAYS - 1);
        let every = Scope::every_stock();
        let from = so_far(&exchange);
        let stop = StopsAt::new("build_stocks", 2016, 1); // the first piece has its first bar
        assert_eq!(exchange.extend_for(&home, (&every, DAYS - 1), stop).0.len(), 1);
        let work = said(&home, &every).unwrap();
        exchange.extend(&home, &every, DAYS - 1);
        assert_same(&home, &holds(&exchange, &Scope::every_stock()), code);
        // the stop may come before the answer to the second piece's first request, or after it: each counts once
        let mut asked: BTreeSet<_> = histories(&exchange.server.requests()[from..]).into_iter().collect();
        asked.retain(|(_, first)| first.as_str() < "2021");
        assert_eq!(work.histories, asked.len(), "{code}");
    }
}

/// BaoStock has no row of the stock: the data's scope is wider all the same, and it is not asked for again.
#[test]
fn stocks_without_a_row_make_the_scope_wider_all_the_same() {
    let mut market = over_years();
    let silent = market.stocks.iter_mut().find(|stock| stock.code == "600010.SH");
    silent.unwrap().absent = (0..DAYS).collect();
    let exchange = Exchange::of(market);
    let home = whole(&exchange, &list(), DAYS - 1);
    let more = scope(&[], &["600010.SH"]);
    let from = so_far(&exchange);
    let pieces = exchange.extend(&home, &more, DAYS - 1);
    assert!(
        pieces.iter().all(|piece| (piece.days, piece.new) == (0, 0)),
        "{pieces:?}"
    );
    let factors = about(&sent(&exchange, from), FACTOR_TABLES).len();
    assert_eq!(factors, 0, "a stock without a row needs no factors");
    let layers = held(home.store().doc()).unwrap();
    assert_eq!(layers.len(), 1);
    assert_eq!(
        (&layers[0].scope, layers[0].since),
        (&list().union(&more), exchange.market.days[0])
    );

    let work = said(&home, &index()).unwrap();
    let from = so_far(&exchange);
    exchange.extend(&home, &index(), DAYS - 1);
    let asked = histories(&exchange.server.requests()[from..]);
    assert!(asked.iter().all(|(code, _)| code != "sh.600010"), "{asked:?}");
    assert_eq!(work.histories, asked.len());
}

/// The index and the list are all stocks there are: updates are to bring those listed from now on.
#[test]
fn every_stock_is_the_scope_from_then_on_where_the_data_lacks_none() {
    let exchange = Exchange::of(over_years());
    let home = whole(&exchange, &index_and_list(), DAYS - 1);
    let every = Scope::every_stock();
    let work = said(&home, &every).unwrap();
    assert_eq!((work.stocks, work.new, work.histories, work.rows), (0, 0, 0, 0));
    let pieces = exchange.extend(&home, &every, DAYS - 1);
    assert_eq!(pieces.iter().map(|piece| piece.days).collect::<Vec<_>>(), [0]);
    assert_same(&home, &holds(&exchange, &every), "lacks none");
    assert_eq!(exchange.extend(&home, &every, DAYS - 1), []);
}

#[test]
fn an_extension_asks_for_what_is_said_ahead_and_then_nothing_is_left() {
    let exchange = Exchange::of(over_years());
    for (scope, more) in widenings() {
        let how = format!("{scope:?} and {more:?}");
        let home = whole(&exchange, &scope, DAYS - 1);
        let work = said(&home, &more).unwrap();
        let from = so_far(&exchange);
        let pieces = exchange.extend(&home, &more, DAYS - 1);
        let histories = histories(&exchange.server.requests()[from..]);
        let stocks: BTreeSet<&String> = histories.iter().map(|(code, _)| code).collect();
        assert_eq!((work.histories, work.stocks), (histories.len(), stocks.len()), "{how}");
        assert_eq!(work.new, pieces.iter().map(|piece| piece.new).sum::<usize>(), "{how}");
        assert_eq!(said(&home, &more), None, "{how}");
    }
}

/// Only 600070.SH, delisted on day 10, and 000010.SZ, listed on day 7.
#[test]
fn the_days_said_ahead_are_those_the_stocks_were_listed_on() {
    let exchange = Exchange::of(over_years());
    let home = whole(&exchange, &list(), DAYS - 1);
    let work = said(&home, &scope(&[], &["600070.SH", "000010.SZ"])).unwrap();
    assert_eq!((work.stocks, work.new, work.rows), (2, 2, 11 + DAYS - 7));
}

/// A history takes 1.05 seconds and 0.95 more a year of 243 days, a factor table 0.51, and a stock's day in the version
/// that a piece makes 5 millionths to merge and as many to write. 600070.SH was delisted in 2015, 000010.SZ listed in
/// 2021.
#[test]
fn the_seconds_said_ahead_are_those_of_each_request_and_of_each_merge() {
    let mut market = over_years();
    let day = |year: i32| market.days.partition_point(|&day| year_of(day) < year);
    let (early, late) = (day(2015), day(2021));
    for stock in &mut market.stocks {
        match stock.code {
            "600070.SH" => stock.delisted = Some(early),
            "000010.SZ" => stock.listed = Some(late),
            _ => {}
        }
    }
    let exchange = Exchange::of(market);
    let home = whole(&exchange, &list(), DAYS - 1);
    let had = home.store().codes().len();
    let work = said(&home, &scope(&[], &["600070.SH", "000010.SZ"]));
    let days = (DAYS - late) + (early + 1);
    let histories = 3.0 * 1.05 + 0.95 * days as f64 / 243.0;
    let merges = ((had + 1) + (had + 2) + (had + 2)) * DAYS;
    let expected = histories + 2.0 * 0.51 + merges as f64 * 2.0 * 5e-6;
    let found = work.unwrap().seconds;
    assert!((found - expected).abs() < 1e-9, "{found}, {expected}");
}

#[test]
fn stocks_the_data_has_from_its_first_day_are_not_asked_about() {
    let exchange = Exchange::of(over_years());
    let home = whole(&exchange, &index_and_list(), DAYS - 1);
    let had = (so_far(&exchange), home.store().id());
    for more in [index(), list(), scope(&[], &["300010.SZ"])] {
        assert_eq!(exchange.extend(&home, &more, DAYS - 1), []);
    }
    assert_eq!((so_far(&exchange), home.store().id()), had);
}

#[test]
fn an_extension_says_whose_stocks_and_which_years_it_is_at_and_its_share_never_goes_back() {
    let exchange = Exchange::of(over_years());
    let home = whole(&exchange, &list(), DAYS - 1);
    let watch = quiet();
    let (_, done) = exchange.extend_for(&home, (&Scope::every_stock(), DAYS - 1), Arc::clone(&watch) as _);
    done.unwrap();
    let steps = watch.steps.lock().unwrap();
    assert!(steps.windows(2).all(|pair| pair[0].fraction <= pair[1].fraction));
    assert!((steps.last().unwrap().fraction - 1.0).abs() < 1e-9);
    let mut told: Vec<_> = steps[1..]
        .iter()
        .map(|step| (step.params["name"].as_str(), step.params["first_year"].as_i64()))
        .collect();
    told.dedup();
    assert_eq!(told, [2021, 2016, 2011, 2006].map(|year| (Some("更多"), Some(year))));
}

/// What becomes of the list of stocks among the downloads.
type Spoil = fn(&Home);
const SPOILS: [(&str, Spoil); 2] = [("gone", gone), ("with other fields", with_other_fields)];

fn gone(home: &Home) {
    RawCache::in_data_dir(&home.root).forget(&Query::stock_basic()).unwrap();
}

fn with_other_fields(home: &Home) {
    gone(home);
    let named_otherwise = FakeServer::answering(Box::new(|_| Answer {
        fields: vec!["stock".into()],
        rows: vec![vec!["sz.300010".into()]],
        blank_when_empty: false,
    }));
    let (files, query) = (RawCache::in_data_dir(&home.root), Query::stock_basic());
    let mut session = Session::open(named_otherwise.config()).unwrap();
    files
        .fetch(&mut session, &query, FetchOptions::default(), &mut |_| {})
        .unwrap();
    assert!(files.get(&query).unwrap().is_some());
}

/// The first piece is there: the data knows when its stocks were listed.
#[test]
fn without_a_list_of_stocks_downloaded_or_one_that_reads_the_data_s_own_are_counted() {
    let exchange = Exchange::of(over_years());
    let home = whole(&exchange, &list(), DAYS - 1);
    let more = scope(&[], &["300010.SZ", "000010.SZ"]);
    let (pieces, _) = exchange.extend_for(&home, (&more, DAYS - 1), StopsAt::new("build_stocks", 2016, 1));
    assert_eq!(pieces.len(), 1);
    let known = said(&home, &more).unwrap();
    assert!(known.histories > 0);
    for (how, spoil) in SPOILS {
        spoil(&home);
        assert_eq!(said(&home, &more), Some(known.clone()), "{how}");
    }
}

/// The counts are of SH/SZ stocks, and this data has one of the Beijing exchange, as an export from Python may.
#[test]
fn without_a_list_the_data_s_beijing_stocks_are_none_of_the_market_s() {
    let mut market = over_years();
    market.stocks.push(stock("830010.BJ"));
    let home = Home::built(&market, &scope(&[], &["300010.SZ", "300020.SZ", "830010.BJ"]), 0..DAYS);
    let last = market.days[DAYS - 1];
    let two_more = |day: i32| if day == last { 2 + 2 } else { 0 };
    let work = ahead(&home.store(), &Scope::every_stock(), two_more).unwrap().unwrap();
    assert_eq!(work.new, 2);
}

/// None was delisted; 000010.SZ, listed on day 7, is not in the data. That of the second scope has more stocks than the
/// market is said to have.
#[test]
fn every_stock_without_a_list_of_them_is_as_many_as_the_market_is_said_to_have_and_never_none() {
    let mut market = over_years();
    market.stocks.iter_mut().for_each(|stock| stock.delisted = None);
    let exchange = Exchange::of(market);
    let every = Scope::every_stock();
    let listed_by = |day: i32| {
        let listed = exchange.market.stocks.iter().map(|stock| stock.listed.unwrap_or(0));
        listed.filter(|&t| t < DAYS && exchange.market.days[t] <= day).count()
    };
    let counts = |work: Work| (work.stocks, work.new, work.histories, work.rows);
    for (how, spoil) in SPOILS {
        let home = whole(&exchange, &list(), DAYS - 1);
        let known = said(&home, &every).unwrap();
        spoil(&home);
        let found = ahead(&home.store(), &every, listed_by).unwrap().unwrap();
        assert_eq!(counts(found), counts(known), "{how}");

        let home = whole(&exchange, &index_and_list(), DAYS - 1);
        assert_eq!(said(&home, &every).unwrap().stocks, 0);
        spoil(&home);
        let found = ahead(&home.store(), &every, |_| 1).unwrap().unwrap();
        assert_eq!((found.stocks, found.new), (1, 1), "{how}");
    }
}
