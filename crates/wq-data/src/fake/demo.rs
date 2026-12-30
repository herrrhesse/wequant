//! The demo market: sixty stocks over the three years 2023 to 2025, every number drawn from a fixed seed and none from a
//! real market. It has every board, ST stocks, a suspension, a delisting and a new listing, runs at the limits, a bonus
//! issue and a dividend, two indexes one of which changes a member, and three rows with something wrong.

use std::collections::BTreeMap;
use std::ops::Range;

use wq_source::fake::Answers;
use wq_store::date::{iso, parse_iso};

use super::{CSI300, CSI500, Course, Market, Quoted, price, weekdays};
use crate::merge::codes::to_baostock;

/// Its first day and its last; the calendar goes on after it.
const SPAN: [&str; 2] = ["2023-01-02", "2025-12-31"];

// Days are counted from the first one.
/// Locked at the upper limit, and at the lower one.
const HOT: (&str, [Range<usize>; 2]) = ("600030.SH", [120..127, 380..386]);
const SLUMP: (&str, Range<usize>) = ("000041.SZ", 200..205);
const ST: [(&str, Range<usize>); 2] = [("600060.SH", 150..450), ("000031.SZ", 0..usize::MAX)];
const SUSPENDED: (&str, Range<usize>) = ("000061.SZ", 300..312);
/// Its last day; it rises hard before, so that a momentum strategy holds it.
const DELISTED: (&str, usize) = ("600070.SH", 520);
/// Its first day; there are no limits on the first five.
const LISTED: (&str, usize) = ("300042.SZ", 330);
/// Ten shares for ten.
const BONUS: (&str, usize) = ("000071.SZ", 250);
/// 0.30 yuan a share.
const DIVIDEND: (&str, usize) = ("600080.SH", 400);
/// A member of 沪深300 leaves and another joins.
const SWAP: usize = 400;
/// The rows with something wrong: no close; an amount that no price of the day gives; no turnover rate.
const PRICELESS: (&str, usize) = ("000081.SZ", 260);
const OVERPAID: (&str, usize) = ("600030.SH", 140);
const TURNLESS: (&str, usize) = ("600090.SH", 200);

/// The answers of the demo market.
pub fn demo() -> Answers {
    let [first, last] = SPAN.map(|day| parse_iso(day).expect("a day"));
    let days: Vec<i32> = weekdays(first..=last).collect();
    let mut draw = Draw(20_230_102);
    let stocks: Vec<(String, Vec<Bar>)> = codes()
        .into_iter()
        .map(|code| {
            let bars = bars(&mut draw, &code, days.len());
            (code, bars)
        })
        .collect();
    let of_index = |boards: [&str; 2]| -> Vec<&(String, Vec<Bar>)> {
        let whole = |code: &str| ![DELISTED.0, LISTED.0].contains(&code);
        let of_board = |code: &str| boards.iter().any(|board| code.starts_with(board));
        stocks
            .iter()
            .filter(|(code, _)| whole(code) && of_board(code))
            .collect()
    };
    let (large, small) = (of_index(["60", "00"]), of_index(["688", "30"]));
    let (large, small) = (&large[..31], &small[..15]);
    let list = |of: &[&(String, Vec<Bar>)]| of.iter().map(|(code, _)| to_baostock(code)).collect::<Vec<_>>();
    let swapped = [&large[..29], &large[30..]].concat();
    let start = parse_iso("2005-04-08").expect("a day");
    let members = BTreeMap::from([
        (
            CSI300.to_string(),
            BTreeMap::from([(start, list(&large[..30])), (days[SWAP], list(&swapped))]),
        ),
        (CSI500.to_string(), BTreeMap::from([(start, list(small))])),
    ]);
    let indexes = [("000300.SH", 3_000_000, &large[..30]), ("000905.SH", 5_000_000, small)];
    let market = Market {
        known: weekdays(parse_iso("1990-12-19").expect("a day")..=parse_iso("2099-12-31").expect("a day")).collect(),
        members,
        indexes: indexes.map(|(code, level, of)| index(code, level, of, &days)).into(),
        stocks: (1..)
            .zip(&stocks)
            .map(|(n, (code, bars))| stock(n, code, bars, &days))
            .collect(),
        days,
    };
    market.answers()
}

fn codes() -> Vec<String> {
    let shanghai = (10..190).step_by(10).map(|n| format!("6{n:05}.SH"));
    let shenzhen = (11..181).step_by(10).map(|n| format!("00{n:04}.SZ"));
    let later = ["001011.SZ", "001021.SZ", "001031.SZ"].map(String::from);
    let chinext = (12..132).step_by(10).map(|n| format!("30{n:04}.SZ"));
    let star = (13..113).step_by(10).map(|n| format!("688{n:03}.SH"));
    shanghai
        .chain(shenzhen)
        .chain(later)
        .chain(chinext)
        .chain(star)
        .collect()
}

/// One stock's day, prices in 0.001 yuan.
struct Bar {
    day: usize,
    prices: [i32; 4],
    before: i32,
    volume: i64,
    turn: f64,
    st: bool,
}

