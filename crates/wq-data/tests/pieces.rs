//! Data that comes in pieces is the data of one build: a build of the last days and the earlier ones after it, a scope
//! made wider, updates that bring new members and their history hold what a build of all the days and the whole scope
//! holds. Each piece asks a small BaoStock (Market) for the stocks and days the merge names, and gets no other row.

mod market;

use std::collections::BTreeMap;
use std::fs;

use serde_json::{Value, json};
use wq_data::merge::{self, Histories, MergeError, RawInput, Refill, Stop};
use wq_source::Table;
use wq_store::date::{iso, parse_iso};
use wq_store::read_version;
use wq_store::scope::Scope;

use market::*;
/// Built from each day on, the days before it added in two merges.
#[test]
fn earlier_days_added_to_a_build_make_the_build_of_all() {
    let market = market();
    let whole = Home::built(&market, &index_and_list(), 0..DAYS).holds();
    for cut in 1..DAYS {
        let home = Home::built(&market, &index_and_list(), cut..DAYS);
        home.backfill(cut / 2);
        if cut > 1 {
            home.backfill(0);
        }
        assert_same(&home, &whole, &format!("days {cut} on, then {} on, then all", cut / 2));
    }
}

/// The list's stocks from a day on, the index's from a later one, then both from the first. On the twelfth day the list
/// has no row: it is a trading day all the same.
#[test]
fn a_scope_made_wider_holds_what_a_build_of_it_does() {
    let market = market();
    let whole = Home::built(&market, &index_and_list(), 0..DAYS).holds();
    for cut in 1..DAYS {
        let home = Home::built(&market, &list(), cut / 2..DAYS);
        home.extend(&index(), cut);
        if cut > 1 {
            home.backfill(0);
        }
        home.extend(&index(), 0);
        let how = format!("the list from day {}, the index from day {cut}, then all", cut / 2);
        assert_same(&home, &whole, &how);
    }
}

/// One day after the other, each with the history of the members it brings.
#[test]
fn updates_and_the_history_of_new_members_make_the_build_of_all_days() {
    let market = market();
    let whole = Home::built(&market, &index_and_list(), 0..DAYS).holds();
    let home = Home::built(&market, &index_and_list(), 0..1);
    (1..DAYS).for_each(|day| home.update(day));
    assert_same(&home, &whole, "day by day");
}

/// Twenty years of a trading day or two, most of which a merge leaves as they were. Among the stocks are some that only
/// the first years have, new ones, long suspended ones and events. Each day comes with an update of its own; one among
/// the years comes last (the only one of its year or not); all is derived anew, also for a stock long gone that the
/// overrides file tells of.
#[test]
fn a_change_of_some_years_makes_the_build_of_all() {
    let market = over_years();
    let scope = index_and_list();
    let by_day = |market| {
        let home = Home::built(market, &scope, 0..1);
        (1..DAYS).for_each(|day| home.update(day));
        home
    };
    let whole = Home::built(&market, &scope, 0..DAYS).holds();
    let home = by_day(&market);
    assert_same(&home, &whole, "day by day");
    home.rederive();
    assert_same(&home, &whole, "derived anew");
    for late in [8, 10, 12, 16] {
        let home = Home::built(&market, &scope, (0..DAYS).filter(|day| *day != late));
        let snapshots = [(market.days[late], market.read(late))].into();
        home.merge(
            &[late],
            RawInput {
                snapshots,
                ..RawInput::default()
            },
        );
        assert_same(&home, &whole, &format!("day {late} at last"));
    }
    let delisted = OVERRIDES.replace("600040.SH", "600070.SH");
    override_with(&home, &delisted);
    home.rederive();
    let told = Home::empty(&market);
    override_with(&told, &delisted);
    told.build(&scope, 0..DAYS);
    assert_ne!(told.holds(), whole);
    assert_same(&home, &told.holds(), "other overrides");
}

