//! The earlier years against a fake BaoStock server: however they come, the data ends as a build of all the days makes
//! it, and no more is asked for than it lacks.

mod market;

use std::collections::BTreeMap;
use std::fs;
use std::sync::Arc;

use market::server::{Exchange, Listener, StopsAt, asked};
use market::*;
use wq_data::backfill::{Size, ahead};
use wq_data::update::Failure;
use wq_source::fake::Received;
use wq_source::{Query, RawCache};
use wq_store::date::{iso, parse_iso, year_of};
use wq_store::scope::Scope;

const FACTOR_TABLES: &str = "query_adjust_factor";
const EVENTS: &str = "query_daily_adjust_factor";
const HISTORIES: &str = "query_history_k_data_plus";
/// The last day of most builds; a year before it are two trading days.
const T: usize = 17;

fn quiet() -> Arc<Listener> {
    Arc::default()
}

/// Built of the last year before the evening of day t.
fn built<'a>(exchange: &'a Exchange, scope: &Scope, t: usize) -> Home<'a> {
    let home = Home::empty(&exchange.market);
    let done = exchange.build_at(&home, exchange.evening(t), &asked(1, scope), quiet());
    assert_eq!(done.unwrap().version, Some(1));
    home
}

fn key(request: &Received) -> String {
    format!("{} {}", request.method(), request.fields.join(" "))
}

/// How often each request about one stock or one day's events was sent, of those from the n-th on.
fn sent(exchange: &Exchange, from: usize) -> BTreeMap<String, usize> {
    let mut sent = BTreeMap::new();
    for request in &exchange.server.requests()[from..] {
        let of_a_stock = |field: &String| field.starts_with("sh.6") || field.starts_with("sz.");
        if request.method() == EVENTS || request.fields.iter().any(of_a_stock) {
            *sent.entry(key(request)).or_default() += 1;
        }
    }
    sent
}

/// The first day of each of a stock's histories that the requests are for, in the order they were sent.
fn histories(requests: &[Received]) -> Vec<(String, String)> {
    let of_a_stock = requests.iter().filter(|request| request.method() == HISTORIES);
    let fields = of_a_stock.map(|request| {
        let find = |is: fn(&&String) -> bool| request.fields.iter().find(is).cloned();
        (
            find(|field| field.starts_with("sh.") || field.starts_with("sz.")).unwrap(),
            find(|field| parse_iso(field).is_some()).unwrap(),
        )
    });
    fields
        .filter(|(code, _)| code.starts_with("sh.6") || code.starts_with("sz."))
        .collect()
}

fn about<'a>(sent: &'a BTreeMap<String, usize>, method: &str) -> Vec<&'a str> {
    let of = |key: &&String| key.split(' ').next() == Some(method);
    sent.keys().filter(of).map(String::as_str).collect()
}

fn so_far(exchange: &Exchange) -> usize {
    exchange.server.requests().len()
}

#[test]
fn the_earlier_years_come_five_at_a_time_from_the_newest_back_and_make_the_build_of_all() {
    let exchange = Exchange::of(over_years());
    for scope in [index_and_list(), list(), Scope::every_stock()] {
        let home = built(&exchange, &scope, DAYS - 1);
        let (from, base) = (so_far(&exchange), home.store().id());
        let pieces = exchange.backfill(&home, DAYS - 1);
        assert_same(
            &home,
            &Home::built(&exchange.market, &scope, 0..DAYS).holds(),
            &format!("{scope:?}"),
        );
        let years: Vec<(i32, i32)> = pieces.iter().map(|p| (year_of(p.first), year_of(p.last))).collect();
        assert_eq!(
            years,
            [(2020, 2024), (2015, 2019), (2010, 2014), (2006, 2009)],
            "{scope:?}"
        );
        assert_eq!(
            pieces.iter().map(|p| p.version).collect::<Vec<_>>(),
            [1, 2, 3, 4].map(|n| base + n)
        );
        assert_eq!(pieces.iter().map(|p| p.days).sum::<usize>(), DAYS - 2);
        assert_eq!(pieces[3].stocks, home.store().codes().len());
        assert!(
            wq_store::read_check(&home.root, base + 4).unwrap().is_some(),
            "the last piece is checked"
        );
        // each stock's factors were asked for once in all, by the build or with its first days
        let factors = about(&sent(&exchange, from), FACTOR_TABLES).len();
        let new = home.store().codes().len()
            - Home::built(&exchange.market, &scope, DAYS - 2..DAYS)
                .store()
                .codes()
                .len();
        assert_eq!(factors, new, "{scope:?}");
        let requests = so_far(&exchange) - from;
        assert_eq!(
            pieces.iter().map(|p| p.requests as usize).sum::<usize>(),
            requests - 1,
            "all but the logout"
        );
    }
}

