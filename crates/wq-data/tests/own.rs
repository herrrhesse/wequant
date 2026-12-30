//! The user's own data: what a check says of the files, the version an import makes, and how BaoStock's days go on from
//! it. The files are small enough to be read here.

mod market;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use encoding_rs::GBK;
use market::server::{Exchange, Listener};
use market::*;
use wq_data::merge::{MergeError, Stop, own_until};
use wq_data::own::{self, Check, Failure, Imported, Kind, Refused, Rule, Unfit};
use wq_data::update;
use wq_store::date::{iso, parse_iso};
use wq_store::fields::FACTORS as FACTOR_TABLE;
use wq_store::scope::Scope;
use wq_store::{Matrix, Store};

const HEADER: &str = "code,date,open,high,low,close,volume,amount";

fn day(text: &str) -> i32 {
    parse_iso(text).unwrap()
}

/// A folder of files, gone once this is.
struct Folder(PathBuf);

impl Folder {
    fn of(name: &str, files: &[(&str, &[u8])]) -> Folder {
        let path = std::env::temp_dir().join(format!("wq-own-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        for (file, bytes) in files {
            fs::write(path.join(file), bytes).unwrap();
        }
        Folder(path)
    }

    fn try_check(&self) -> Result<Check, Failure> {
        own::check(std::slice::from_ref(&self.0), day("2025-12-31"), &mut |_| Ok(()))
    }

    fn check(&self) -> Check {
        self.try_check().unwrap()
    }

    /// Into root, in the evening of 2025-12-31.
    fn import(&self, root: &std::path::Path) -> Result<Imported, Failure> {
        let now = i64::from(day("2025-12-31")) * 86_400 + 11 * 3600;
        own::import(root, std::slice::from_ref(&self.0), now, Arc::<Listener>::default())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Each problem's rows and its examples as file:line text.
fn problems(check: &Check) -> Vec<(Rule, usize, Vec<String>)> {
    let said = |example: &own::Example| {
        let line = example.line.map_or(String::new(), |line| line.to_string());
        format!("{}:{line} {}", example.file, example.text)
    };
    let of =
        |(rule, problem): (&Rule, &own::Problem)| (*rule, problem.rows, problem.examples.iter().map(said).collect());
    check.problems.iter().map(of).collect()
}

/// The third of January 2025 is a Friday.
#[test]
fn a_check_counts_what_the_files_hold_and_names_the_rows_that_break_a_rule() {
    let bars = format!(
        "{HEADER},factor\n\
         600000.SH,2025-01-02,10,10.5,9.9,10.2,1000,10100,2\n\
         600000.SH,2025-01-03,10,10.5,9.9,10.2,1000,10100,\n\
         600000.SH,2025-01-06,10,10,9.9,10.2,1000,10000,2\n\
         600000.SH,2025-01-06,1,1,1,1,1,1,2\n\
         \n\
         510300.SH,2025-01-02,4,4,4,4,100,400,\n\
         000001.SZ,2025-01-02,11,11,11,11,100,1100,\n\
         000001.SZ,2025-01-03,,,,,0,0,\n\
         000001.SZ,2025-01-07,11,11,11,1x,100,1100,\n\
         000001.SZ,2025-01-08,11.1234,11.1234,11.1234,11.1234,100,111234,\n"
    );
    let list = "code,name,list_date\n600000.SH,浦发银行,1999-11-10\n000001.SZ,,\n";
    let files = Folder::of(
        "counts",
        &[
            ("a.csv", bars.as_bytes()),
            ("list.csv", list.as_bytes()),
            ("b.txt", b""),
        ],
    );
    let check = files.check();
    let said = [
        ("a.csv", Kind::Bars, 9),
        ("b.txt", Kind::Other, 0),
        ("list.csv", Kind::Securities, 2),
    ];
    let found: Vec<_> = check
        .files
        .iter()
        .map(|file| (file.name.as_str(), file.kind, file.rows))
        .collect();
    assert_eq!(found, said);
    assert_eq!(
        (check.rows, check.suspended, check.stocks(), check.unfit),
        (9, 1, 2, None)
    );
    let days = ["2025-01-02", "2025-01-03", "2025-01-06", "2025-01-08"].map(day);
    assert_eq!(check.calendar, days, "no stock has a bar on the seventh");
    assert_eq!(check.optional, ["factor", "name", "list_date"]);
    let one = |rule, text: &str| (rule, 1, vec![text.to_string()]);
    assert_eq!(
        problems(&check),
        [
            one(Rule::Unreadable, "a.csv:10 close=1x"),
            one(Rule::NotAStock, "a.csv:7 code=510300.SH"),
            one(Rule::Duplicate, "a.csv:5 600000.SH 2025-01-06"),
            one(Rule::PriceOrder, "a.csv:4 open=10 high=10 low=9.9 close=10.2"),
            one(Rule::PriceDecimals, "a.csv:11 open=11.1234"),
            one(
                Rule::AveragePrice,
                "a.csv:11 成交均价 1112.340，最低 11.123，最高 11.123"
            ),
            one(Rule::FactorGap, "a.csv:3 600000.SH factor="),
        ]
    );
    let lacks = &check.lacks;
    assert_eq!((lacks.factor, lacks.st, lacks.name, lacks.list_date), (1, 2, 1, 1));
    assert_eq!((lacks.rows, lacks.with_rows_lacking), (1, 1), "000001.SZ on the sixth");
}

#[test]
fn a_file_is_read_as_utf_8_or_as_gbk_and_refused_where_it_is_neither() {
    let text = "code,name\r\n600000.SH,浦发银行\r\n";
    let (gbk, ..) = GBK.encode(text);
    let marked = [b"\xef\xbb\xbf", text.as_bytes()].concat();
    let bars = format!("{HEADER}\n600000.SH,2025-01-02,10,10,10,10,100,1000\n");
    for (name, list) in [("utf-8", text.as_bytes()), ("utf-8-mark", &marked), ("gbk", &gbk)] {
        let files = Folder::of(name, &[("bars.csv", bars.as_bytes()), ("list.csv", list)]);
        assert_eq!(files.check().lacks.name, 0, "{name}");
        let home = files.0.join("home");
        files.import(&home).unwrap();
        let store = Store::open(&home).unwrap();
        assert_eq!(
            store.securities().unwrap()[0].as_ref().unwrap().name.as_deref(),
            Some("浦发银行"),
            "{name}"
        );
    }
    // The second line is GBK alone, the third UTF-8 alone, the fourth neither.
    let both = [&GBK.encode("a\n浦发").0[..], "\n浦发银\n".as_bytes(), b"\xff\xff\n"].concat();
    for (bytes, bad) in [(&both[..], 3), (b"a\nb\n\xff\xff\n", 3), (b"c\0o\0d\0e\0", 1)] {
        match Folder::of("neither", &[("bars.csv", bytes)]).try_check() {
            Err(Failure::Refused(Refused::Encoding { line, .. })) => assert_eq!(line, bad),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn files_that_do_not_do_say_why() {
    let unfit = |name: &str, files: &[(&str, &[u8])]| Folder::of(name, files).check().unfit;
    assert_eq!(unfit("none", &[("a.txt", b"code")]), Some(Unfit::NoBarFile));
    assert_eq!(
        unfit("list", &[("a.csv", b"code,name\n600000.SH,A\n")]),
        Some(Unfit::NoBarFile)
    );
    assert_eq!(
        unfit("lacks", &[("a.csv", b"code,date,close\n")]),
        Some(Unfit::MissingColumns)
    );
    assert_eq!(unfit("empty", &[("a.csv", HEADER.as_bytes())]), Some(Unfit::NoBars));
    let parquet = Folder::of("parquet", &[("a.csv", HEADER.as_bytes()), ("bars.parquet", b"PAR1")]);
    assert!(matches!(
        parquet.try_check(),
        Err(Failure::Refused(Refused::Parquet(_)))
    ));
    let gone = own::check(&[parquet.0.join("no.csv")], 0, &mut |_| Ok(()));
    assert!(matches!(gone, Err(Failure::Refused(Refused::Missing(_)))));
}

/// A stock's close times the factor in force, on each day of a version; NaN without a bar.
fn adjusted(store: &Store, code: &str) -> Vec<f64> {
    let col = store.codes().iter().position(|found| found == code).unwrap();
    let factors = factors(store, col);
    let close = store.field::<i32>("close").unwrap();
    let of = |(row, day): (usize, &i32)| {
        let at = factors.partition_point(|(since, _)| since <= day);
        let li = close.get(row, col);
        if li < 0 {
            f64::NAN
        } else {
            f64::from(li) * at.checked_sub(1).map_or(1.0, |at| factors[at].1)
        }
    };
    store.calendar().iter().enumerate().map(of).collect()
}

fn factors(store: &Store, col: usize) -> Vec<(i32, f64)> {
    let table = store.table(FACTOR_TABLE.role).unwrap();
    let cols = table.column::<u32>("col").unwrap();
    let (dates, factors) = (
        table.column::<i32>("ex_date").unwrap(),
        table.column::<f64>("factor").unwrap(),
    );
    let rows = (0..cols.len()).filter(|&row| cols[row] as usize == col);
    rows.map(|row| (dates[row], factors[row])).collect()
}

fn whole<T: wq_store::GridElement>(store: &Store, field: &str) -> Matrix<T> {
    store
        .field::<T>(field)
        .unwrap()
        .matrix(0..store.calendar().len())
        .unwrap()
}

/// By hand: two stocks over four days, the second suspended on one and without a row on another.
#[test]
fn an_import_makes_the_version_the_files_say() {
    let bars = format!(
        "{HEADER},factor,tradestatus\n\
         600000.SH,2025-01-02,10,10.5,9.9,10,1000,10100,2,1\n\
         600000.SH,2025-01-03,10,10.5,9.9,10.2,1000,10100,2,1\n\
         600000.SH,2025-01-06,5.1,5.2,5,5.2,1000,5100,4,1\n\
         600000.SH,2025-01-07,5.1,5.2,5,x,1000,5100,4,1\n\
         000001.SZ,2025-01-03,11,11,11,11,100,1100,,1\n\
         000001.SZ,2025-01-06,,,,,0,0,,0\n\
         000001.SZ,2025-01-07,12,12,11,12,100,1200,,1\n"
    );
    let files = Folder::of("by-hand", &[("a.csv", bars.as_bytes())]);
    let home = files.0.join("home");
    let made = files.import(&home).unwrap();
    assert_eq!((made.version, made.issues), (1, 1));
    let store = Store::open(&home).unwrap();
    assert_eq!(store.codes(), ["600000.SH", "000001.SZ"]);
    assert_eq!(own_until(store.doc()), Some(day("2025-01-07")));
    let none = i32::MIN;
    let close = whole::<i32>(&store, "close");
    let given = |col: usize| {
        close
            .column(col)
            .iter()
            .map(|&li| if li < 0 { none } else { li })
            .collect::<Vec<_>>()
    };
    assert_eq!(given(0), [10_000, 10_200, 5_200, none]);
    assert_eq!(given(1), [none, 11_000, none, 12_000]);
    // Halved on the sixth, when the factor doubles: 10.20 before it is 5.10.
    assert_eq!(whole::<i32>(&store, "preclose").column(0)[1..3], [10_000, 5_100]);
    assert_eq!(whole::<i8>(&store, "tradestatus").column(1), [-1, 1, 0, 1]);
    assert_eq!(whole::<i8>(&store, "st").column(0), [-1; 4], "not known");
    assert_eq!(factors(&store, 0), [(day("2025-01-02"), 2.0), (day("2025-01-06"), 4.0)]);
    assert!(factors(&store, 1).is_empty());
    let issues = store.issues().unwrap();
    let row = (
        issues[0].kind.as_str(),
        issues[0].code.as_str(),
        issues[0].date.as_str(),
    );
    assert_eq!(row, ("own_row_dropped", "600000.SH", "2025-01-07"));
    assert_eq!(
        issues[0].detail.as_deref(),
        Some(r#"{"file": "a.csv", "line": 5, "text": "close=x"}"#)
    );
    assert!(wq_store::validate(&home).ok());
}

/// Told to stop at every so many questions, until it is not.
#[test]
fn an_import_stopped_on_the_way_leaves_no_data() {
    let bars = format!("{HEADER}\n600000.SH,2025-01-02,10,10,10,10,100,1000\n");
    let files = Folder::of("stopped", &[("a.csv", bars.as_bytes())]);
    let now = i64::from(day("2025-12-31")) * 86_400;
    for patience in 0.. {
        let home = files.0.join(format!("home-{patience}"));
        let listener = Listener::stopping(patience);
        match own::import(&home, std::slice::from_ref(&files.0), now, listener) {
            Err(Failure::Stopped) => assert!(!home.join("versions").exists() && !home.join("manifest.json").exists()),
            made => {
                assert_eq!(made.unwrap().version, 1);
                assert!(patience > 3, "nothing was stopped");
                return;
            }
        }
    }
}

/// The market's rows of some stocks up to a day, as a user has them: each with its factor times a number of the user's.
fn own_file(market: &Market, last: usize, stocks: &[(&str, f64)]) -> String {
    let mut text = format!("{HEADER},factor\n");
    for (code, scale) in stocks {
        let stock = market.stocks.iter().find(|stock| stock.code == *code).unwrap();
        for t in (0..=last).filter(|&t| stock.has_row(t)) {
            let row = stock.row(
                &["date", "open", "high", "low", "close", "volume", "amount"],
                &market.days,
                t,
            );
            let events = stock
                .events
                .iter()
                .filter(|&&event| event <= t && !stock.idle.contains(&t));
            let factor = 2f64.powi(events.count() as i32) * scale;
            let factor = if *scale == 0.0 || stock.idle.contains(&t) {
                String::new()
            } else {
                factor.to_string()
            };
            text += &format!("{code},{},{factor}\n", row.join(","));
        }
    }
    text
}

/// The home of the file's import, in the evening of the last day.
fn imported<'a>(exchange: &'a Exchange, last: usize, stocks: &[(&str, f64)]) -> Home<'a> {
    let home = Home::empty(&exchange.market);
    let files = Folder::of(
        &format!("of-{}", home.root.file_name().unwrap().display()),
        &[("a.csv", own_file(&exchange.market, last, stocks).as_bytes())],
    );
    let now = exchange.evening(last);
    own::import(
        &home.root,
        std::slice::from_ref(&files.0),
        now,
        Arc::<Listener>::default(),
    )
    .unwrap();
    home
}

/// Day by day, the adjusted close over the one before it.
fn returns(store: &Store, code: &str) -> Vec<f64> {
    let adjusted = adjusted(store, code);
    let traded: Vec<f64> = adjusted.into_iter().filter(|price| !price.is_nan()).collect();
    traded.windows(2).map(|pair| pair[1] / pair[0]).collect()
}

fn same_returns(ours: &Store, theirs: &Store, code: &str) {
    let (ours, theirs) = (returns(ours, code), returns(theirs, code));
    assert_eq!(ours.len(), theirs.len(), "{code}");
    let same = ours
        .iter()
        .zip(&theirs)
        .all(|(ours, theirs)| (ours / theirs - 1.0).abs() < 1e-12);
    assert!(same, "{code}: {ours:?} {theirs:?}");
}

const LAST: usize = 11;

/// 600000.SH goes ex before the user's data ends and after; 600010.SH is suspended when it ends, and went ex since its
/// last bar, which the user's data does not say; 600020.SH never does.
fn splitting() -> Exchange {
    let mut stocks = ["600000.SH", "600010.SH", "600020.SH"].map(stock);
    stocks[0].events = vec![5, 15, 20];
    (stocks[1].events, stocks[1].idle) = (vec![10, 18], vec![9, 10, 11, 12, 13]);
    stocks[1].unknown = vec![14]; // the market's preclose does not know of an event on a day without trading
    Exchange::of(Market {
        days: (0..)
            .map(|n| day("2026-10-12") + n)
            .filter(|day| (day + 3).rem_euclid(7) < 5)
            .take(DAYS)
            .collect(),
        stocks: stocks.into(),
        lists: Vec::new(),
        unlisted: Vec::new(),
        mixed: None,
        unindexed: Vec::new(),
        misquoted: Vec::new(),
        misnamed: None,
        garbled: None,
        misfactored: None,
        mislisted: None,
    })
}

#[test]
fn baostock_s_days_go_on_from_the_user_s_without_a_jump_whatever_the_factors_count_from() {
    let exchange = splitting();
    let stocks = [("600000.SH", 7.0), ("600010.SH", 0.25), ("600020.SH", 1.0)];
    let codes = stocks.map(|(code, _)| code.to_string());
    let whole = Home::built(&exchange.market, &Scope::new(false, &[], &codes).unwrap(), 0..DAYS);
    for ends in [vec![DAYS - 1], vec![LAST + 1, 16, DAYS - 1]] {
        let home = imported(&exchange, LAST, &stocks);
        let before = home.store();
        for &t in &ends {
            exchange.update(&home, t);
        }
        let after = home.store();
        assert_eq!(after.calendar(), whole.store().calendar());
        for code in &codes {
            same_returns(&after, &whole.store(), code);
            let own = adjusted(&before, code);
            let same = own
                .iter()
                .zip(adjusted(&after, code))
                .all(|(was, is)| was.to_bits() == is.to_bits());
            assert!(same, "{code}: the user's own days changed");
        }
        assert_eq!(own_until(after.doc()), own_until(before.doc()));
        let kinds: Vec<String> = after.issues().unwrap().into_iter().map(|issue| issue.kind).collect();
        assert!(
            !kinds
                .iter()
                .any(|kind| kind.starts_with("event_") && kind != "event_added"),
            "{kinds:?}"
        );
        assert!(wq_store::validate(&home.root).ok());
    }
}

/// 600010.SH has no factor; 600020.SH has another price on its last day, as adjusted ones are; BaoStock does not know
/// 600998.SH.
#[test]
fn a_stock_that_does_not_go_on_ends_with_the_user_s_data_and_a_row_says_why() {
    let exchange = splitting();
    let home = Home::empty(&exchange.market);
    let mut text = own_file(&exchange.market, LAST, &[("600000.SH", 7.0), ("600010.SH", 0.0)]);
    for &day in &exchange.market.days[..=LAST] {
        for code in ["600020.SH", "600998.SH"] {
            text += &format!("{code},{},3,3,3,3,100,300,1\n", iso(day));
        }
    }
    let files = Folder::of("some-off", &[("a.csv", text.as_bytes())]);
    let paths = std::slice::from_ref(&files.0);
    own::import(&home.root, paths, exchange.evening(LAST), Arc::<Listener>::default()).unwrap();
    for t in [15, DAYS - 1] {
        exchange.update(&home, t);
        let store = home.store();
        let end = |code: &str| {
            let stocks = store.securities().unwrap().iter().flatten();
            day(&stocks.into_iter().find(|stock| stock.code == code).unwrap().last_date)
        };
        let days = &exchange.market.days;
        assert_eq!(
            [end("600000.SH"), end("600010.SH"), end("600020.SH")],
            [days[t], days[8], days[LAST]]
        );
        let issues = store.issues().unwrap();
        let why: BTreeMap<&str, &str> = issues
            .iter()
            .filter(|issue| issue.kind == "own_not_joined")
            .map(|issue| (issue.code.as_str(), issue.detail.as_deref().unwrap()))
            .collect();
        assert_eq!(
            why,
            [
                ("600010.SH", r#"{"reason": "no_factor"}"#),
                ("600020.SH", r#"{"reason": "price"}"#),
                ("600998.SH", r#"{"reason": "not_found"}"#)
            ]
            .into()
        );
    }
}

fn stop(done: Result<update::Outcome, update::Failure>) -> Stop {
    match done {
        Err(update::Failure::Merge(MergeError::Stop(stop))) => stop,
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_update_that_no_stock_goes_on_with_is_refused_and_changes_nothing() {
    let exchange = splitting();
    let home = imported(&exchange, LAST, &[("600000.SH", 0.0), ("600020.SH", 0.0)]);
    assert_eq!(
        stop(exchange.update_for(&home, DAYS - 1, Arc::default())),
        Stop::NoFactors
    );
    assert_eq!(exchange.server.connections(), 0, "nothing to ask BaoStock for");

    let mut days = own_file(&exchange.market, LAST, &[("600020.SH", 1.0)]);
    let last = days.trim_end().rfind('\n').unwrap() + 1;
    let row = days.split_off(last);
    let cells: Vec<&str> = row.split(',').collect();
    days += &format!("{},{},1,1,1,1,100,100,1\n", cells[0], cells[1]);
    let files = Folder::of("all-off", &[("a.csv", days.as_bytes())]);
    let home = Home::empty(&exchange.market);
    let paths = std::slice::from_ref(&files.0);
    own::import(&home.root, paths, exchange.evening(LAST), Arc::<Listener>::default()).unwrap();
    assert_eq!(
        stop(exchange.update_for(&home, DAYS - 1, Arc::default())),
        Stop::NotJoined { stocks: 1 }
    );
    assert_eq!(home.store().id(), 1);

    let unknown = Folder::of(
        "unknown",
        &[("a.csv", days.replace("600020.SH", "600998.SH").as_bytes())],
    );
    let home = Home::empty(&exchange.market);
    let paths = std::slice::from_ref(&unknown.0);
    own::import(&home.root, paths, exchange.evening(LAST), Arc::<Listener>::default()).unwrap();
    assert_eq!(
        stop(exchange.update_for(&home, DAYS - 1, Arc::default())),
        Stop::NoFactors
    );
    assert_eq!(home.store().id(), 1);
}

/// The user's stock has no bar on the first five days; BaoStock has them.
#[test]
fn more_stocks_come_with_all_days_and_the_user_s_own_stay_as_they_are() {
    let exchange = splitting();
    let home = Home::empty(&exchange.market);
    let text = own_file(&exchange.market, LAST, &[("600000.SH", 7.0), ("600020.SH", 1.0)]);
    let early =
        |line: &&str| !(line.starts_with("600000") && (0..5).any(|t| line.contains(&iso(exchange.market.days[t]))));
    let text: String = text.lines().filter(early).map(|line| format!("{line}\n")).collect();
    let files = Folder::of("more", &[("a.csv", text.as_bytes())]);
    let paths = std::slice::from_ref(&files.0);
    own::import(&home.root, paths, exchange.evening(LAST), Arc::<Listener>::default()).unwrap();
    let own = adjusted(&home.store(), "600000.SH");
    exchange.extend(&home, &Scope::every_stock(), LAST);
    let store = home.store();
    assert_eq!(store.codes().len(), 3);
    let after = adjusted(&store, "600000.SH");
    assert!(own.iter().zip(&after).all(|(was, is)| was.to_bits() == is.to_bits()));
    assert_eq!(returns(&store, "600010.SH").len(), 8, "its bars of all days");
    assert_eq!(own_until(store.doc()), Some(exchange.market.days[LAST]));
}