/// 000010.SZ is listed on the eighth day, the first of its year.
#[test]
fn a_new_stock_changes_no_file_of_the_years_before() {
    let market = over_years();
    let home = Home::built(&market, &Scope::every_stock(), 0..7);
    let before = home.store().doc().grid.clone();
    home.update_alone(7);
    let store = home.store();
    assert_eq!(store.codes().last().map(String::as_str), Some("000010.SZ"));
    for (field, grid) in &store.doc().grid {
        let blocks = &before[field].blocks;
        assert_eq!(&grid.blocks[..blocks.len()], &blocks[..], "{field}");
        assert_eq!(grid.blocks.len(), blocks.len() + 1);
    }
}

/// A list's updates read its stocks' histories. On the twelfth day neither has a row.
#[test]
fn updates_of_a_list_by_stock_make_the_build_of_all_days() {
    let market = market();
    let whole = Home::built(&market, &list(), 0..DAYS).holds();
    for ends in [&[4, DAYS - 1][..], &[10, 12, DAYS - 1]] {
        let home = Home::built(&market, &list(), 0..2);
        for &last in ends {
            home.update_by_stock(&["300010.SZ", "300020.SZ"], last);
        }
        assert_same(&home, &whole, &format!("updates up to {ends:?}"));
    }
}

/// Updates cut short before the history of the member they brought on day 14: the last one fetches it too, whatever was
/// done to the data in between. Earlier days are added with every stock's whole history, the new member's among them.
#[test]
fn members_whose_history_was_left_out_get_it_with_a_later_update() {
    let market = market();
    let whole = Home::built(&market, &index_and_list(), 0..DAYS).holds();
    type Change = fn(&Home);
    let between: [(&str, Change, Option<usize>); 5] = [
        ("nothing", |_| {}, Some(13)),
        ("derived anew", |home| home.rederive(), Some(13)),
        ("a day filled again", |home| home.refill(), Some(13)),
        ("a wider scope", |home| home.extend(&list(), 3), Some(13)),
        ("earlier days", |home| home.backfill(0), None),
    ];
    for (what, change, lacks) in between {
        let home = Home::built(&market, &index(), 3..5);
        (5..14).for_each(|day| home.update_alone(day));
        assert_eq!(home.lacks_since(), None, "{what}");
        (14..17).for_each(|day| home.update_alone(day));
        change(&home);
        assert_eq!(home.lacks_since(), lacks, "{what}");
        (17..DAYS - 1).for_each(|day| home.update_alone(day));
        assert_eq!(home.lacks_since(), lacks, "{what}");
        home.update(DAYS - 1);
        assert_eq!(home.lacks_since(), None, "{what}");
        if home.span().0 > 0 {
            home.backfill(0);
        }
        if what != "a wider scope" {
            home.extend(&list(), 0);
        }
        assert_same(&home, &whole, what);
    }
}

/// 600060.SH joins on day 14, and BaoStock has no row of it before: the data lacks nothing more once it was asked for.
#[test]
fn members_without_a_history_are_asked_for_once() {
    let mut market = market();
    let late = market.stocks.iter_mut().find(|stock| stock.code == "600060.SH");
    late.unwrap().absent = (0..14).collect();
    let home = Home::built(&market, &index(), 9..14);
    home.update_alone(14);
    assert_eq!(home.lacks_since(), Some(13));
    home.join();
    assert_eq!(home.lacks_since(), None);
    assert_eq!(told(&home)[1], json!({ "count": 0 }));
    let version = home.store().id();
    home.join();
    assert_eq!(home.store().id(), version);
}

/// Members of December alone and of some days of January: one update over both months knows of them from the lists of
/// the first trading day of January and of its own last day.
#[test]
fn an_update_over_the_end_of_a_month_knows_its_members() {
    let market = Market {
        lists: vec![
            (0, vec!["600010.SH", "600040.SH"]),
            (9, vec!["600010.SH", "600060.SH"]),
            (18, vec!["600010.SH", "600040.SH", "000030.SZ"]),
        ],
        ..market()
    };
    let whole = Home::built(&market, &index(), 0..DAYS).holds();
    let home = Home::built(&market, &index(), 0..5);
    home.update(DAYS - 1);
    assert_same(&home, &whole, "one update");
}

