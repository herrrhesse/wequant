//! The versions merges of days, histories, refills and rederives leave: how they are named, what they record of the
//! rows they drop and of the rules they were checked with, and what stops one before it writes anything. That the data
//! in them is right is told by hand in src/merge/ and src/derive/, and by the pieces that make one build (pieces.rs).

mod market;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde_json::Value;
use wq_data::merge::{self, Histories, KINDS, MergeError, Params, Plan, RawInput, Refill, Stop};
use wq_source::Table;
use wq_store::delistings;
use wq_store::issue_kinds::issue_level;
use wq_store::version::VERSION_FORMAT;
use wq_store::{Store, read_version};

use market::*;

fn json(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

/// The last list's stocks and the index's over the first ten days.
fn ten_days(market: &Market) -> Home<'_> {
    Home::built(market, &index_and_list(), 0..10)
}

/// The plan of an update of the market's days, without a member list.
fn planned(home: &Home, days: &[usize]) -> Result<Plan, MergeError> {
    let (market, store) = (home.market, home.store());
    let raw = RawInput {
        client: CLIENT.into(),
        snapshots: days.iter().map(|&t| (market.days[t], market.read(t))).collect(),
        stock_basic: Some(market.basic()),
        ..RawInput::default()
    };
    let params = Params {
        days: market.dates(days),
        factor_codes: Vec::new(),
    };
    merge::plan(&store, raw, &params)
}

/// The home's current version by role: every file and grid block with its sha256.
fn hashes(home: &Home) -> BTreeMap<String, String> {
    let doc = read_version(&home.root, home.store().id()).unwrap();
    let files = doc.files.iter().map(|(role, f)| (role.clone(), f.sha256.clone()));
    let blocks = doc.grid.iter().flat_map(|(field, grid)| {
        let block = move |b: &wq_store::version::BlockEntry| (format!("grid/{field}/{}", b.year), b.sha256.clone());
        grid.blocks.iter().map(block)
    });
    files.chain(blocks).collect()
}

#[test]
fn every_kind_of_the_flag_table_has_a_level() {
    let unknown: Vec<_> = KINDS.iter().map(|k| k.0).filter(|k| issue_level(k).is_none()).collect();
    assert!(unknown.is_empty(), "kinds without a level: {unknown:?}");
}

/// By its last day and a number that every version of that day takes the next of.
#[test]
fn a_version_is_named_by_the_last_day_of_its_data() {
    let market = market();
    let home = Home::built(&market, &list(), 0..5); // up to Friday 2025-12-19
    let name = || home.store().doc().name.clone();
    assert_eq!(name(), "20251219.1");
    home.refill();
    assert_eq!(name(), "20251219.2");
    home.update_alone(6);
    assert_eq!(name(), "20251223.1");
    home.rederive();
    assert_eq!(name(), "20251223.2");
    assert!(wq_store::validate(&home.root).ok());
}

/// A row dropped for its date or its code is recorded on a trading day of the version, whatever day it is about: its
/// own, else the last one before it, else the first.
#[test]
fn a_first_build_records_a_dropped_row_on_a_trading_day() {
    let mut market = market();
    // No stock has a row on the first of the days asked for, on Tuesday 2025-12-23 and on the last.
    (market.stocks.iter_mut()).for_each(|stock| stock.absent = vec![2, 6, 9]);
    for (what, date, code, recorded) in [
        ("no date", "2025/12/19", "sh.600010", "2025-12-25"),
        ("not published yet", "2025-12-26", "sz.300010", "2025-12-25"),
        ("another stock's", "2025-12-23", "sz.300010", "2025-12-23"),
        ("before the first day", "2025-12-17", "sz.300010", "2025-12-18"),
    ] {
        let days: Vec<usize> = (2..10).collect();
        let home = Home::empty(&market);
        let input = market.input(&days, 9);
        let mut build = Histories::first_build(&home.root, &index_and_list(), &market.dates(&days), input).unwrap();
        for stock in build.stocks().to_vec() {
            let mut rows = market.history(&stock.code, stock.first, stock.last);
            if stock.code == "600010.SH" {
                let mut odd = rows.rows[0].clone();
                (odd[0], odd[1]) = (date.into(), code.into());
                rows.rows.push(odd);
            }
            build.stock(&stock.code, &rows).unwrap();
        }
        merge::commit(&home.root, build.finish(&market.factors(9)).unwrap(), None).unwrap();
        let issues = home.store().issues().unwrap();
        let found = issues.iter().filter(|issue| issue.kind == "row_malformed");
        let found: Vec<_> = found.map(|i| (i.code.as_str(), i.date.as_str())).collect();
        assert_eq!(found, [("600010.SH", recorded)], "{what}");
        assert!(wq_store::validate(&home.root).ok(), "{what}");
    }
}