/// Where a backfill is stopped: at a step of each kind, in the first piece and in a later one.
const STOPS: [(&str, i32, usize); 8] = [
    ("build_indexes", 2020, 3),
    ("build_stocks", 2020, 4),
    ("build_factors", 2020, 4),
    ("build_merge", 2020, 3),
    ("build_commit", 2020, 1),
    ("build_stocks", 2010, 2),
    ("build_factors", 2010, 6),
    ("build_commit", 2006, 1),
];

#[test]
fn a_backfill_stopped_anywhere_keeps_its_pieces_and_asks_for_nothing_twice() {
    let exchange = Exchange::of(over_years());
    let whole = Home::built(&exchange.market, &index_and_list(), 0..DAYS).holds();
    for (stage, year, n) in STOPS {
        let home = built(&exchange, &index_and_list(), DAYS - 1);
        let (from, base) = (so_far(&exchange), home.store().id());
        let how = format!("stopped at {stage} of {year}");
        let (pieces, done) = exchange.backfill_for(&home, (0, DAYS - 1), StopsAt::new(stage, year, n));
        assert!(matches!(done, Err(Failure::Stopped)), "{how}: {done:?}");
        assert_eq!(pieces.len() as i32, (2020 - year + 4) / 5, "{how}");
        assert_eq!(home.store().id(), base + pieces.len() as u64, "{how}");
        let mut before = exchange.server.requests();
        before.retain(|request| request.method() != "logout");
        let cut_off = key(before.last().unwrap());
        exchange.backfill(&home, DAYS - 1);
        assert_same(&home, &whole, &how);
        let asked = sent(&exchange, from);
        // but a day without events, which may still get one, and the request it was stopped in
        let may_be = |key: &String| key.starts_with(EVENTS) || *key == cut_off;
        let twice: Vec<_> = asked.iter().filter(|(key, n)| **n > 1 && !may_be(key)).collect();
        assert!(twice.is_empty(), "{how}: {twice:?}");
    }
}