/// Two more ways at once: the index from each day on, its earlier days, the list, then an update.
#[test]
fn an_update_after_the_pieces_makes_the_build_of_all_days() {
    let market = market();
    let whole = Home::built(&market, &index_and_list(), 0..DAYS).holds();
    for cut in 1..DAYS - 1 {
        let home = Home::built(&market, &index(), cut..DAYS - 1);
        home.backfill(0);
        home.extend(&list(), 0);
        home.update(DAYS - 1);
        assert_same(
            &home,
            &whole,
            &format!("the index from day {cut}, all days, the list, the last day"),
        );
    }
}

/// The lists name some six stocks each, where 沪深300 has 300: each list is told of once, on the day it counts from,
/// however often it is read.
#[test]
fn a_list_of_the_wrong_size_is_told_the_same_however_the_data_came() {
    let market = monthly();
    let expected = [0, 9, 18].map(|t| iso(market.days[t]));
    let whole = Home::built(&market, &index(), 0..DAYS);
    let daily = Home::built(&market, &index(), 0..1);
    (1..DAYS).for_each(|day| daily.update(day));
    let pieces = Home::built(&market, &index(), 12..20);
    pieces.backfill(6);
    pieces.backfill(0);
    pieces.update(DAYS - 1);
    for (home, how) in [(whole, "one build"), (daily, "day by day"), (pieces, "in pieces")] {
        let mut issues = home.store().issues().unwrap();
        issues.retain(|issue| issue.kind == "member_count_off");
        let days: Vec<String> = issues.into_iter().map(|issue| issue.date).collect();
        assert_eq!(days, expected, "{how}");
    }
}

/// BaoStock gives an empty member list as of some days, some of them with a change of the index, but not as of every
/// day that a list is the newest of. Updates that bring new members first and their history with a later one are
/// updates cut short.
#[test]
fn an_empty_member_list_changes_nothing_once_the_next_one_is_there() {
    let whole = |scope: &Scope| Home::built(&market(), scope, 0..DAYS).holds();
    let lacking = |unlisted: &[usize]| Market {
        unlisted: unlisted.to_vec(),
        ..market()
    };
    let daily = lacking(&[4, 7, 8, 9, 14, 15, 18, 20, 21]);
    let (one, late) = (
        || Home::built(&daily, &index(), 0..1),
        Home::built(&daily, &index(), 0..1),
    );
    let home = one();
    (1..DAYS).for_each(|day| home.update(day));
    assert_same(&home, &whole(&index()), "day by day");
    assert_eq!(unlisted(&home), [], "each day has its list by now");

    (1..DAYS).for_each(|day| late.update_alone(day));
    late.join();
    assert_same(&late, &whole(&index()), "day by day, the new members' history last");

    let several = lacking(&[16]);
    let home = Home::built(&several, &index(), 0..14);
    home.update(16);
    assert_eq!(unlisted(&home), [(14, 16, true)]);
    home.update(17); // its list is dated day 14
    let whole_until = Home::built(&market(), &index(), 0..18).holds();
    assert_same(&home, &whole_until, "three days at once, the last without a list");

    let wider = Home::built(&daily, &list(), 0..1);
    (1..DAYS).for_each(|day| wider.update(day));
    wider.extend(&index(), 0);
    assert_same(&wider, &whole(&index_and_list()), "the index after the days");

    let first = lacking(&[11, 12, 20, 21]);
    let home = Home::built(&first, &index(), 12..20);
    home.backfill(6);
    home.backfill(0);
    home.update(21);
    home.update(DAYS - 1);
    assert_same(
        &home,
        &whole(&index()),
        "earlier days before a version without a list on its first",
    );
}

