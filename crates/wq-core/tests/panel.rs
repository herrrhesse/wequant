//! What a panel reads from a data home (its fields one by one are in evaluate.rs): its days and stocks, the state of
//! each day, weeks and months, the anomalies it notes or leaves out, and what it refuses to load.

mod common;

use common::home::{Home, Stock, weekdays};
use common::stored;
use wq_core::panel::{Load, Panel, PanelError, Period};
use wq_store::date::{iso, parse_iso};
use wq_store::roles::Issue;
use wq_store::{Store, VersionMeta, Writer, fields};

/// No value.
const N: f64 = f64::NAN;

/// Three stocks over two weeks from Monday 26 January 2026: one with a spread and a day without a bar, one listed on
/// the third day, one with a bar every day.
fn home() -> Home {
    let days = weekdays("2026-01-26", 10);
    let first = Stock {
        spread: 0.5,
        ..Stock::new(
            "000002.SZ",
            "甲",
            &[10.0, 11.0, 12.0, 11.0, 13.0, N, 14.0, 12.0, 15.0, 16.0],
        )
    };
    let late = Stock::new(
        "600001.SH",
        "乙",
        &[N, N, 20.0, 20.0, 20.0, 20.0, 20.0, 20.0, 20.0, 20.0],
    );
    Home::new(days, vec![first, late, Stock::new("000001.SZ", "丙", &[5.0; 10])])
}

fn day(text: &str) -> i32 {
    parse_iso(text).unwrap()
}

fn every(store: &Store) -> Panel<'_> {
    Panel::load(store, Load::default()).unwrap()
}

fn refusal<T>(found: Result<T, PanelError>) -> (Option<&'static str>, String) {
    match found {
        Ok(_) => panic!("read"),
        Err(PanelError::NotInPanel { code, message }) => (Some(code), message),
        Err(PanelError::Invalid(message)) => (None, message),
        Err(other) => panic!("{other}"),
    }
}

/// The values of a column, no value as 0 (which no price here is).
fn shown(cells: &[f64]) -> Vec<f64> {
    cells.iter().map(|v| if v.is_nan() { 0.0 } else { *v }).collect()
}

#[test]
fn a_panel_holds_the_days_and_the_stocks_asked_for() {
    let (_folder, store) = stored(&home(), "asked");
    let codes = ["600001.SH".to_string(), "000001.SZ".to_string()];
    let load = Load {
        start: Some(day("2026-01-31")), // a Saturday
        end: Some(day("2026-02-04")),
        codes: Some(&codes),
        ..Load::default()
    };
    let panel = Panel::load(&store, load).unwrap();
    assert_eq!(panel.codes(), codes);
    let days: Vec<String> = panel.dates().iter().map(|&d| iso(d)).collect();
    assert_eq!(days, ["2026-02-02", "2026-02-03", "2026-02-04"]);
    assert_eq!(panel.calendar_offset(), 5);
    assert_eq!(panel.after(), Some(day("2026-02-05")));
    assert!(!panel.to_the_end());
    assert_eq!(panel.row(day("2026-02-03")).unwrap(), 1);
    let (code, message) = refusal(panel.row(day("2026-02-01")));
    assert_eq!(code, Some("not_a_trading_day"));
    assert_eq!(message, "2026-02-01 is not a trading day of this panel");
    assert_eq!(panel.boards(), ["main", "main"]);
    assert_eq!(panel.exchanges(), ["SH", "SZ"]);
    assert_eq!(panel.index_close("000300.SH").unwrap(), [3005.0, 3006.0, 3007.0]);
    // the store's last day has no day after it, unless a calendar tells one
    let after = Some(day("2026-02-10"));
    assert_eq!(every(&store).after(), None);
    let told = Panel::load(
        &store,
        Load {
            after,
            ..Load::default()
        },
    );
    assert_eq!(told.unwrap().after(), after);
}

