//! The daily update against a fake BaoStock server: whatever happens to it on the way, the data ends as one build of
//! all the days makes it.

mod market;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use market::server::{Exchange, Listener};
use market::*;
use serde_json::{Value, json};
use wq_data::merge::{MergeError, Stop, joining_since, lacking};
use wq_data::update::{Failure, is_due};
use wq_source::fake::{Action, Fault, Received};
use wq_store::date::iso;
use wq_store::fields::FIELDS;
use wq_store::{Store, TRADING_DAYS, TradingDays, WriteLock, read_check, read_manifest, read_version};

const SNAPSHOTS: &str = "query_daily_history_k_AStock";
const HISTORIES: &str = "query_history_k_data_plus";

/// Every file of a data directory but the raw answers and the readers' locks.
fn files(root: &Path) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(root).unwrap().display().to_string();
            match path.is_dir() {
                true if name != "raw" && name != "readers" => folders.push(path),
                true => {}
                false => drop(found.insert(name)),
            }
        }
    }
    found
}

#[test]
fn updates_make_the_build_of_all_days() {
    let exchange = Exchange::of(monthly());
    let whole = Home::built(&exchange.market, &index_and_list(), 0..DAYS).holds();
    for ends in [(5..DAYS).collect(), vec![DAYS - 1], vec![13, 14, DAYS - 1]] {
        let home = Home::built(&exchange.market, &index_and_list(), 0..5);
        for &t in &ends {
            exchange.update(&home, t);
        }
        assert_same(&home, &whole, &format!("updates on {ends:?}"));
    }
}

/// Neither of the list's stocks has a row on the twelfth day.
#[test]
fn a_short_list_is_updated_by_its_stocks_histories() {
    let exchange = Exchange::of(monthly());
    let whole = Home::built(&exchange.market, &list(), 0..DAYS).holds();
    let home = Home::built(&exchange.market, &list(), 0..5);
    for t in [9, DAYS - 1] {
        exchange.update(&home, t);
    }
    assert_same(&home, &whole, "two updates");
    assert_eq!(exchange.server.count(SNAPSHOTS), 0);
}

/// Told to stop at every so many questions: between two stocks, two files, while the version is checked. New days and
/// a new member's history are two versions.
#[test]
fn an_update_stopped_anywhere_leaves_whole_versions_and_the_next_one_goes_on() {
    let exchange = Exchange::of(monthly());
    let whole = Home::built(&exchange.market, &index_and_list(), 0..DAYS).holds();
    let mut ends = BTreeSet::new();
    for patience in (0..).step_by(9) {
        let home = Home::built(&exchange.market, &index_and_list(), 0..13);
        let before = files(&home.root);
        let listener = Listener::stopping(patience);
        let how = format!("stopped at question {patience}");
        let done = exchange.update_for(&home, DAYS - 1, Arc::clone(&listener));
        let version = home.store().id();
        let end = match &done {
            Err(Failure::Stopped) => {
                let mut left = files(&home.root);
                left.remove(TRADING_DAYS);
                assert_eq!((version, left), (1, before), "{how}");
                "before the days"
            }
            Ok(done) if done.unfinished.is_some() => {
                assert!(matches!(done.unfinished, Some(Failure::Stopped)), "{how}");
                assert_eq!(
                    (version, done.version, done.days.len()),
                    (2, Some(2), DAYS - 13),
                    "{how}"
                );
                "before the history"
            }
            Ok(done) => {
                assert_eq!((version, done.version, done.joined), (3, Some(3), 1), "{how}");
                "after both"
            }
            Err(failure) => panic!("{how}: {failure:?}"),
        };
        assert!(wq_store::validate(&home.root).ok(), "{how}");
        ends.insert(end);
        if !listener.was_stopped() {
            break;
        }
        exchange.update(&home, DAYS - 1);
        assert_same(&home, &whole, &how);
    }
    assert_eq!(ends.len(), 3, "{ends:?}");
}