/// The first day, the last and whether the days have the members of an earlier list, of each row that tells of days
/// without a usable one.
fn unlisted(home: &Home) -> Vec<(usize, usize, bool)> {
    let place = |day: &str| home.market.days.binary_search(&parse_iso(day).unwrap()).unwrap();
    let mut rows = home.store().issues().unwrap();
    rows.retain(|issue| issue.kind == "members_unusable");
    let read = |detail: &str| serde_json::from_str::<Value>(detail).unwrap();
    let rows = rows
        .iter()
        .map(|row| (place(&row.date), read(row.detail.as_ref().unwrap())));
    rows.map(|(first, detail)| (first, place(detail["last"].as_str().unwrap()), detail["kept"] == true))
        .collect()
}

/// The lists as of days 12 and 13 are empty. The version begins on day 13, the next list is dated day 14; the days
/// brought last have lists as of days 6 and 7, so nothing is sure from day 8 on.
#[test]
fn days_without_a_list_stay_one_row_as_earlier_days_are_brought() {
    let lacking = Market {
        unlisted: vec![12, 13],
        ..market()
    };
    let home = Home::built(&lacking, &index(), [13, 14, 15, 16, 17, 18, 19]);
    let first = unlisted(&home);
    home.backfill(12);
    let second = unlisted(&home);
    home.backfill(6);
    let third = unlisted(&home);
    assert_eq!(
        [first, second, third],
        [[(13, 13, false)], [(12, 13, false)], [(8, 13, true)]]
    );
}

/// 600060.SH is in 沪深300 since day 14, which is known on day 16 only; 300010.SZ is in 中证500 since day 15.
#[test]
fn a_new_member_known_of_late_gets_its_history_beside_one_of_another_index() {
    let lacking = Market {
        unlisted: vec![14, 15],
        ..market()
    };
    let home = Home::built(&lacking, &scope(&[CSI300, "000905.SH"], &[]), 0..14);
    let other = |t: usize| {
        let row = [iso(lacking.days[t]), "sz.300010".into(), String::new()];
        let fields = ["updateDate", "code", "code_name"].map(str::to_string).to_vec();
        let list = Table {
            fields,
            rows: vec![row.to_vec()],
        };
        ("000905.SH".to_string(), [(lacking.days[t], list)].into())
    };
    let lacks = [14, 15, 16].map(|t| {
        let own = (CSI300.to_string(), lacking.lists([lacking.days[t]]));
        let raw = RawInput {
            snapshots: [(lacking.days[t], lacking.read(t))].into(),
            members: [own].into_iter().chain((t > 14).then(|| other(t))).collect(),
            ..RawInput::default()
        };
        home.merge(&[t], raw);
        home.lacks_since()
    });
    assert_eq!(lacks, [None, Some(14), Some(13)]);
}

/// 600060.SH becomes a member on day 14, whose list is empty; the next update has the lists of its three days, the last
/// of them empty again.
#[test]
fn a_member_since_a_day_that_had_no_list_gets_its_history_too() {
    let lacking = Market {
        unlisted: vec![14, 17],
        ..market()
    };
    let home = Home::built(&lacking, &index(), 0..14);
    home.update(14);
    let days = [15, 16, 17];
    let lists = lacking.lists(lacking.dates(&days));
    home.merge(
        &days,
        RawInput {
            snapshots: days.map(|t| (lacking.days[t], lacking.read(t))).into(),
            members: [(CSI300.to_string(), lists)].into(),
            ..RawInput::default()
        },
    );
    assert_eq!(home.lacks_since(), Some(13));
    home.join();
    assert_same(
        &home,
        &Home::built(&market(), &index(), 0..18).holds(),
        "three days with a list each",
    );
}