/// The updates bring events of stocks whose factors are there, new members, and a later last day for the stocks that
/// only the earlier years have: 000030.SZ is still listed, 600040.SH has an event on the first day after its table and
/// is delisted later, 600070.SH was delisted long before the updates.
#[test]
fn a_backfill_gone_on_with_after_updates_misses_none_of_their_events_and_days() {
    let mut market = over_years();
    let gone = market.stocks.iter_mut().find(|stock| stock.code == "600040.SH");
    let gone = gone.unwrap();
    gone.events.push(T + 1);
    gone.delisted = Some(T + 5);
    let exchange = Exchange::of(market);
    let whole = Home::built(&exchange.market, &index_and_list(), 0..DAYS).holds();
    let days = &exchange.market.days;
    let factors = |stock: &Stock| Query::adjust_factor(&theirs(stock.code), "1990-12-19", &iso(days[DAYS - 1]));
    let mut again = Vec::new();
    for (stage, year, n) in [
        ("build_stocks", 2015, 6),
        ("build_merge", 2015, 3),
        ("build_merge", 2010, 3),
        ("build_merge", 2006, 3),
    ] {
        let how = format!("stopped at {stage} of {year}");
        let began = so_far(&exchange);
        let home = built(&exchange, &index_and_list(), T);
        let (_, done) = exchange.backfill_for(&home, (0, T), StopsAt::new(stage, year, n));
        assert!(matches!(done, Err(Failure::Stopped)), "{how}: {done:?}");
        let mut had = histories(&exchange.server.requests()[began..]);
        if stage == "build_stocks" {
            had.pop(); // it was stopped in that one
        }
        let before = home.store().codes().to_vec();
        for t in T + 1..DAYS {
            exchange.update(&home, t);
        }
        let mut came = home.store().codes().to_vec();
        came.retain(|code| !before.contains(code)); // the version has some of their days now
        let files = RawCache::in_data_dir(&home.root);
        let kept = |stock: &Stock| files.ends(&factors(stock)).into_iter().next();
        let stocks = &exchange.market.stocks;
        let kept: BTreeMap<&str, Option<String>> = stocks.iter().map(|stock| (stock.code, kept(stock))).collect();
        let from = so_far(&exchange);
        exchange.backfill(&home, DAYS - 1);
        assert_same(&home, &whole, &how);
        let issues = home.store().issues().unwrap();
        let twice = issues.iter().find(|issue| issue.kind == "duplicate_row");
        assert!(twice.is_none(), "{how}: {twice:?}");
        for (code, first) in histories(&exchange.server.requests()[from..]) {
            let stock = stocks.iter().find(|stock| theirs(stock.code) == code).unwrap();
            let delisted = stock.delisted.map_or(i32::MAX, |t| days[t]);
            assert!(parse_iso(&first).unwrap() <= delisted, "{how}: {code} from {first}");
            let again = had.contains(&(code.clone(), first.clone()));
            assert!(
                !again || came.contains(&stock.code.to_string()),
                "{how}: {code} from {first}"
            );
        }
        let asked = sent(&exchange, from);
        for stock in stocks {
            let mut tables = about(&asked, FACTOR_TABLES).into_iter();
            let asked = tables.any(|key| key.contains(&theirs(stock.code)));
            if let Some(as_of) = kept[stock.code].as_ref().filter(|_| asked) {
                assert!(
                    stock.events.iter().any(|&t| iso(days[t]) > *as_of),
                    "{how}: {}",
                    stock.code
                );
                again.push(stock.code);
            }
        }
    }
    assert!(again.contains(&"600040.SH"), "{again:?}");
}

/// 600060.SH has an event on day 18, of which only that day's answer tells.
#[test]
fn a_day_whose_events_are_not_known_is_never_one_without_an_event() {
    let exchange = Exchange::of(over_years());
    let whole = Home::built(&exchange.market, &index_and_list(), 0..DAYS).holds();
    type Damage = fn(&std::path::Path);
    let damages: [(&str, Damage); 2] = [
        ("gone", |file| fs::remove_file(file).unwrap()),
        ("cut short", |file| {
            let bytes = fs::read(file).unwrap();
            fs::write(file, &bytes[..bytes.len() - 1]).unwrap();
        }),
    ];
    for (how, damage) in damages {
        let home = built(&exchange, &index_and_list(), T);
        (T + 1..DAYS).for_each(|t| drop(exchange.update(&home, t)));
        let files = RawCache::in_data_dir(&home.root);
        let mut damaged = 0;
        for day in &exchange.market.days[T + 1..] {
            let file = files.path(&Query::daily_adjust_factor(&iso(*day)));
            if file.is_file() {
                damage(&file);
                damaged += 1;
            }
        }
        assert!(damaged > 0, "{how}");
        exchange.backfill(&home, DAYS - 1);
        assert_same(&home, &whole, how);
    }
}

/// The list's two factor tables cost less than the events of six days, and more than those of one. Another stock has
/// an event on each day since the tables.
#[test]
fn days_whose_events_are_not_known_are_asked_about_where_that_costs_less_than_the_factor_tables() {
    let mut market = over_years();
    let other = market.stocks.iter_mut().find(|stock| stock.code == "600050.SH");
    other.unwrap().events = (T..DAYS).collect();
    let exchange = Exchange::of(market);
    let days = &exchange.market.days;
    for (unknown, tables, events) in [(DAYS - 1..DAYS, 0, 1), (T + 1..DAYS, 2, 0)] {
        let home = built(&exchange, &list(), T);
        let files = RawCache::in_data_dir(&home.root);
        (T + 1..DAYS).for_each(|t| drop(exchange.update(&home, t)));
        for t in unknown.clone() {
            fs::remove_file(files.path(&Query::daily_adjust_factor(&iso(days[t])))).unwrap();
        }
        let from = so_far(&exchange);
        exchange.backfill(&home, DAYS - 1);
        let sent = sent(&exchange, from);
        let asked = (about(&sent, FACTOR_TABLES).len(), about(&sent, EVENTS).len());
        assert_eq!(asked, (tables, events), "not known: {unknown:?}");
    }
}