/// The days to build are a set: in another order and given twice they make the same version.
#[test]
fn a_first_build_takes_its_days_in_any_order() {
    let market = market();
    let home = Home::empty(&market);
    let days: Vec<usize> = (0..10).collect();
    let mut dates = market.dates(&days);
    dates.reverse();
    dates.extend(dates.clone());
    let build = Histories::first_build(&home.root, &index_and_list(), &dates, market.input(&days, 9)).unwrap();
    home.fill(build, 9);
    assert_eq!(hashes(&home), hashes(&ten_days(&market)));
}

/// data_status's limit_check_current of the home's current version.
fn limit_check_current(home: &Home) -> bool {
    let context = wq_service::Context {
        home: Some(home.root.clone()),
        ..Default::default()
    };
    let (answer, _) = wq_service::call_body(&context, "data_status", b"{}");
    let answer: Value = serde_json::from_str(&answer).unwrap();
    let current = answer["limit_check_current"].as_bool();
    current.unwrap_or_else(|| panic!("no data status: {answer}"))
}

/// The version an update, a refill and a rederive write says its limit check is current, and no longer once the rules or
/// the limit format are others than those it records.
#[test]
fn each_way_to_write_a_version_records_the_rules_and_limit_format_it_was_checked_with() {
    let market = market();
    type Write = fn(&Home);
    let ways: [(&str, Write); 3] = [
        ("an update", |home| home.update_alone(10)),
        ("a refill", |home| home.refill()),
        ("a rederive", |home| home.rederive()),
    ];
    for (how, write) in ways {
        let home = ten_days(&market);
        write(&home);
        assert!(limit_check_current(&home), "{how}");
        let path = home.root.join(format!("versions/{}.json", home.store().id()));
        let written = json(&path);
        for (key, other) in [
            ("rules", Value::from("0".repeat(64))),
            ("limits_format", Value::from(0)),
        ] {
            let mut changed = written.clone();
            changed["derived"][key] = other;
            fs::write(&path, changed.to_string()).unwrap();
            assert!(!limit_check_current(&home), "{how}: {key}");
        }
    }
}

/// What stops an update or a refill before it is a plan, each by the days or the answer it is given.
#[test]
fn days_and_answers_a_merge_cannot_use_stop_it() {
    let market = market();
    let home = Home::built(&market, &index_and_list(), (0..5).chain(6..10));
    let stop = |outcome: Result<Plan, MergeError>| match outcome {
        Err(MergeError::Stop(stop)) => stop.kind(),
        other => panic!("no stop: {:?}", other.map(|plan| plan.base())),
    };
    assert_eq!(stop(planned(&home, &[])), "no_days");
    assert_eq!(stop(planned(&home, &[9, 10])), "day_present");

    let store = home.store();
    let params = Params {
        days: market.dates(&[10]),
        factor_codes: Vec::new(),
    };
    assert_eq!(
        stop(merge::plan(&store, RawInput::default(), &params)),
        "snapshot_missing"
    );

    let read = |table: &Table| match merge::Day::read(market.days[10], table, CLIENT) {
        Err(stop) => stop.kind(),
        Ok(_) => panic!("the day was read"),
    };
    assert_eq!(read(&market.snapshot(9)), "snapshot_date");
    assert_eq!(
        read(&market.history("600010.SH", market.days[10], market.days[10])),
        "fields"
    );
    assert_eq!(read(&Table::default()), "snapshot_missing");

    let refill = |days: &[usize]| match Refill::begin(&store, CLIENT, &market.dates(days)) {
        Err(MergeError::Stop(stop)) => stop.kind(),
        _ => panic!("the refill of {days:?} began"),
    };
    assert_eq!((refill(&[]), refill(&[5])), ("no_days", "day_absent"));
}