/// 沪深300 has its first list on January 4th 2006. The version begins before it, on it or after it.
#[test]
fn the_days_before_an_index_s_first_list_have_no_member_and_are_not_told_of() {
    let monday = parse_iso("2005-12-12").unwrap();
    let market = Market {
        days: (0..).filter(|d| d % 7 < 5).take(DAYS).map(|d| monday + d).collect(),
        lists: vec![(17, vec!["600010.SH", "600030.SH"])],
        ..market()
    };
    for begins in [10, 17, 19] {
        let home = Home::built(&market, &index_and_list(), begins..DAYS);
        home.backfill(5);
        home.backfill(0);
        let spans = ["600010.SH", "600030.SH"].map(|code| format!("{code} 2006-01-04 {}", iso(market.days[DAYS - 1])));
        assert_eq!(members(&home.store()), spans, "from {begins}");
        let issues = home.store().issues().unwrap();
        assert!(
            issues.iter().all(|issue| issue.kind != "members_unusable"),
            "from {begins}"
        );
    }
}

/// 600040.SH is out of the index on the third day alone. The list's one stock has its first row on the sixth:
/// a build of the list, or a backfill of it, asks for the days before too, and gets none.
#[test]
fn a_member_that_was_out_before_the_version_s_first_day_was_out_in_every_piece() {
    let late = Stock {
        listed: Some(5),
        ..stock("300010.SZ")
    };
    let market = Market {
        stocks: vec![stock("600010.SH"), stock("600040.SH"), late],
        lists: vec![
            (0, vec!["600010.SH", "600040.SH"]),
            (2, vec!["600010.SH"]),
            (3, vec!["600010.SH", "600040.SH"]),
        ],
        ..market()
    };
    let whole = Home::built(&market, &scope(&[CSI300], &["300010.SZ"]), 0..DAYS).holds();
    let list = scope(&[], &["300010.SZ"]);
    let built = Home::built(&market, &list, 0..DAYS);
    let filled = Home::built(&market, &list, 7..DAYS);
    filled.backfill(0);
    for (home, how) in [(built, "built"), (filled, "backfilled")] {
        assert_eq!(home.span().0, 5, "{how}");
        home.extend(&index(), 0);
        home.backfill(3);
        home.backfill(0);
        assert_same(&home, &whole, how);
    }
}

/// The merge the last version is from, as the version tells it.
fn told(home: &Home) -> Value {
    let doc = read_version(&home.root, home.store().id()).unwrap();
    json!([doc.reason.code, doc.reason.params, doc.source])
}

fn source(first: &str, last: &str) -> Value {
    json!({ "kind": "baostock", "source": "baostock@0.9.4", "first": first, "last": last })
}

fn source_on(base: u64, first: &str, last: &str) -> Value {
    let mut source = source(first, last);
    source["base_version"] = base.into();
    source
}

/// The list from 2026-01-02 to 01-07, the index from 01-06, then from the weekend before, whose Monday counts; the days
/// from 2025-12-30 on, of which the first has no row; the history of 600050.SH, a member again on 2026-01-08; a stock
/// delisted before, one listed on 2026-01-02.
#[test]
fn a_version_tells_what_its_merge_was_of() {
    let mut market = market();
    let late = market.stocks.iter_mut().find(|stock| stock.code == "600040.SH");
    late.unwrap().listed = Some(14);
    let home = Home::built(&market, &list(), 14..18);
    assert_eq!(
        told(&home),
        json!(["first_build", { "days": 4 }, source("2026-01-02", "2026-01-07")])
    );

    let years = |first: i32, days: i32| json!({ "first_year": first, "last_year": 2026, "days": days });
    let wider = |days: i32| {
        let mut params = years(2026, days);
        params["name"] = "更多".into();
        params
    };
    home.extend(&index(), 16);
    assert_eq!(
        told(&home),
        json!(["scope_extend", wider(2), source_on(1, "2026-01-06", "2026-01-07")])
    );
    let (store, saturday) = (home.store(), parse_iso("2026-01-03").unwrap());
    let more = (&index(), "更多");
    home.fill(
        Histories::widening(&store, more, saturday, (market.basic(), CLIENT)).unwrap(),
        17,
    );
    assert_eq!(
        told(&home),
        json!(["scope_extend", wider(1), source_on(2, "2026-01-05", "2026-01-05")])
    );
    let since = |home: &Home| {
        let scope = read_version(&home.root, home.store().id()).unwrap().scope.unwrap();
        scope.layers.into_iter().map(|layer| layer.since).collect::<Vec<_>>()
    };
    assert_eq!(since(&home), ["2026-01-05", "2026-01-02"]);

    home.backfill(11);
    assert_eq!(
        told(&home),
        json!([
            "history_backfill",
            years(2025, 2),
            source_on(3, "2025-12-31", "2026-01-01")
        ])
    );
    assert_eq!(since(&home), ["2026-01-05", "2025-12-31"]);

    home.update(18);
    assert_eq!(
        told(&home),
        json!(["members_joined", { "count": 1 }, source_on(5, "2026-01-05", "2026-01-07")])
    );

    home.extend(&scope(&[], &["600070.SH"]), 15);
    assert_eq!(
        told(&home),
        json!(["scope_extend", wider(0), source_on(6, "2026-01-05", "2026-01-08")])
    );
    home.extend(&scope(&[], &["600040.SH"]), 12);
    let mut whole = years(2025, 7);
    whole["name"] = "更多".into();
    assert_eq!(
        told(&home),
        json!(["scope_extend", whole, source_on(7, "2026-01-02", "2026-01-08")])
    );
}