/// The connection breaks at the history of the new member, 600060.SH, twice, and twice again after the rest. The update
/// goes without it, and each later one asks for it.
#[test]
fn a_new_member_s_history_that_does_not_come_is_asked_for_by_the_next_update() {
    let exchange = Exchange::of(monthly());
    let whole = Home::built(&exchange.market, &index_and_list(), 0..DAYS).holds();
    let home = Home::built(&exchange.market, &index_and_list(), 0..13);
    let broken = Fault::new(HISTORIES, Action::Close).with_field("sh.600060");
    exchange.server.fault(broken.times(4));
    let done = exchange.update(&home, DAYS - 1);
    assert_eq!((home.span().1, done.joined), (DAYS - 1, 0));
    let (first, last) = (day(&exchange, 0), day(&exchange, 12)); // the later days came with those of every stock
    let owed = json!([{"code": "600060.SH", "name": "名600060", "first": first, "last": last}]);
    assert_eq!(home.store().doc().source["lacking"], owed);

    let then = exchange.update(&home, DAYS - 1); // no new day has closed
    assert_eq!((then.days.len(), then.recovered.len()), (0, 1), "{then:?}");
    assert_eq!(home.store().doc().source.get("lacking"), None);
    assert_same(&home, &whole, "two updates");
}

/// BaoStock has no row of the new member 600060.SH, on any day: it is asked for again at once and by each later update.
#[test]
fn a_new_member_without_a_row_does_not_keep_an_update_from_being_done() {
    let mut market = monthly();
    let member = market.stocks.iter_mut().find(|stock| stock.code == "600060.SH");
    member.unwrap().absent = (0..DAYS).collect();
    let exchange = Exchange::of(market);
    let home = Home::built(&exchange.market, &index(), 0..13);
    exchange.update(&home, DAYS - 1);
    let asked = || {
        let sent = exchange.server.requests();
        let of_it = sent
            .iter()
            .filter(|request| request.fields.iter().any(|f| f == "sh.600060"));
        of_it.count()
    };
    assert_eq!((asked(), joining_since(home.store().doc())), (2, None));
    let (version, lacking) = (home.store().id(), lacking(&home.store()).unwrap());
    assert_eq!(
        lacking.iter().map(|stock| &stock.code).collect::<Vec<_>>(),
        ["600060.SH"]
    );
    exchange.update(&home, DAYS - 1);
    assert_eq!((asked(), home.store().id()), (3, version));
}

#[test]
fn what_was_downloaded_is_not_asked_for_again() {
    let exchange = Exchange::of(monthly());
    let home = Home::built(&exchange.market, &index(), 0..5);
    let broken = Fault::new(SNAPSHOTS, Action::Close).with_field(&day(&exchange, 9));
    exchange.server.fault(broken.times(4));
    let failed = exchange.update_for(&home, 11, Listener::in_a_hurry());
    assert!(matches!(failed, Err(Failure::Source(_))), "{failed:?}");
    let asked = exchange.server.count(SNAPSHOTS);
    assert_eq!(asked, 4 + 4, "days 5 to 8, and day 9 four times");
    exchange.update(&home, 11);
    assert_eq!(exchange.server.count(SNAPSHOTS), asked + 3);
}

fn day(exchange: &Exchange, t: usize) -> String {
    wq_store::date::iso(exchange.market.days[t])
}

#[test]
fn an_update_ends_with_the_last_day_baostock_has() {
    let exchange = Exchange::of(monthly());
    let home = Home::built(&exchange.market, &index(), 0..5);
    for (published, days, reached) in [(4, 0, 4), (6, 2, 6), (6, 0, 6)] {
        exchange.publish(published);
        let version = home.store().id();
        let done = exchange.update(&home, 8);
        let waiting = exchange.market.days[published + 1];
        assert_eq!((done.days.len(), done.waiting), (days, Some(waiting)), "{published}");
        assert_eq!(home.span().1, reached, "{published}");
        assert_eq!(home.store().id() > version, days > 0, "{published}");
    }
}