#[test]
fn what_a_panel_cannot_hold_is_refused() {
    let (_folder, store) = stored(&home(), "refused");
    let load = |start: Option<&str>, end: Option<&str>, codes: &[&str], exclude: &[&str]| {
        let codes: Vec<String> = codes.iter().map(ToString::to_string).collect();
        refusal(Panel::load(
            &store,
            Load {
                start: start.map(day),
                end: end.map(day),
                codes: (!codes.is_empty()).then_some(&codes),
                exclude,
                after: None,
            },
        ))
    };
    let not_a_day = |message: &str| (Some("not_a_trading_day"), message.to_string());
    assert_eq!(
        load(Some("2026-01-31"), Some("2026-02-01"), &[], &[]),
        not_a_day("no trading day in [2026-01-31, 2026-02-01]")
    );
    assert_eq!(
        load(Some("2026-02-07"), None, &[], &[]),
        not_a_day("no trading day in [2026-02-07, None]")
    );
    let unknown = "unknown codes: ['999999.SH', '600001']";
    assert_eq!(
        load(None, None, &["600001.SH", "999999.SH", "600001"], &[]),
        (Some("unknown_code"), unknown.to_string())
    );
    assert_eq!(
        load(None, None, &["600001.SH", "600001.SH"], &[]),
        (None, "duplicate codes in ['600001.SH', '600001.SH']".to_string())
    );
    let levels = "['bogus'] are not anomaly levels ('error', 'suspicious', 'notice')";
    assert_eq!(load(None, None, &[], &["error", "bogus"]), (None, levels.to_string()));
    let panel = every(&store);
    let raw = "'st' is not one of ('open', 'high', 'low', 'close', 'preclose', 'volume', 'amount', 'turn')";
    assert_eq!(refusal(panel.raw("st")), (None, raw.to_string()));
    let price = "'volume' is not a price field ('open', 'high', 'low', 'close', 'preclose')";
    assert_eq!(refusal(panel.adjusted("volume")), (None, price.to_string()));
}

#[test]
fn a_day_is_traded_suspended_or_before_the_listing() {
    let (_folder, store) = stored(&home(), "status");
    let panel = every(&store);
    let days = |mask: &wq_store::Matrix<bool>, col: usize| -> Vec<usize> {
        let days = mask.column(col).iter().enumerate();
        days.filter(|(_, is)| **is).map(|(row, _)| row).collect()
    };
    let (gap, late) = (1, 2); // the columns are in the order of the codes
    assert_eq!(days(panel.suspended().unwrap(), gap), [5]);
    assert_eq!(days(panel.traded().unwrap(), gap), [0, 1, 2, 3, 4, 6, 7, 8, 9]);
    assert_eq!(days(panel.listed().unwrap(), gap).len(), 10);
    assert_eq!(days(panel.listed().unwrap(), late), [2, 3, 4, 5, 6, 7, 8, 9]);
    assert_eq!(days(panel.missing().unwrap(), gap), Vec::<usize>::new());
}

/// A later version's stocks may be on the axis after those before them, and one it does not hold any more stays there;
/// a panel has those it holds, by code.
#[test]
fn a_panel_of_every_stock_has_those_the_version_holds_by_code() {
    let (folder, before) = stored(
        &Home {
            stocks: home().stocks.into_iter().rev().collect(),
            ..home()
        },
        "axis",
    );
    assert_eq!(before.codes(), ["600001.SH", "000002.SZ", "000001.SZ"]);
    assert_eq!(every(&before).codes(), ["000001.SZ", "000002.SZ", "600001.SH"]);
    let gone = "000002.SZ";
    commit_changing(&folder.0, fields::SECURITIES, |base, writer| {
        let mut securities = base.securities().unwrap().to_vec();
        securities[base.column_of(gone).unwrap()] = None;
        writer.put_securities(&securities).unwrap();
    });
    let store = Store::open(&folder.0).unwrap();
    assert!(store.column_of(gone).is_some());
    assert_eq!(every(&store).codes(), ["000001.SZ", "600001.SH"]);
    let asked = [gone.to_string()];
    let load = Load {
        codes: Some(&asked),
        ..Load::default()
    };
    let unknown = "unknown codes: ['000002.SZ']".to_string();
    assert_eq!(refusal(Panel::load(&store, load)), (Some("unknown_code"), unknown));
}

/// Commits a version of root that keeps every file and grid of the current one but changed, which put writes anew.
fn commit_changing(root: &std::path::Path, changed: &str, put: impl FnOnce(&Store, &mut Writer)) {
    let base = Store::open(root).unwrap();
    let doc = base.doc();
    let mut writer = Writer::begin(root).unwrap();
    for key in doc.files.keys().chain(doc.grid.keys()).filter(|key| *key != changed) {
        writer.keep(key).unwrap();
    }
    put(&base, &mut writer);
    writer.commit(VersionMeta::new("test")).unwrap();
}