/// Three stocks have rows from the version's first day on: 600040.SH, a member of the days before alone, and 000020.SZ
/// and 000030.SZ, suspended then, whose first bars come later.
#[test]
fn days_that_no_stock_has_a_row_for_are_not_added() {
    let mut market = market();
    market.stocks.iter_mut().for_each(|stock| stock.absent.extend(0..4));
    let home = Home::built(&market, &index(), 4..DAYS);
    let (store, days) = (home.store(), [0, 1, 2, 3]);
    let mut earlier = Histories::earlier(&store, &market.dates(&days), market.input(&days, 4)).unwrap();
    let mut later = Vec::new();
    for stock in earlier.stocks().to_vec() {
        let rows = market.history(&stock.code, stock.first, stock.last);
        earlier.stock(&stock.code, &rows).unwrap();
        later.extend((!rows.rows.is_empty()).then_some(stock.code));
    }
    assert_eq!(later, ["600040.SH", "000020.SZ", "000030.SZ"]);
    assert!(earlier.is_empty());
    let stopped = earlier.finish(&market.factors(DAYS - 1)).err();
    assert!(matches!(stopped, Some(MergeError::Stop(Stop::NoBars))), "{stopped:?}");
}

/// A closing price of the first day is changed: before the merges begin, and once a backfill has its histories. An
/// update is tested with every file, in tests/update.rs.
#[test]
fn no_merge_is_made_from_a_file_that_is_not_what_was_written() {
    let market = market();
    let home = Home::built(&market, &index(), 3..12);
    let store = home.store();
    let path = home.root.join(&store.doc().grid["close"].blocks[0].path);
    let earlier = || {
        let days = [0, 1, 2];
        Histories::earlier(&store, &market.dates(&days), market.input(&days, 3))
    };
    let backfill = earlier().unwrap();

    let mut bytes = fs::read(&path).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&path, bytes).unwrap();
    let every = Scope::every_stock();
    let widening = Histories::widening(&store, (&every, "更多"), market.days[3], (market.basic(), CLIENT));
    for (merge, refused) in [
        ("a backfill", earlier().err()),
        ("a backfill's end", backfill.finish(&BTreeMap::new()).err()),
        ("a wider scope", widening.err()),
        ("a refill", Refill::begin(&store, CLIENT, &[market.days[11]]).err()),
        ("a rederive", merge::rederive(&store).err()),
    ] {
        let Some(MergeError::Store(error)) = refused else {
            panic!("{merge}: {refused:?}");
        };
        assert_eq!(error.path(), Some(&*path), "{merge}: {error}");
    }
}