/// A list alone, whose stocks' histories are read: they end with the last day published.
#[test]
fn an_update_by_stock_ends_with_the_last_day_baostock_has() {
    let exchange = Exchange::of(monthly());
    let home = Home::built(&exchange.market, &list(), 0..5);
    exchange.publish(6);
    let done = exchange.update(&home, 8);
    assert_eq!((home.span().1, done.waiting), (6, Some(exchange.market.days[7])));
}

#[test]
fn an_update_without_a_new_day_makes_no_version() {
    let exchange = Exchange::of(monthly());
    let home = Home::built(&exchange.market, &index(), 0..9);
    let done = exchange.update(&home, 8);
    assert_eq!((done.version, done.days.len(), done.waiting), (None, 0, None));
    assert_eq!(home.store().id(), 1);
}

/// Without a calendar the weekdays after the data's last day are taken for trading days: on the eleventh day, a Friday,
/// the exchange does not trade here.
#[test]
fn an_update_that_brings_only_a_calendar_is_not_due_any_more() {
    let mut market = monthly();
    let holiday = market.days.remove(9);
    market.days.push(market.days[DAYS - 2] + 1);
    let exchange = Exchange::of(market);
    let home = Home::built(&exchange.market, &index(), 0..9);
    let (last, now) = (exchange.market.days[8], i64::from(holiday) * 86_400 + 11 * 3600);
    let calendar = || TradingDays::read(&home.root).unwrap();
    assert!(is_due(calendar().as_ref(), last, now));
    let watch = Arc::new(Listener::default());
    let done = wq_data::update::update(&home.root, exchange.server.config(), now, watch).unwrap();
    assert_eq!((done.version, done.waiting), (None, None));
    assert!(!is_due(calendar().as_ref(), last, now));
}

#[test]
fn an_update_writes_a_calendar_that_does_not_read_anew() {
    let exchange = Exchange::of(monthly());
    let home = Home::built(&exchange.market, &index(), 0..9);
    fs::write(home.root.join(TRADING_DAYS), b"{\"format\": 1").unwrap();
    assert!(TradingDays::read(&home.root).is_err());
    exchange.update(&home, 8);
    let calendar = TradingDays::read(&home.root).unwrap().unwrap();
    assert_eq!(calendar.after(exchange.market.days[8])[0], exchange.market.days[9]);
    let first = home.store().calendar()[0];
    assert!(calendar.after(first - 1).starts_with(&exchange.market.days[..9]));
}

/// The rows asked for on day 7 are of day 6, and then right.
#[test]
fn rows_of_another_day_are_refused_and_asked_for_again() {
    let mut wrong = monthly();
    wrong.mixed = Some((7, 6));
    let (wrong, right) = (Exchange::of(wrong), Exchange::of(monthly()));
    let home = Home::built(&right.market, &index(), 0..5);
    let refused = wrong.update_for(&home, 9, Arc::default()).unwrap();
    assert!(refused.rejected.is_some() && refused.version.is_none(), "{refused:?}");
    assert_eq!(home.store().id(), 1);
    right.update(&home, 9);
    assert_eq!(home.span().1, 9);
    assert_eq!(right.server.count(SNAPSHOTS), 3, "days 7 to 9: the others were right");
}

/// Which answer the merge had no use for is not known: every one is asked for again.
#[test]
fn answers_the_merge_has_no_use_for_are_asked_for_again() {
    let mut wrong = monthly();
    wrong.misnamed = Some(i32::MAX);
    let (wrong, right) = (Exchange::of(wrong), Exchange::of(monthly()));
    let home = Home::built(&right.market, &index(), 0..5);
    let refused = wrong.update_for(&home, 9, Arc::default()).unwrap();
    assert!(refused.rejected.is_some() && refused.version.is_none(), "{refused:?}");
    right.update(&home, 9);
    assert_eq!(home.span().1, 9);
    assert_eq!(right.server.count(SNAPSHOTS), 5);
}