/// 600060.SH goes ex on day 18. An update of that day downloaded its factor table and was cut short before its version
/// was the data's.
#[test]
fn a_factor_table_of_a_later_day_than_the_data_s_last_is_not_used() {
    let exchange = Exchange::of(over_years());
    let home = built(&exchange, &index_and_list(), T);
    let manifest = fs::read(home.root.join("manifest.json")).unwrap();
    exchange.update(&home, T + 1);
    fs::write(home.root.join("manifest.json"), manifest).unwrap();
    exchange.backfill(&home, T);
    assert_same(
        &home,
        &Home::built(&exchange.market, &index_and_list(), 0..T + 1).holds(),
        "after an update cut short",
    );
}

/// Asked for in the morning of day 17, months after the last trading day.
#[test]
fn the_factor_tables_of_a_build_serve_a_backfill_whatever_day_it_was_asked_for() {
    let exchange = Exchange::of(over_years());
    let home = Home::empty(&exchange.market);
    let done = exchange.build_for(&home, T, &Scope::every_stock(), quiet());
    assert_eq!(done.unwrap().version, Some(1));
    let from = so_far(&exchange);
    exchange.backfill(&home, T);
    let again = sent(&exchange, from);
    let built = Home::built(&exchange.market, &Scope::every_stock(), T - 1..T);
    let held = built.store().codes().to_vec();
    for key in about(&again, FACTOR_TABLES) {
        assert!(!held.iter().any(|code| key.contains(&theirs(code))), "{key}");
    }
}

/// The two stocks of the list have no row for the days of 2015 to 2019.
#[test]
fn years_without_any_row_do_not_end_a_backfill() {
    let mut market = over_years();
    let empty: Vec<usize> = (0..DAYS)
        .filter(|&t| (2015..2020).contains(&year_of(market.days[t])))
        .collect();
    for stock in market.stocks.iter_mut().filter(|stock| stock.code.starts_with("300")) {
        stock.absent.extend(&empty);
    }
    let exchange = Exchange::of(market);
    let home = built(&exchange, &list(), DAYS - 1);
    let pieces = exchange.backfill(&home, DAYS - 1);
    assert_same(
        &home,
        &Home::built(&exchange.market, &list(), 0..DAYS).holds(),
        "with a hole",
    );
    let years: Vec<(i32, i32)> = pieces.iter().map(|p| (year_of(p.first), year_of(p.last))).collect();
    assert_eq!(years, [(2020, 2024), (2010, 2019), (2006, 2009)]);

    // stopped after the hole and gone on with, it does not ask about the hole again
    let home = built(&exchange, &list(), DAYS - 1);
    let from = so_far(&exchange);
    let (_, done) = exchange.backfill_for(&home, (0, DAYS - 1), StopsAt::new("build_merge", 2010, 1));
    assert!(matches!(done, Err(Failure::Stopped)), "{done:?}");
    exchange.backfill(&home, DAYS - 1);
    let mut twice = sent(&exchange, from);
    twice.retain(|key, n| *n > 1 && !key.starts_with(EVENTS));
    assert!(twice.is_empty(), "{twice:?}");
}

#[test]
fn a_mistake_in_the_overrides_file_is_found_before_anything_is_asked() {
    let exchange = Exchange::of(over_years());
    let home = built(&exchange, &list(), DAYS - 1);
    fs::create_dir_all(home.root.join("overrides")).unwrap();
    fs::write(home.root.join("overrides/delisting.toml"), "no toml").unwrap();
    let from = so_far(&exchange);
    let (pieces, refused) = exchange.backfill_for(&home, (0, DAYS - 1), quiet());
    assert!(matches!(refused, Err(Failure::Merge(_))), "{refused:?}");
    assert_eq!((pieces.len(), so_far(&exchange)), (0, from));
}