/// A close above the up limit or below the down limit, which the checks of the data would not let through but a
/// version can hold, is at neither; a day without limits has infinite ones.
#[test]
fn only_a_close_at_a_limit_is_at_it() {
    let stock = Stock::new("000001.SZ", "甲", &[10.0, 11.0, 12.2, 10.98, 9.0, 9.0]);
    let (folder, _) = stored(&Home::new(weekdays("2026-01-05", 6), vec![stock]), "limits");
    commit_changing(&folder.0, "limit_state", |base, writer| {
        let mut state = base.field::<i8>("limit_state").unwrap().matrix(0..6).unwrap();
        state.set(5, 0, fields::FREE);
        writer.put_field("limit_state", &state).unwrap();
    });
    let store = Store::open(&folder.0).unwrap();
    let panel = every(&store);
    // the limits of the third day are 12.1 and 9.9, of the fourth 13.42 and 10.98, of the fifth 12.078 and 9.882
    assert_eq!(
        panel.limit_up().unwrap().data(),
        [false, true, false, false, false, false]
    );
    assert_eq!(
        panel.limit_down().unwrap().data(),
        [false, false, false, true, false, false]
    );
    assert_eq!(panel.limit_up_price().unwrap().get(5, 0), f64::INFINITY);
    assert_eq!(panel.limit_down_price().unwrap().get(5, 0), f64::NEG_INFINITY);
    assert_eq!(
        panel.limit_known().unwrap().data(),
        [false, true, true, true, true, true]
    );
}

/// The first week of the stock with a gap is 10 11 12 11 13, the second 14 12 15 16 after a day without a bar; each
/// open is 0.5 below the close, each high 1 above, each low 1 below.
#[test]
fn a_week_s_bar_is_made_of_the_days_it_traded() {
    let (_folder, store) = stored(&home(), "weeks");
    let panel = every(&store);
    let weeks = panel.periods(Period::Week);
    assert_eq!((weeks.first_rows(), weeks.end_rows()), (&[0, 5][..], &[4, 9][..]));
    let bar = |field: &str| shown(weeks.raw(field).unwrap().column(1));
    assert_eq!(bar("open"), [9.5, 13.5]);
    assert_eq!(bar("high"), [14.0, 17.0]);
    assert_eq!(bar("low"), [9.0, 11.0]);
    assert_eq!(bar("close"), [13.0, 16.0]);
    assert_eq!(bar("preclose"), [0.0, 13.0]); // nothing before the first week
    assert_eq!(bar("volume"), [5e6, 4e6]);
    assert_eq!(bar("amount"), [57e6, 57e6]);
    // the month of the last day has not ended: Monday is still February
    let months = panel.periods(Period::Month);
    assert_eq!((months.first_rows(), months.end_rows()), (&[0][..], &[4][..]));
    let read = months.to_days(months.raw("close").unwrap()).unwrap();
    assert_eq!(
        shown(read.column(1)),
        [0.0, 0.0, 0.0, 0.0, 13.0, 0.0, 13.0, 13.0, 13.0, 13.0]
    );
}

/// A panel that ends on a Thursday has not seen its week end, unless Friday is known to be no trading day.
#[test]
fn a_week_ends_only_when_the_next_trading_day_is_of_another() {
    let home = home();
    let (_folder, store) = stored(&home, "thursday");
    let until = |end: &str| {
        let load = Load {
            end: Some(day(end)),
            ..Load::default()
        };
        Panel::load(&store, load)
            .unwrap()
            .periods(Period::Week)
            .end_rows()
            .to_vec()
    };
    assert_eq!(until("2026-02-05"), [4]);
    assert_eq!(until("2026-02-06"), [4, 9]);
    let short = Home::new(home.days[..4].to_vec(), vec![Stock::new("000001.SZ", "甲", &[5.0; 4])]);
    let (_folder, store) = stored(&short, "holiday");
    let ends = |after: Option<&str>| {
        let load = Load {
            after: after.map(day),
            ..Load::default()
        };
        Panel::load(&store, load)
            .unwrap()
            .periods(Period::Week)
            .end_rows()
            .to_vec()
    };
    assert_eq!(ends(None), Vec::<usize>::new());
    assert_eq!(ends(Some("2026-02-02")), [3]);
}