/// Each day's rows are of every stock, the index's members or not.
#[test]
fn factor_tables_are_asked_for_of_the_stocks_the_data_keeps_alone() {
    let exchange = Exchange::of(monthly());
    let home = Home::built(&exchange.market, &index(), 0..5);
    exchange.update(&home, 9);
    let sent = exchange.server.requests();
    let of_factors = sent.iter().filter(|request| request.method() == "query_adjust_factor");
    let fields: BTreeSet<&str> = of_factors
        .flat_map(|request| &request.fields)
        .map(String::as_str)
        .collect();
    let is_member = |stock: &Stock| exchange.market.lists.iter().any(|(_, list)| list.contains(&stock.code));
    let (members, others): (Vec<_>, Vec<_>) = exchange.market.stocks.iter().partition(|stock| is_member(stock));
    let asked = |stocks: &[&Stock]| {
        stocks
            .iter()
            .filter(|s| fields.contains(theirs(s.code).as_str()))
            .count()
    };
    assert!(asked(&members) > 0 && !others.is_empty());
    assert_eq!(asked(&others), 0);
}

/// The index's bars of day 9, an update's last, of day 7 in the middle of it, or of both came later than the stocks'.
#[test]
fn index_bars_that_come_late_are_filled_in_by_the_next_update() {
    let right = Exchange::of(monthly());
    let whole = Home::built(&right.market, &index(), 0..12).holds();
    for missing in [vec![9], vec![7], vec![7, 9]] {
        let late = Exchange::of(Market {
            unindexed: missing.clone(),
            ..monthly()
        });
        let home = Home::built(&right.market, &index(), 0..5);
        let done = late.update(&home, 9);
        assert_eq!(done.indexes[CSI300], 5 - missing.len(), "{missing:?}");
        assert_eq!(done.indexes_behind.is_empty(), !missing.contains(&9), "{missing:?}");
        let before = right.server.requests().len();
        let done = right.update(&home, 11);
        assert_eq!(done.indexes[CSI300], 2 + missing.len(), "{missing:?}");
        assert!(done.indexes_behind.is_empty(), "{missing:?}");
        let sent = right.server.requests().split_off(before);
        let of_index = |request: &&Received| request.fields.contains(&theirs(CSI300));
        let asked: Vec<_> = sent.iter().filter(of_index).collect();
        assert_eq!(asked.len(), 1, "{missing:?}");
        let first = iso(right.market.days[missing[0]]);
        assert!(asked[0].fields.contains(&first), "{missing:?}: {:?}", asked[0].fields);
        assert_same(&home, &whole, &format!("{missing:?} late"));
    }
}

/// The index's bars of the version's own days came with none of them.
#[test]
fn an_index_without_a_bar_is_given_all_of_its_bars() {
    let right = Exchange::of(monthly());
    let without = Market {
        unindexed: (0..5).collect(),
        ..monthly()
    };
    let home = Home::built(&without, &index(), 0..5);
    assert_eq!(right.update(&home, 11).indexes[CSI300], 12);
    let whole = Home::built(&right.market, &index(), 0..12).holds();
    assert_same(&home, &whole, "no index bar");
}

/// BaoStock's row of day 7 is no bar, and is put right by the next update.
#[test]
fn an_index_row_that_could_not_be_used_is_noted_until_there_is_a_bar() {
    let (wrong, right) = (
        Exchange::of(Market {
            misquoted: vec![7],
            ..monthly()
        }),
        Exchange::of(monthly()),
    );
    let home = Home::built(&right.market, &index(), 0..5);
    let noted = || -> Vec<String> {
        let issues = home.store().issues().unwrap();
        let of_index = issues.into_iter().filter(|issue| issue.table == "index_bars");
        of_index.map(|issue| issue.date).collect()
    };
    wrong.update(&home, 9);
    assert_eq!(noted(), [iso(right.market.days[7])]);
    wrong.update(&home, 10);
    assert_eq!(noted(), [iso(right.market.days[7])]);
    right.update(&home, 11);
    assert_eq!(noted(), [""; 0]);
}