/// A piece ends on 2014-12-22. The members change the day before that, on it or on the next one, 2015-01-05, once or
/// again in January; a build of all asks for the lists of the first trading day of December and of January alone.
#[test]
fn a_change_of_members_around_the_end_of_a_piece_counts_from_the_day_it_does_in_a_build_of_all() {
    let list = |more: &[&'static str]| [&["600010.SH", "600020.SH", "600030.SH"][..], more].concat();
    for (change, again) in [(8, false), (8, true), (9, false), (9, true), (10, false)] {
        let mut market = over_years();
        for (t, day) in [
            (7, "2014-12-01"),
            (8, "2014-12-19"),
            (9, "2014-12-22"),
            (10, "2015-01-05"),
        ] {
            market.days[t] = parse_iso(day).unwrap();
        }
        market.lists = vec![(0, list(&["600040.SH"])), (change, list(&["000020.SZ"]))];
        market.lists.extend(again.then(|| (10, list(&["600050.SH"]))));
        let exchange = Exchange::of(market);
        let whole = Home::empty(&exchange.market);
        let evening = exchange.evening(DAYS - 1);
        let done = exchange.build_at(&whole, evening, &asked(20, &index()), quiet());
        assert_eq!(done.unwrap().version, Some(1));
        let home = built(&exchange, &index(), DAYS - 1);
        exchange.backfill(&home, DAYS - 1);
        assert_same(&home, &whole.holds(), &format!("on day {change}, again: {again}"));
    }
}

/// The version begins on 2024-12-23, after a list dated the week before in which 000020.SZ takes the place of
/// 600040.SH. A build of all the days asks for the lists of 12-02 and 01-02, the later one dated that day: it knows of
/// the change from January on, the version from the date of the list of its first day.
#[test]
fn a_change_in_the_month_a_version_begins_counts_from_the_date_of_the_list_of_its_first_day() {
    let mut market = over_years();
    for (t, day) in [
        (19, "2024-12-02"),
        (20, "2024-12-16"),
        (21, "2024-12-23"),
        (22, "2025-01-02"),
        (23, "2025-12-22"),
    ] {
        market.days[t] = parse_iso(day).unwrap();
    }
    market.lists = vec![
        (0, vec!["600010.SH", "600040.SH"]),
        (20, vec!["600010.SH", "000020.SZ"]),
        (22, vec!["600010.SH", "000020.SZ"]),
    ];
    let first = iso(market.days[0]);
    let exchange = Exchange::of(market);
    let whole = Home::empty(&exchange.market);
    let evening = exchange.evening(DAYS - 1);
    let done = exchange.build_at(&whole, evening, &asked(20, &index()), quiet());
    assert_eq!(done.unwrap().version, Some(1));
    let home = built(&exchange, &index(), DAYS - 1);
    assert_eq!(home.span(), (21, 23));
    exchange.backfill(&home, DAYS - 1);
    let spans = |leaves: &str, comes: &str| {
        [
            format!("000020.SZ {comes} 2025-12-22"),
            format!("600010.SH {first} 2025-12-22"),
            format!("600040.SH {first} {leaves}"),
        ]
    };
    assert_eq!(members(&home.store()), spans("2024-12-02", "2024-12-16"));
    assert_eq!(members(&whole.store()), spans("2024-12-23", "2025-01-02"));
    let mut others = whole.holds();
    others.insert("members".into(), home.holds()["members"].clone());
    assert_same(&home, &others, "all but the members");
}

/// Of every stock there are earlier years than of the index.
#[test]
fn an_index_that_begins_within_the_years_is_there_as_a_build_of_all_has_it() {
    let mut market = over_years();
    market.lists[0].0 = 7;
    market.unindexed = (0..5).collect();
    let exchange = Exchange::of(market);
    let every = Scope::every_stock();
    let home = built(&exchange, &every, DAYS - 1);
    exchange.backfill(&home, DAYS - 1);
    assert_same(
        &home,
        &Home::built(&exchange.market, &every, 0..DAYS).holds(),
        "begins later",
    );
}

/// Refused as the third piece begins.
#[test]
fn index_bars_with_other_fields_cost_no_stock_s_answer() {
    let misnamed = Exchange::of(Market {
        misnamed: parse_iso("2015-01-01"),
        ..over_years()
    });
    let home = built(&misnamed, &index_and_list(), DAYS - 1);
    let (pieces, done) = misnamed.backfill_for(&home, (0, DAYS - 1), quiet());
    assert!(matches!(done, Err(Failure::Rejected(_))), "{done:?}");
    assert_eq!(pieces.len(), 2);
    let had = sent(&misnamed, 0);
    let exchange = Exchange::of(over_years());
    assert_eq!(exchange.backfill(&home, DAYS - 1).len(), 2);
    let now = sent(&exchange, 0);
    let again: Vec<_> = about(&now, FACTOR_TABLES)
        .into_iter()
        .filter(|key| had.contains_key(*key))
        .collect();
    assert!(again.is_empty(), "{again:?}");
}

#[test]
fn a_backfill_goes_back_to_the_day_asked_for_and_then_asks_for_nothing() {
    let exchange = Exchange::of(over_years());
    let home = built(&exchange, &index_and_list(), DAYS - 1);
    let (pieces, done) = exchange.backfill_for(&home, (9, DAYS - 1), quiet());
    done.unwrap();
    assert_eq!((pieces.len(), home.span()), (3, (9, DAYS - 1)));
    let from = so_far(&exchange);
    let (pieces, done) = exchange.backfill_for(&home, (9, DAYS - 1), quiet());
    done.unwrap();
    assert_eq!((pieces.len(), so_far(&exchange)), (0, from));
}

#[test]
fn a_backfill_says_which_years_it_is_at_and_its_share_never_goes_back() {
    let exchange = Exchange::of(over_years());
    let home = built(&exchange, &index_and_list(), DAYS - 1);
    let watch = quiet();
    let (_, done) = exchange.backfill_for(&home, (0, DAYS - 1), Arc::clone(&watch) as _);
    done.unwrap();
    let steps = watch.steps.lock().unwrap();
    assert!(steps.windows(2).all(|pair| pair[0].fraction <= pair[1].fraction));
    let last = steps.last().unwrap();
    assert!((last.fraction - 1.0).abs() < 1e-9, "{last:?}");
    let mut years: Vec<_> = steps[1..]
        .iter()
        .map(|step| step.params["first_year"].as_i64().unwrap())
        .collect();
    years.dedup();
    assert_eq!(years, [2020, 2015, 2010, 2006]);
    let commits = steps
        .iter()
        .filter(|step| step.stage == "build_commit" && step.fraction > 0.0);
    let shares: Vec<f64> = commits.map(|step| step.fraction).collect();
    assert!(
        shares[1] < 0.5,
        "the first of four pieces is not most of it: {shares:?}"
    );
}

/// Members come and go, a stock is listed and one delisted on the way: ahead is told how many there are of a scope from
/// a day on, and says how many histories and factor tables the backfill then asks for.
#[test]
fn a_backfill_asks_for_what_its_pieces_say_ahead() {
    let exchange = Exchange::of(over_years());
    let market = &exchange.market;
    for scope in [index(), Scope::every_stock(), list()] {
        let holds = |t: usize, code: &str| match scope.indexes.is_empty() {
            true => scope.all || scope.stocks.iter().any(|stock| stock == code),
            false => {
                let list = market.lists.iter().rfind(|(since, _)| *since <= t);
                list.unwrap().1.contains(&code)
            }
        };
        let place = |day: i32| market.days.partition_point(|&of| of < day);
        let since = |day: i32| -> Vec<&Stock> {
            let there = |stock: &&Stock| (place(day)..DAYS).any(|t| holds(t, stock.code) && stock.is_listed(t));
            market.stocks.iter().filter(there).collect()
        };
        let home = built(&exchange, &scope, DAYS - 1);
        let held = home.store().calendar().len();
        let pieces = ahead(market.days[0], market.days[DAYS - held - 1], held, |from, last| {
            let of_the_piece = |stock: &&Stock| (place(from)..place(last + 1)).any(|t| stock.is_listed(t));
            let now = since(from).into_iter().filter(of_the_piece).count();
            (now, since(from).len() - since(last + 1).len())
        });
        let from = so_far(&exchange);
        let made = exchange.backfill(&home, DAYS - 1);
        assert_eq!(pieces.len(), made.len());
        let sent = sent(&exchange, from);
        let expected = |of: fn(&Size) -> usize| pieces.iter().map(of).sum::<usize>();
        assert_eq!(
            about(&sent, HISTORIES).len(),
            expected(|piece| piece.stocks),
            "{scope:?}"
        );
        assert_eq!(
            about(&sent, FACTOR_TABLES).len(),
            expected(|piece| piece.new),
            "{scope:?}"
        );
    }
}