/// A stock's days, from its first to its last; on a suspended one it has no volume.
fn bars(draw: &mut Draw, code: &str, days: usize) -> Vec<Bar> {
    let first = if code == LISTED.0 { LISTED.1 } else { 0 };
    let last = if code == DELISTED.0 { DELISTED.1 } else { days - 1 };
    let (drift, spread) = (0.0004 + 0.0006 * draw.normal(), 0.012 + 0.018 * draw.next());
    let shares = 20_000_000.0 + 380_000_000.0 * draw.next();
    let mut before = fen(5_000.0 + 55_000.0 * draw.next());
    let mut bars = Vec::new();
    for day in first..=last {
        if (code, day) == BONUS {
            before = fen(f64::from(before) / 2.0);
        }
        if (code, day) == DIVIDEND {
            before -= 300;
        }
        let st = ST.iter().any(|(of, days)| *of == code && days.contains(&day));
        let limit = match code {
            _ if code == LISTED.0 && day < first + 5 => 200,
            _ if code.starts_with("30") || code.starts_with("688") => 20,
            _ if st => 5,
            _ => 10,
        };
        let at = |percent: i64| ((i64::from(before) * percent + 500) / 1000 * 10) as i32;
        let (down, up) = (at(100 - limit.min(90)), at(100 + limit));
        let rising = if code == DELISTED.0 && day + 60 > last {
            0.012
        } else {
            0.0
        };
        let change = drift + rising + spread * draw.normal();
        let moved = |from: i32, by: f64| fen(f64::from(from) * (1.0 + by)).clamp(down, up);
        let (open, close) = (
            moved(before, 0.3 * change + 0.004 * draw.normal()),
            moved(before, change),
        );
        let high = moved(open.max(close), 0.008 * draw.normal().abs());
        let low = moved(open.min(close), -0.008 * draw.normal().abs());
        let volume = 100 * (2_000.0 + 60_000.0 * draw.next() * draw.next()) as i64;
        let locked = match code {
            _ if code == HOT.0 && HOT.1.iter().any(|days| days.contains(&day)) => Some(up),
            _ if code == SLUMP.0 && SLUMP.1.contains(&day) => Some(down),
            _ => None,
        };
        let suspended = code == SUSPENDED.0 && SUSPENDED.1.contains(&day);
        let prices = match (suspended, locked) {
            (true, _) => [before; 4],
            (false, Some(price)) => [price; 4],
            (false, None) => [open, high, low, close],
        };
        let volume = if suspended { 0 } else { volume };
        bars.push(Bar {
            day,
            prices,
            before,
            volume,
            turn: volume as f64 / shares * 100.0,
            st,
        });
        before = prices[3];
    }
    bars
}

fn stock(n: usize, code: &str, bars: &[Bar], days: &[i32]) -> Quoted {
    let out = |last: usize| iso(days[last + 1]);
    let row = |bar: &Bar| {
        let [open, high, low, close] = bar.prices;
        let traded = bar.volume > 0;
        let average = (i64::from(high) + i64::from(low) + 2 * i64::from(close)) / 4;
        let amount = bar.volume * average * if (code, bar.day) == OVERPAID { 2 } else { 1 } / 10;
        let turn = traded && (code, bar.day) != TURNLESS;
        let texts = [
            ("open", price(open)),
            ("high", price(high)),
            ("low", price(low)),
            (
                "close",
                if (code, bar.day) == PRICELESS {
                    String::new()
                } else {
                    price(close)
                },
            ),
            ("preclose", price(bar.before)),
            ("volume", bar.volume.to_string()),
            ("amount", format!("{}.{:02}00", amount / 100, amount % 100)),
            (
                "turn",
                match turn {
                    true => format!("{:.6}", bar.turn),
                    false if traded => "-".into(),
                    false => String::new(),
                },
            ),
            ("tradestatus", u8::from(traded).to_string()),
            ("isST", u8::from(bar.st).to_string()),
        ];
        (days[bar.day], BTreeMap::from(texts))
    };
    // the factor from an ex day on: the close before it over the price it opens from
    let factor = |(of, day): (&str, usize)| {
        let ex = bars.windows(2).find(|pair| of == code && pair[1].day == day)?;
        Some((days[day], f64::from(ex[0].prices[3]) / f64::from(ex[1].before)))
    };
    Quoted {
        code: to_baostock(code),
        name: format!("演示{n:02}{}", if code == DELISTED.0 { "退" } else { "" }),
        listed: if code == LISTED.0 {
            iso(days[LISTED.1])
        } else {
            "2010-01-04".into()
        },
        delisted: (code == DELISTED.0).then(|| out(DELISTED.1)),
        close: 0,
        waves: None,
        course: Some(Course {
            bars: bars.iter().map(row).collect(),
            events: [BONUS, DIVIDEND].into_iter().filter_map(factor).collect(),
        }),
    }
}

/// The mean of its stocks' closes, each against its own first.
fn index(code: &str, level: i32, of: &[&(String, Vec<Bar>)], days: &[i32]) -> Quoted {
    let row = |(day, date): (usize, &i32)| {
        let gain = |(_, bars): &&(String, Vec<Bar>)| f64::from(bars[day].prices[3]) / f64::from(bars[0].prices[3]);
        let mean = of.iter().map(gain).sum::<f64>() / of.len() as f64;
        let point = price((f64::from(level) * mean).round() as i32);
        let fields = ["open", "high", "low", "close", "preclose"];
        (*date, fields.map(|field| (field, point.clone())).into())
    };
    Quoted {
        code: to_baostock(code),
        name: code.into(),
        listed: "2005-01-04".into(),
        delisted: None,
        close: 0,
        waves: None,
        course: Some(Course {
            bars: days.iter().enumerate().map(row).collect(),
            events: Vec::new(),
        }),
    }
}

/// Whole 0.01 yuan, in 0.001.
fn fen(li: f64) -> i32 {
    ((li / 10.0).round() as i32).max(1) * 10
}

/// The same numbers on every system: nothing here asks the C library.
struct Draw(u64);

impl Draw {
    /// In [0, 1).
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 11) as f64 / (1_u64 << 53) as f64
    }

    /// About normal, with mean 0 and deviation 1.
    fn normal(&mut self) -> f64 {
        (0..12).map(|_| self.next()).sum::<f64>() - 6.0
    }
}