#[test]
fn a_day_the_index_never_has_a_bar_of_makes_no_version() {
    let exchange = Exchange::of(Market {
        unindexed: vec![7, 9],
        ..monthly()
    });
    let home = Home::built(&exchange.market, &index(), 0..5);
    exchange.update(&home, 9);
    assert_eq!(exchange.update(&home, 9).version, None);
    let done = exchange.update(&home, 10);
    assert_eq!((done.days.len(), done.indexes[CSI300], home.store().id()), (1, 1, 3));
}

#[test]
fn a_mistake_in_the_overrides_file_is_found_before_anything_is_asked() {
    let exchange = Exchange::of(monthly());
    let home = Home::built(&exchange.market, &index(), 0..5);
    override_with(&home, "[\"600040.SH\"]\nkind = \"gone\"\n");
    let failed = exchange.update_for(&home, 9, Arc::default());
    let overrides = matches!(&failed, Err(Failure::Merge(MergeError::Stop(Stop::Overrides { .. }))));
    assert!(overrides, "{failed:?}");
    assert_eq!(exchange.server.connections(), 0);
}

#[test]
fn an_overrides_file_that_changed_is_applied_without_a_new_day() {
    let exchange = Exchange::of(monthly());
    let home = Home::built(&exchange.market, &index(), 0..9);
    override_with(&home, OVERRIDES);
    let done = exchange.update(&home, 8);
    assert_eq!((done.recomputed, done.version, home.store().id()), (true, Some(2), 2));
    let again = exchange.update(&home, 8);
    assert_eq!((again.recomputed, again.version), (false, None));
}

/// The version is of a program with other rules, limits or delisted stocks.
#[test]
fn a_version_of_another_program_s_rules_is_computed_again_without_a_new_day() {
    let exchange = Exchange::of(monthly());
    for key in ["rules", "limits_format", "delisting_toml"] {
        let home = Home::built(&exchange.market, &index(), 0..9);
        let path = home.root.join("versions/1.json");
        let mut version: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        version["derived"][key] = "another".into();
        fs::write(&path, version.to_string()).unwrap();
        assert!(exchange.update(&home, 8).recomputed, "{key}");
    }
}

#[test]
fn a_new_version_is_checked_and_becomes_the_candidate() {
    let exchange = Exchange::of(monthly());
    let home = Home::built(&exchange.market, &index(), 0..5);
    let done = exchange.update(&home, 9);
    let record = read_check(&home.root, done.version.unwrap()).unwrap();
    assert!(record.unwrap().passed());
    let manifest = read_manifest(&home.root).unwrap().unwrap();
    assert_eq!(manifest.candidate(), done.version);
}

/// Stopped once the days are a version, before its check was done.
#[test]
fn a_version_left_unchecked_is_checked_by_the_next_update() {
    let exchange = Exchange::of(monthly());
    let home = Home::built(&exchange.market, &index(), 0..5);
    let done = exchange.update(&home, 9);
    let record = home.root.join("checks/2.json");
    fs::remove_file(&record).unwrap();
    assert_eq!((done.version, exchange.update(&home, 9).version), (Some(2), None));
    assert!(read_check(&home.root, 2).unwrap().unwrap().passed());
    let written = fs::metadata(&record).unwrap().modified().unwrap();
    exchange.update(&home, 9);
    assert_eq!(
        fs::metadata(&record).unwrap().modified().unwrap(),
        written,
        "checked once"
    );
}

