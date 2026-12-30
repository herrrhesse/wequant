//! A run's tables in a record: the same for the same run, and what no run has is refused, writing and reading.

mod common;

use std::fs;

use common::Scratch;
use wq_core::account::{Day, Holding, Ledger, Order, Reason, Status};
use wq_core::record::{Frames, Judged, Step, Tables, parts};
use wq_store::{Error, RecordFile, TableData, record_bytes};

fn scratch(name: &str) -> Scratch {
    let dir = Scratch(std::env::temp_dir().join(format!("wq-core-record-{name}-{}", std::process::id())));
    fs::create_dir_all(&dir.0).unwrap();
    dir
}

fn day(row: usize) -> Day {
    Day {
        row,
        equity: 1000.0,
        cash: 500.0,
        bought: 0.0,
        sold: 0.0,
    }
}

/// Two days of a run that holds one stock: on rows from `first` on, the stock in column `col` of `stocks`.
fn held(first: usize, stocks: &[&str], col: usize) -> Frames {
    let order = Order {
        row: first + 1,
        col,
        status: Status::Partial,
        side: "buy",
        requested: 200.0,
        shares: 100.0,
        price: Some(5.0),
        value: 500.0,
        day_amount: None,
        commission: 5.0,
        stamp_tax: 0.0,
        transfer_fee: 0.0,
        slippage: 0.5,
        reason: Some(Reason::Cash),
    };
    let holding = Holding {
        row: first + 1,
        col,
        shares: 100.0,
        value: 500.0,
    };
    Frames {
        dates: (100 - first as i32..110).collect(),
        codes: stocks.iter().map(|code| (*code).to_string()).collect(),
        ledger: Ledger {
            daily: vec![day(first), day(first + 1)],
            positions: vec![holding],
            orders: vec![order],
            delisted: Vec::new(),
        },
        funnel: vec![Step {
            row: first,
            step: "条件".into(),
            passed: 1,
            left: None,
        }],
        ..Frames::default()
    }
}

#[test]
fn a_run_has_the_same_tables_whatever_the_panel_holds_beside_it() {
    let alone = parts(&held(0, &["600000.SH"], 0)).unwrap();
    let among = parts(&held(7, &["000001.SZ", "600000.SH", "688001.SH"], 1)).unwrap();
    assert!(alone == among);
}

/// On its own days and the stocks it names; an amount that is not known is none, not a number that is none.
#[test]
fn a_run_reads_back_as_it_was() {
    let run = held(0, &["600000.SH"], 0);
    let dir = scratch("back");
    let path = dir.0.join("a.wqrun");
    let made = parts(&held(7, &["000001.SZ", "600000.SH"], 1)).unwrap();
    fs::write(&path, record_bytes(&made).unwrap()).unwrap();
    let file = RecordFile::open(&path).unwrap();
    let tables = Tables::of(&file).unwrap();
    assert_eq!((&tables.dates[..], &tables.codes), (&[100, 101][..], &run.codes));
    assert_eq!(tables.ledger().unwrap(), run.ledger);
    assert_eq!(tables.funnel().unwrap(), run.funnel);
}

#[test]
fn what_the_columns_cannot_hold_is_refused() {
    let mut large = held(0, &["600000.SH"], 0);
    large.funnel[0].passed = 1 << 31;
    let mut many = held(0, &["600000.SH"], 0);
    let judged = |i| Judged {
        name: format!("{i}").into(),
        verdicts: vec![],
    };
    many.verdicts = (0..1 << 15).map(judged).collect();
    let nameless = held(0, &["not a code"], 0);
    for frames in [large, many, nameless] {
        assert!(matches!(parts(&frames), Err(Error::Invalid(_))));
    }
}

/// Its sha256 is right, so what wrote it was no WeQuant of this format.
#[test]
fn a_table_that_says_what_no_record_does_is_damage() {
    let positions = |date: i32, code: i32| {
        let table = TableData::new(1).column("date", &[date]).unwrap();
        let table = table.column("code", &[code]).unwrap();
        table.column("shares", &[1.0]).unwrap().column("value", &[1.0]).unwrap()
    };
    let funnel = |step: i16, passed: i32| {
        let table = TableData::new(1).column("date", &[100i32]).unwrap();
        let table = table.column("step", &[step]).unwrap();
        table
            .column("passed", &[passed])
            .unwrap()
            .column("left", &[-1i32])
            .unwrap()
    };
    let ends = |end: u32| TableData::new(1).column("end", &[end]).unwrap().bytes();
    let daily = |days: &[i32]| {
        let amounts = vec![1.0; days.len()];
        let table = TableData::new(days.len()).column("date", days).unwrap();
        let columns = ["equity", "cash", "bought", "sold"].iter();
        let table = columns.fold(table, |table, name| table.column(name, &amounts).unwrap());
        table.bytes()
    };
    let cases = [
        ("a day of no run day", "positions", positions(99, 0).bytes()),
        ("a stock beyond the codes", "positions", positions(100, 1).bytes()),
        ("no stock", "positions", positions(100, -1).bytes()),
        ("a text beyond the texts", "funnel", funnel(9, 1).bytes()),
        ("no text", "funnel", funnel(-1, 1).bytes()),
        ("no number", "funnel", funnel(0, -1).bytes()),
        ("not its columns", "funnel", positions(100, 0).bytes()),
        ("no table", "funnel", b"a text".to_vec()),
        (
            "a column of another type",
            "codes",
            TableData::new(1).column("code", &[1i32]).unwrap().bytes(),
        ),
        ("texts that end beyond their bytes", "texts", ends(99)),
        ("texts that are none", "utf8", vec![0xff; 40]),
        ("days that go back", "daily", daily(&[101, 100, 101])),
        ("a day twice", "daily", daily(&[100, 100, 101])),
        ("a grid", "codes", wq_store::grid_bytes(0, 1, 1, &[1i32])),
        ("an unknown side", "utf8", "Buycashpartial条件".into()),
        ("an unknown reason", "utf8", "buyCashpartial条件".into()),
        ("an unknown status", "utf8", "buycashPartial条件".into()),
    ];
    let whole = parts(&held(0, &["600000.SH"], 0)).unwrap();
    let dir = scratch("damage");
    let read = |parts: &[(&str, Vec<u8>)]| {
        let path = dir.0.join("a.wqrun");
        fs::write(&path, record_bytes(parts).unwrap()).unwrap();
        let file = RecordFile::open(&path).unwrap();
        let tables = Tables::of(&file)?;
        tables.ledger().and_then(|_| tables.funnel()).map(|_| ())
    };
    read(&whole).unwrap();
    let with = |name: &str, bytes: &[u8]| {
        let part = |(part, had): &(&'static str, Vec<u8>)| match *part == name {
            true => (*part, bytes.to_vec()),
            false => (*part, had.clone()),
        };
        whole.iter().map(part).collect::<Vec<_>>()
    };
    read(&with("daily", &daily(&[100, 101, 102]))).unwrap();
    read(&with("positions", &positions(100, 0).bytes())).unwrap();
    read(&with("funnel", &funnel(0, 1).bytes())).unwrap();
    for (what, name, bytes) in cases {
        assert!(matches!(read(&with(name, &bytes)), Err(Error::Format { .. })), "{what}");
    }
    for missing in [
        "codes",
        "texts",
        "utf8",
        "daily",
        "positions",
        "orders",
        "delisted",
        "funnel",
    ] {
        let parts: Vec<_> = whole.iter().filter(|(part, _)| *part != missing).cloned().collect();
        assert!(matches!(read(&parts), Err(Error::Format { .. })), "without {missing}");
    }
}
