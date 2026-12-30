//! The day a holding of a delisted stock is handled (Panel::delistings), on a week worked out by hand.

mod common;

use common::Scratch;
use common::home::{Home, Stock, weekdays};
use wq_core::panel::{Load, Panel};
use wq_store::Store;
use wq_store::date::iso;

const GAP: f64 = f64::NAN;

/// From Monday 5 to Friday 9 January 2026.
#[test]
fn a_stock_leaves_on_its_official_day_or_the_day_after_its_last_bar() {
    let stock = |code, close: [f64; 5], left| Stock {
        left,
        ..Stock::new(code, "演示", &close)
    };
    let stocks = vec![
        // its last bar on Tuesday, its official day Thursday
        stock(
            "000001.SZ",
            [9.0, 9.0, GAP, GAP, GAP],
            Some(("forced", Some("2026-01-08"))),
        ),
        // its official day is a Saturday after the data
        stock(
            "000002.SZ",
            [9.0, 9.0, 9.0, GAP, GAP],
            Some(("merger", Some("2026-01-10"))),
        ),
        // no official dates: the day after its last bar, which is a guess
        stock("000003.SZ", [9.0, 9.0, GAP, GAP, GAP], Some(("unknown", None))),
        // it still traded after its official day
        stock(
            "000004.SZ",
            [9.0, 9.0, 9.0, 9.0, GAP],
            Some(("forced", Some("2026-01-07"))),
        ),
        // suspended, not gone
        stock("000005.SZ", [9.0, GAP, GAP, GAP, GAP], None),
        // nor is this one, though it has no official dates
        stock("000006.SZ", [9.0, 9.0, GAP, GAP, GAP], Some(("suspension", None))),
    ];
    let scratch = Scratch::empty("delistings");
    Home::new(weekdays("2026-01-05", 5), stocks).write(&scratch.0);
    let store = Store::open(&scratch.0).unwrap();
    let panel = Panel::load(&store, Load::default()).unwrap();
    let found = panel.delistings().unwrap();
    let told: Vec<_> = found
        .iter()
        .map(|left| {
            let code = panel.codes()[left.col].as_str();
            (
                code,
                left.day.map(iso),
                left.approximate,
                left.last_bar,
                left.kind.as_str(),
            )
        })
        .collect();
    let day = |day: &str| Some(day.to_string());
    assert_eq!(
        told,
        [
            ("000001.SZ", day("2026-01-08"), false, Some(1), "forced"),
            ("000002.SZ", None, false, Some(2), "merger"),
            ("000003.SZ", day("2026-01-07"), true, Some(1), "unknown"),
            ("000004.SZ", day("2026-01-09"), false, Some(3), "forced"),
            ("000006.SZ", None, false, Some(1), "suspension"),
        ]
    );
}