/// The update that made the version ended after its check, before the roles moved on, with a file half written.
#[test]
fn a_checked_version_that_is_no_candidate_yet_becomes_one_without_a_new_day() {
    let exchange = Exchange::of(monthly());
    let home = Home::built(&exchange.market, &index(), 0..5);
    exchange.update(&home, 9);
    let (path, before) = (
        home.root.join("manifest.json"),
        read_manifest(&home.root).unwrap().unwrap(),
    );
    let mut manifest: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    manifest["marks"].as_object_mut().unwrap().remove("candidate").unwrap();
    fs::write(&path, manifest.to_string()).unwrap();
    let half = home.root.join("tmp/1234-5-6789.tmp");
    fs::write(&half, b"{").unwrap();
    assert_eq!(exchange.update(&home, 9).version, None);
    assert_eq!(read_manifest(&home.root).unwrap().unwrap(), before);
    assert!(!half.exists());
}

/// The version is damaged where the update does not read it.
#[test]
fn a_check_that_finds_errors_or_cannot_be_recorded_fails_no_update() {
    let exchange = Exchange::of(monthly());
    let home = Home::built(&exchange.market, &index(), 0..5);
    let version = read_version(&home.root, 1).unwrap();
    let files = version.all_files();
    let turn = files.iter().find(|file| file.0.starts_with("grid/turn")).unwrap();
    fs::write(home.root.join(turn.0), b"").unwrap();
    assert_eq!(exchange.update(&home, 4).version, None);
    assert!(!read_check(&home.root, 1).unwrap().unwrap().passed());

    fs::remove_dir_all(home.root.join("checks")).unwrap();
    fs::write(home.root.join("checks"), b"no folder").unwrap();
    assert_eq!(exchange.update(&home, 4).version, None);
}

#[test]
fn an_update_waits_for_another_writer() {
    let exchange = Exchange::of(monthly());
    let home = Home::built(&exchange.market, &index(), 0..5);
    let lock = WriteLock::acquire(&home.root, Duration::ZERO).unwrap();
    std::thread::scope(|threads| {
        threads.spawn(|| {
            let asked = || exchange.server.count("query_trade_dates") > 0;
            let nap = |time| std::thread::sleep(Duration::from_millis(time));
            (0..1000).take_while(|_| !asked()).for_each(|_| nap(10));
            nap(300); // the calendar is there: the update writes it, or waits to
            drop(lock);
        });
        assert_eq!(exchange.update(&home, 9).days.len(), 5);
    });
}

/// One version that is older than the last does not read any more.
#[test]
fn an_older_version_that_does_not_read_keeps_no_update_back() {
    let exchange = Exchange::of(monthly());
    let home = Home::built(&exchange.market, &index(), 0..5);
    exchange.update(&home, 6);
    fs::write(home.root.join("versions/1.json"), b"{").unwrap();
    let done = exchange.update(&home, 9);
    assert_eq!((done.days.len(), home.span().1), (3, 9));
    assert!(Store::open(&home.root).is_ok());
}

/// The file with one bit changed, so that it still reads as one of its kind.
fn changed(role: &str, mut bytes: Vec<u8>) -> Vec<u8> {
    let last = |is: fn(&u8) -> bool| bytes.iter().rposition(is).unwrap();
    let at = match role {
        "axis/calendar" => bytes.len() - 8, // the day before the last one or, with an odd number of them, two before
        "axis/codes" | "meta/securities" | "issues" => last(u8::is_ascii_digit),
        _ => last(|&byte| byte != 0),
    };
    bytes[at] ^= 1;
    bytes
}