/// What a note marks: a kind with a class is an anomaly of its cell, one of a day without trading of the next one's,
/// and one that no run reads of none.
#[test]
fn a_note_of_a_kind_with_a_class_marks_its_cell() {
    let days = home().days;
    let home = home()
        .noted("000002.SZ", days[1], "price_order")
        .noted("000002.SZ", days[4] + 1, "price_noted") // a Saturday
        .noted("000002.SZ", days[2], "code_malformed");
    let (_folder, store) = stored(&home, "noted");
    let cells = |exclude: &[&str]| {
        let load = Load {
            exclude,
            ..Load::default()
        };
        let panel = Panel::load(&store, load).unwrap();
        let cells = panel.anomalies().unwrap().iter();
        let cells: Vec<_> = cells
            .map(|cell| (cell.row, cell.col, cell.kind.clone(), cell.excluded))
            .collect();
        let gone: Vec<bool> = [0, 1]
            .map(|row| panel.raw("close").unwrap().get(row, 1).is_nan())
            .into();
        (cells, gone, panel.missing().unwrap().get(1, 1))
    };
    let marked = |excluded| {
        vec![
            (1, 1, "price_order".to_string(), excluded),
            (5, 1, "price_noted".to_string(), false),
        ]
    };
    assert_eq!(cells(&[]), (marked(false), vec![false, false], false));
    // a day left out reads as one whose data is missing
    assert_eq!(cells(&["error"]), (marked(true), vec![false, true], true));
}

/// The whole panel, and one of some of its days and stocks in another order, each with a day left out.
#[test]
fn a_number_read_alone_is_the_one_in_the_matrix() {
    let mut home = home();
    home.stocks[1].factors = vec![(0, 1.0), (3, 1.25), (7, 1.5)];
    let noted = home.days[6];
    let (_folder, store) = stored(&home.noted("000002.SZ", noted, "price_order"), "alone");
    let codes = ["600001.SH".to_string(), "000002.SZ".to_string()];
    let part = Load {
        start: Some(day("2026-01-28")),
        end: Some(day("2026-02-05")),
        codes: Some(&codes),
        ..Load::default()
    };
    for load in [Load::default(), part] {
        let load = Load {
            exclude: &["error"],
            ..load
        };
        let panel = Panel::load(&store, load).unwrap();
        let pairs = [
            (panel.raw("open"), panel.read_price("open")),
            (panel.raw("preclose"), panel.read_price("preclose")),
            (panel.raw("amount"), panel.read_amount()),
            (panel.factor(), panel.read_factor()),
            (panel.limit_up_price(), panel.read_limit_up()),
            (panel.limit_down_price(), panel.read_limit_down()),
        ];
        for (at, (matrix, reader)) in pairs.into_iter().enumerate() {
            let (matrix, reader) = (matrix.unwrap(), reader.unwrap());
            for (row, col) in (0..matrix.rows()).flat_map(|row| (0..matrix.cols()).map(move |col| (row, col))) {
                let (in_it, alone) = (matrix.get(row, col), reader.get(row, col));
                assert_eq!(
                    in_it.to_bits(),
                    alone.to_bits(),
                    "{at}: {in_it} and {alone} at {row}, {col}"
                );
            }
        }
    }
}

#[test]
fn a_note_a_panel_cannot_place_is_refused() {
    let noted = |kind: &str| home().noted("000001.SZ", home().days[1], kind);
    let refused = |home: &Home, name: &str| {
        let (_folder, store) = stored(home, name);
        let panel = every(&store);
        assert!(panel.raw("close").is_ok(), "nothing is left out");
        refusal(panel.anomalies().map(|_| ())).1
    };
    let unknown = "data_issues has anomaly rows of kinds ISSUE_KINDS does not classify: ['a_new_kind']";
    assert_eq!(refused(&noted("a_new_kind"), "unknown"), unknown);
    let mut undated = noted("price_noted");
    undated.issues = vec![Issue {
        date: "2026-13-01".into(),
        ..undated.issues[0].clone()
    }];
    let no_date = "data_issues row of 000001.SZ has the date '2026-13-01', which is no date";
    assert_eq!(refused(&undated, "undated"), no_date);
}