#[test]
fn a_plan_made_before_another_commit_stops_and_writes_nothing() {
    let market = market();
    let home = ten_days(&market);
    let (early, late) = (planned(&home, &[10]).unwrap(), planned(&home, &[10]).unwrap());
    let version = merge::commit(&home.root, early, None).unwrap();
    match merge::commit(&home.root, late, None) {
        Err(MergeError::Stop(stop)) => assert_eq!(stop.kind(), "stale_plan"),
        other => panic!("the stale plan gave {other:?}"),
    }
    assert_eq!(home.store().id(), version);
}

/// 600070.SH was delisted on the eleventh day: these say why.
const MERGER: &str = "[\"600070.SH\"]\nkind = \"merger\"\nevidence = \"公告\"\nsource = \"交易所\"\n";
const FORCED: &str = "[\"600070.SH\"]\nkind = \"forced\"\nevidence = \"公告\"\nsource = \"交易所\"\n";

/// The market's whole index, built with an overrides file that makes 600070.SH a merger.
fn overridden(market: &Market) -> Home<'_> {
    let home = Home::empty(market);
    override_with(&home, MERGER);
    home.build(&index(), 0..DAYS);
    home
}

/// The validator's warnings about the overrides file.
fn overrides_warnings(home: &Home) -> usize {
    let report = wq_store::validate(&home.root);
    let warnings = report.problems.iter().filter(|p| p.level == wq_store::Level::Warning);
    warnings.filter(|p| p.path == delistings::OVERRIDES).count()
}

fn rederive_stops(home: &Home) {
    match merge::rederive(&home.store()) {
        Err(MergeError::Stop(stop)) => assert_eq!(stop.kind(), "overrides"),
        other => panic!("the file gave {:?}", other.map(|plan| plan.base())),
    }
    assert_eq!(home.store().id(), 1);
}

#[test]
fn a_rederive_follows_a_changed_overrides_file_and_changes_nothing_else() {
    let market = market();
    let home = overridden(&market);
    let (before, scope) = (hashes(&home), home.store().doc().scope.clone());
    assert_eq!(overrides_warnings(&home), 0);
    override_with(&home, FORCED);
    assert_eq!(overrides_warnings(&home), 1, "validate warns about the changed file");

    let store = home.store();
    let plan = merge::rederive(&store).unwrap();
    assert_eq!(plan.delistings_changed(&store).unwrap(), 1);
    merge::commit(&home.root, plan, None).unwrap();

    let store = home.store();
    let col = store.codes().iter().position(|code| code == "600070.SH").unwrap();
    let delisting = store.securities().unwrap()[col].clone().unwrap().delisting.unwrap();
    assert_eq!((&delisting.kind[..], &delisting.by[..]), ("forced", "override"));
    let doc = store.doc();
    assert_eq!(delistings::recorded(doc), delistings::digest(Some(FORCED.as_bytes())));
    assert_eq!(doc.scope, scope, "the rederive keeps the scope");
    let after = hashes(&home);
    let differ: BTreeSet<&String> = after
        .keys()
        .filter(|role| before.get(*role) != after.get(*role))
        .collect();
    assert_eq!(differ, BTreeSet::from([&"meta/securities".to_string()]));
    assert_eq!(overrides_warnings(&home), 0);
}