/// Each table and each block of a field that is not derived, changed, cut and gone: the update names the file and makes
/// nothing. Once all are back, it makes what it makes of files that were never touched; a derived field may stay
/// damaged, since it is computed anew.
#[test]
fn a_file_that_is_not_what_was_written_stops_an_update_until_it_is_back() {
    let exchange = Exchange::of(monthly());
    let whole = Home::built(&exchange.market, &index_and_list(), 0..DAYS).holds();
    let home = Home::built(&exchange.market, &index_and_list(), 0..DAYS - 2);
    let doc = home.store().doc().clone();
    let mut sources: Vec<(&str, &str)> = doc.files.iter().map(|(role, file)| (&**role, &*file.path)).collect();
    for field in FIELDS.iter().filter(|field| !field.derived) {
        let blocks = &doc.grid[field.name].blocks;
        sources.extend(blocks.iter().map(|block| (field.name, &*block.path)));
    }
    assert_eq!(
        sources.len(),
        7 + 11 * 2,
        "seven tables, and eleven fields of two years"
    );
    let before = files(&home.root);
    for (role, path) in sources {
        let path = home.root.join(path);
        let written = fs::read(&path).unwrap();
        for damaged in [
            Some(changed(role, written.clone())),
            Some(written[..100].to_vec()),
            None,
        ] {
            match &damaged {
                Some(bytes) => fs::write(&path, bytes).unwrap(),
                None => fs::remove_file(&path).unwrap(),
            }
            let failed = exchange.update_for(&home, DAYS - 1, Arc::default());
            let Err(Failure::Merge(MergeError::Store(error))) = &failed else {
                panic!("{role}: {failed:?}");
            };
            assert_eq!(error.path(), Some(&*path), "{error}");
            fs::write(&path, &written).unwrap();
        }
    }
    let more: Vec<String> = files(&home.root).difference(&before).cloned().collect();
    assert_eq!(more, [wq_store::TRADING_DAYS]);
    let derived = home.root.join(&doc.grid["limit_up"].blocks[0].path);
    fs::write(&derived, changed("limit_up", fs::read(&derived).unwrap())).unwrap();
    exchange.update(&home, DAYS - 1);
    assert_same(&home, &whole, "once the files are back");
}

#[test]
fn the_share_done_never_goes_back_and_ends_at_the_whole() {
    let exchange = Exchange::of(monthly());
    let home = Home::built(&exchange.market, &index(), 0..13);
    let listener = Arc::new(Listener::default());
    exchange.update_for(&home, DAYS - 1, Arc::clone(&listener)).unwrap();
    let steps = listener.steps.lock().unwrap();
    let shares: Vec<f64> = steps.iter().map(|step| step.fraction).collect();
    assert!(shares.is_sorted(), "{shares:?}");
    assert!((shares[shares.len() - 1] - 1.0).abs() < 1e-9, "{shares:?}");
    let stages: BTreeSet<&str> = steps.iter().map(|step| step.stage).collect();
    let all = ["calendar", "commit", "factors", "indexes", "join", "merge", "snapshot"];
    assert!(
        stages.into_iter().eq(all.map(|stage| format!("update_{stage}"))),
        "{all:?}"
    );
}

/// The page writes a stage's sentence with the params the update reports there.
#[test]
fn each_stage_comes_with_what_its_sentence_names() {
    let (labels, _) = wq_service::call_body(&wq_service::Context::default(), "labels", b"{}");
    let labels: Value = serde_json::from_str(&labels).unwrap();
    let sentences = labels["job_stages"].as_array().unwrap();
    let exchange = Exchange::of(Market {
        lists: monthly().lists,
        ..market() // where two stocks lack a row, which is looked for
    });
    let mut stages = BTreeSet::new();
    for scope in [index(), list()] {
        let home = Home::built(&exchange.market, &scope, 0..13);
        let listener = Arc::new(Listener::default());
        exchange.update_for(&home, DAYS - 1, Arc::clone(&listener)).unwrap();
        for step in listener.steps.lock().unwrap().iter() {
            let sentence = sentences.iter().find(|entry| entry["code"] == step.stage).unwrap();
            for name in sentence["params"].as_array().unwrap() {
                let given = step.params.get(name.as_str().unwrap());
                assert!(given.is_some_and(|value| !value.is_null()), "{name}: {step:?}");
            }
            stages.insert(step.stage);
        }
    }
    assert_eq!(stages.len(), 9, "{stages:?}");
}
