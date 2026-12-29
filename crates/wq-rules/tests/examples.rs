//! At least one example of every rule in rules.toml, worked out by hand from the rule's own rates. The prices are made
//! up; prices and fees are in 厘 (0.001 元).

use std::collections::BTreeSet;

use wq_rules::book::FeeTable;
use wq_rules::date::{days_from_civil, iso};
use wq_rules::fees::{Fees, Side, trade_fees};
use wq_rules::limits::{Bar, FREE, LIMITED, price_limit};
use wq_rules::{Board, Exchange, RuleBook, lots};

struct Limited {
    why: &'static str,
    board: Board,
    day: &'static str,
    st: bool,
    /// The listing date, and which day of its listing this one is.
    listed: Option<(&'static str, i32)>,
    preclose: Option<i32>,
    /// The upper and the lower limit; None on a day without any.
    limits: Option<(i64, i64)>,
    rule: &'static str,
}

const LIMITS: &[Limited] = &[
    Limited {
        why: "day 6 after five free listing days takes the normal band; 12350 x 1.1 = 13585 and x 0.9 = 11115 are ties that round up",
        board: Board::Main,
        day: "2023-04-17",
        st: false,
        listed: Some(("2023-04-10", 6)),
        preclose: Some(12_350),
        limits: Some((13_590, 11_120)),
        rule: "band-main-1996",
    },
    Limited {
        why: "the main-board ST band changes from 5% to 10% on 2026-07-06",
        board: Board::Main,
        day: "2026-07-06",
        st: true,
        listed: None,
        preclose: Some(10_000),
        limits: Some((11_000, 9000)),
        rule: "band-main-2026",
    },
    Limited {
        why: "a band without an st rate gives ST stocks the normal rate",
        board: Board::Chinext,
        day: "2020-08-21",
        st: true,
        listed: None,
        preclose: Some(10_000),
        limits: Some((11_000, 9000)),
        rule: "band-chinext-2009",
    },
    Limited {
        why: "the ChiNext band changes from 10% to 20% on 2020-08-24",
        board: Board::Chinext,
        day: "2020-08-24",
        st: false,
        listed: None,
        preclose: Some(10_000),
        limits: Some((12_000, 8000)),
        rule: "band-chinext-2020",
    },
    Limited {
        why: "STAR day 6 after five free listing days takes the 20% band",
        board: Board::Star,
        day: "2019-07-29",
        st: false,
        listed: Some(("2019-07-22", 6)),
        preclose: Some(10_000),
        limits: Some((12_000, 8000)),
        rule: "band-star-2019",
    },
    Limited {
        why: "the BSE 30% band",
        board: Board::Bse,
        day: "2021-12-30",
        st: false,
        listed: None,
        preclose: Some(10_000),
        limits: Some((13_000, 7000)),
        rule: "band-bse-2020",
    },
    Limited {
        why: "free_days = 1: no limit on the listing day",
        board: Board::Main,
        day: "2007-11-05",
        st: false,
        listed: Some(("2007-11-05", 1)),
        preclose: None,
        limits: None,
        rule: "ipo-main-1996",
    },
    Limited {
        why: "first-day band of +44% / -36% around the issue price",
        board: Board::Main,
        day: "2014-02-11",
        st: false,
        listed: Some(("2014-02-11", 1)),
        preclose: Some(10_000),
        limits: Some((14_400, 6400)),
        rule: "ipo-main-2014",
    },
    Limited {
        why: "free_days = 5: day 5 is still free",
        board: Board::Main,
        day: "2023-04-14",
        st: false,
        listed: Some(("2023-04-10", 5)),
        preclose: Some(10_000),
        limits: None,
        rule: "ipo-main-2023",
    },
    Limited {
        why: "ChiNext listing day without a limit (2009 rule)",
        board: Board::Chinext,
        day: "2009-10-30",
        st: false,
        listed: Some(("2009-10-30", 1)),
        preclose: None,
        limits: None,
        rule: "ipo-chinext-2009",
    },
    Limited {
        why: "ChiNext first-day band of +44% / -36%",
        board: Board::Chinext,
        day: "2015-03-24",
        st: false,
        listed: Some(("2015-03-24", 1)),
        preclose: Some(10_000),
        limits: Some((14_400, 6400)),
        rule: "ipo-chinext-2014",
    },
    Limited {
        why: "registration-era ChiNext: day 2 is free",
        board: Board::Chinext,
        day: "2020-08-25",
        st: false,
        listed: Some(("2020-08-24", 2)),
        preclose: Some(10_000),
        limits: None,
        rule: "ipo-chinext-2020",
    },
    Limited {
        why: "STAR: day 5 is still free",
        board: Board::Star,
        day: "2019-07-26",
        st: false,
        listed: Some(("2019-07-22", 5)),
        preclose: Some(10_000),
        limits: None,
        rule: "ipo-star-2019",
    },
    Limited {
        why: "BSE listing day without a limit",
        board: Board::Bse,
        day: "2023-10-27",
        st: false,
        listed: Some(("2023-10-27", 1)),
        preclose: None,
        limits: None,
        rule: "ipo-bse-2020",
    },
];

/// A fill of 1,000 shares at 10 元, and its fees.
struct Filled {
    why: &'static str,
    exchange: Exchange,
    day: &'static str,
    side: Side,
    stamp_tax: i64,
    transfer_fee: i64,
    /// The stamp-tax and the transfer-fee rule in force.
    rules: (&'static str, &'static str),
}

const FEES: &[Filled] = &[
    Filled {
        why: "stamp tax on both sides; SH transfer fee on par value",
        exchange: Exchange::Sh,
        day: "2000-01-04",
        side: Side::Buy,
        stamp_tax: 40_000,
        transfer_fee: 500,
        rules: ("stamp-1998", "transfer-sh-par-1990"),
    },
    Filled {
        why: "stamp tax cut to 0.2%",
        exchange: Exchange::Sh,
        day: "2001-11-16",
        side: Side::Sell,
        stamp_tax: 20_000,
        transfer_fee: 500,
        rules: ("stamp-2001", "transfer-sh-par-1990"),
    },
    Filled {
        why: "SZ transfer fee on turnover: 0.255 yuan rounds half up to 0.26 yuan",
        exchange: Exchange::Sz,
        day: "2005-01-24",
        side: Side::Sell,
        stamp_tax: 10_000,
        transfer_fee: 260,
        rules: ("stamp-2005", "transfer-sz-amount"),
    },
    Filled {
        why: "stamp tax raised to 0.3%",
        exchange: Exchange::Sz,
        day: "2007-05-30",
        side: Side::Buy,
        stamp_tax: 30_000,
        transfer_fee: 260,
        rules: ("stamp-2007", "transfer-sz-amount"),
    },
    Filled {
        why: "stamp tax cut back to 0.1%",
        exchange: Exchange::Sh,
        day: "2008-04-24",
        side: Side::Sell,
        stamp_tax: 10_000,
        transfer_fee: 500,
        rules: ("stamp-2008-04", "transfer-sh-par-1990"),
    },
    Filled {
        why: "stamp tax on sells only; SH transfer fee 0.375 per mille of par: 0.375 yuan rounds up to 0.38 yuan",
        exchange: Exchange::Sh,
        day: "2012-06-01",
        side: Side::Buy,
        stamp_tax: 0,
        transfer_fee: 380,
        rules: ("stamp-2008-09", "transfer-sh-par-2012-06"),
    },
    Filled {
        why: "SH transfer fee 0.3 per mille of par",
        exchange: Exchange::Sh,
        day: "2012-09-03",
        side: Side::Sell,
        stamp_tax: 10_000,
        transfer_fee: 300,
        rules: ("stamp-2008-09", "transfer-sh-par-2012-09"),
    },
    Filled {
        why: "one transfer fee for SH and SZ: 0.02 per mille of turnover",
        exchange: Exchange::Sz,
        day: "2015-08-03",
        side: Side::Buy,
        stamp_tax: 0,
        transfer_fee: 200,
        rules: ("stamp-2008-09", "transfer-2015"),
    },
    Filled {
        why: "sell stamp tax halved to 0.05%; transfer fee 0.01 per mille",
        exchange: Exchange::Sh,
        day: "2023-08-28",
        side: Side::Sell,
        stamp_tax: 5000,
        transfer_fee: 100,
        rules: ("stamp-2023", "transfer-2022"),
    },
];

/// The board, what is asked for, and the most that may be bought of it on 2024-02-20.
const BUYS: &[(Board, i64, i64)] = &[
    (Board::Main, 250, 200),    // lots of 100
    (Board::Chinext, 150, 100), // lots of 100
    (Board::Star, 199, 0),      // 200 at least
    (Board::Bse, 101, 101),     // 100 at least, then any number
];

fn day(text: &str) -> i32 {
    let parts: Vec<u32> = text.split('-').map(|p| p.parse().unwrap()).collect();
    days_from_civil(parts[0] as i32, parts[1], parts[2])
}

#[test]
fn every_rule_has_an_example() {
    let book = RuleBook::packaged();
    let lot = |board: Board| book.lot(board, day("2024-02-20")).unwrap().id.as_str();
    let shown: BTreeSet<&str> = (LIMITS.iter().map(|e| e.rule))
        .chain(FEES.iter().flat_map(|e| [e.rules.0, e.rules.1]))
        .chain(BUYS.iter().map(|&(board, ..)| lot(board)))
        .collect();
    let all: BTreeSet<&str> = (book.band.iter().map(|r| r.id.as_str()))
        .chain(book.new_listing.iter().map(|r| r.id.as_str()))
        .chain(book.lot.iter().map(|r| r.id.as_str()))
        .chain(book.stamp_tax.iter().chain(&book.transfer_fee).map(|r| r.id.as_str()))
        .collect();
    assert_eq!(shown, all);
}

#[test]
fn limits() {
    for e in LIMITS {
        let limit = price_limit(
            RuleBook::packaged(),
            &Bar {
                board: Some(e.board),
                date: day(e.day),
                preclose: e.preclose,
                is_st: Some(e.st),
                list_date: e.listed.map(|(on, _)| day(on)),
                listing_day: e.listed.map(|(_, nth)| nth),
            },
        );
        assert_eq!(limit.up.zip(limit.down), e.limits, "{}", e.why);
        assert_eq!(limit.rule, Some(e.rule), "{}", e.why);
        assert_eq!(
            limit.state,
            if e.limits.is_some() { LIMITED } else { FREE },
            "{}",
            e.why
        );
    }
}

#[test]
fn fees() {
    let book = RuleBook::packaged();
    for e in FEES {
        let on = day(e.day);
        let rules = (book.stamp_tax(e.exchange, on), book.transfer_fee(e.exchange, on));
        assert_eq!(
            (rules.0.unwrap().id.as_str(), rules.1.unwrap().id.as_str()),
            e.rules,
            "{}",
            e.why
        );
        let expected = Fees {
            stamp_tax: e.stamp_tax,
            transfer_fee: e.transfer_fee,
        };
        assert_eq!(
            trade_fees(book, e.exchange, on, e.side, 1000, 10_000),
            Some(expected),
            "{}",
            e.why
        );
    }
}

#[test]
fn lots_of_every_board() {
    for &(board, asked, bought) in BUYS {
        let lot = RuleBook::packaged().lot(board, day("2024-02-20")).unwrap();
        assert_eq!(lots::max_buy(lot, asked), bought, "{asked} of {}", board.name());
    }
}

/// A rule is listed with the day before the next one of its exchange, when that comes inside the span.
#[test]
fn the_fee_rules_of_a_span_of_days() {
    let listed = |from: &str, to: &str| -> Vec<(bool, String, Option<String>)> {
        let spans = RuleBook::packaged().fees_in_force(day(from), day(to));
        spans
            .into_iter()
            .map(|s| (s.table == FeeTable::StampTax, s.rule.id.clone(), s.until.map(iso)))
            .collect()
    };
    let row = |tax: bool, id: &str, until: Option<&str>| (tax, id.to_string(), until.map(str::to_string));
    assert_eq!(
        listed("2023-08-01", "2023-09-29"),
        [
            row(true, "stamp-2008-09", Some("2023-08-27")),
            row(true, "stamp-2023", None),
            row(false, "transfer-2022", None),
        ]
    );
    assert_eq!(
        listed("2012-08-01", "2012-10-31"),
        [
            row(true, "stamp-2008-09", None),
            row(false, "transfer-sh-par-2012-06", Some("2012-08-31")),
            row(false, "transfer-sh-par-2012-09", None),
            row(false, "transfer-sz-amount", None),
        ]
    );
}