#[test]
fn after_a_rederive_the_previous_version_is_the_old_current_one_and_a_rollback_returns_to_it() {
    let market = market();
    let home = overridden(&market);
    home.rederive();
    let manifest = || wq_store::read_manifest(&home.root).unwrap().unwrap();
    assert_eq!((manifest().current, manifest().previous), (2, Some(1)));

    let back = wq_store::Change {
        action: wq_store::Action::Use,
        version: 1,
        seen: &manifest().state(),
        dry_run: false,
    };
    wq_store::change(&home.root, back, 1_797_000_000).unwrap();

    assert_eq!(manifest().current, 1);
}

#[test]
fn a_malformed_overrides_file_stops_the_rederive_and_writes_nothing() {
    let market = market();
    let home = overridden(&market);
    override_with(&home, "[\"600070.SH\"]\nkind = \"delisted\"\n");
    rederive_stops(&home);
}

/// Taken for no file, it would give every stock the user classified the rule's kind again.
#[cfg(unix)]
#[test]
fn an_overrides_folder_that_may_not_be_opened_stops_the_rederive_and_writes_nothing() {
    use std::os::unix::fs::PermissionsExt;

    let market = market();
    let home = overridden(&market);
    let folder = home.root.join("overrides");
    let allow = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o000);
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rederive_stops(&home)));
    allow(0o755);
    stopped.unwrap();
}

/// Of a stock whose price halves on a day BaoStock's factors do not know of, there are rows about the adjustment.
#[test]
fn a_rederive_with_nothing_changed_keeps_every_file_the_adjustment_rows_included() {
    let market = market();
    let home = Home::empty(&market);
    let days: Vec<usize> = (0..10).collect();
    let input = market.input(&days, 9);
    let build = Histories::first_build(&home.root, &index_and_list(), &market.dates(&days), input).unwrap();
    home.fill(build, 0); // the factors as of the first day: before any event
    let issues = home.store().issues().unwrap();
    assert!(issues.iter().any(|issue| issue.kind == "event_missing"), "{issues:?}");

    let before = hashes(&home);
    let store = home.store();
    let plan = merge::rederive(&store).unwrap();
    assert_eq!(plan.delistings_changed(&store).unwrap(), 0);
    merge::commit(&home.root, plan, None).unwrap();
    assert_eq!(hashes(&home), before);
}

/// A data directory of an older format stops a writer with a Chinese sentence that says to export it again or to build
/// anew in an empty folder; one of a newer format, to update WeQuant. Opening it for a rederive stops the same way, and
/// nothing is written.
#[test]
fn a_data_directory_of_another_format_stops_a_writer_in_chinese() {
    let cases = [
        (
            VERSION_FORMAT - 1,
            "这个数据目录是旧格式",
            "请重新导出，或者选一个空文件夹重新建库",
        ),
        (
            VERSION_FORMAT + 1,
            "这个数据目录是更新的 WeQuant 写的",
            "请先更新 WeQuant",
        ),
    ];
    let market = market();
    for (format, what, how) in cases {
        let home = ten_days(&market);
        let plan = planned(&home, &[10]).unwrap();
        let path = home.root.join("versions/1.json");
        let mut doc = json(&path);
        doc["format"] = format.into();
        fs::write(&path, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
        let stopped = |error: MergeError| match error {
            MergeError::Stop(stop @ Stop::OtherFormat { .. }) => stop.to_string(),
            other => panic!("format {format}: {other:?}"),
        };
        let texts = [
            stopped(merge::commit(&home.root, plan, None).unwrap_err()),
            stopped(MergeError::from(Store::open(&home.root).unwrap_err())),
        ];
        for text in texts {
            assert!(text.starts_with(what) && text.contains(how), "{text}");
            assert!(text.ends_with("数据库没有改动"), "{text}");
        }
        assert!(
            !home.root.join("versions/2.json").exists(),
            "format {format}: a version was written"
        );
    }
}
