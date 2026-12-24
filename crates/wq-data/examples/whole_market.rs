//! How much memory and time the merges of a data directory of every stock take, on made-up data: a first build of the
//! last days, the year before them, a scope made wider from one stock in eight to all, an update of one day.
//!
//! Run: cargo run --release -p wq-data --example whole_market -- <new dir> [days] [stocks] [last day]
//! Defaults: 1215 days (5 years) and 5600 stocks (at most 6000), one in eight of them listed on the way, up to
//! 2025-12-31. The histories are made and fed one at a time, as a merge reads them from its downloads. Prints JSON per
//! stage: its seconds (without those of making the data) and, on Linux, the most memory the process held during it, in
//! MB. `wq fake-baostock <new dir>/whole` has more days for `wq op data_update` to add.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::json;
use wq_data::merge::{self, Day, Histories, HistoryInput, Params, RawInput};
use wq_source::Table;
use wq_store::Store;
use wq_store::date::{iso, parse_iso};
use wq_store::scope::Scope;

const CLIENT: &str = "0.9.4";
const HISTORY: [&str; 12] = [
    "date",
    "code",
    "open",
    "high",
    "low",
    "close",
    "preclose",
    "volume",
    "amount",
    "turn",
    "tradestatus",
    "isST",
];
const SNAPSHOT: [&str; 18] = [
    "date",
    "code",
    "open",
    "high",
    "low",
    "close",
    "preclose",
    "volume",
    "amount",
    "adjustflag",
    "turn",
    "tradestatus",
    "pctChg",
    "peTTM",
    "pbMRQ",
    "psTTM",
    "pcfNcfTTM",
    "isST",
];
const FACTORS: [&str; 5] = [
    "code",
    "dividOperateDate",
    "foreAdjustFactor",
    "backAdjustFactor",
    "adjustFactor",
];
const BASIC: [&str; 6] = ["code", "code_name", "ipoDate", "outDate", "type", "status"];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = PathBuf::from(args.first().expect("a directory to make"));
    assert!(!root.exists(), "{} is there already", root.display());
    let number = |at: usize, default: usize| args.get(at).map_or(default, |n| n.parse().expect("a number"));
    let last = args.get(3).map_or("2025-12-31", String::as_str);
    let (days, stocks) = (weekdays(number(1, 1215) + 1, last), number(2, 5600));
    let (&new, days) = days.split_last().unwrap();
    let mut market = Market::new(stocks, days);
    widened(&mut market, &root.join("part"), days);
    let root = root.join("whole");
    in_two_pieces(&mut market, &root, days);

    let raw = RawInput {
        client: CLIENT.into(),
        snapshots: BTreeMap::from([(new, Day::read(new, &market.snapshot(new), CLIENT).unwrap())]),
        ..RawInput::default()
    };
    let params = Params {
        days: vec![new],
        factor_codes: Vec::new(),
    };
    let stage = Stage::start("update".into());
    let plan = merge::plan(&Store::open(&root).unwrap(), raw, &params).unwrap();
    merge::commit(&root, plan, None).unwrap();
    stage.end();
    println!("{}", json!({ "days": days.len(), "stocks": stocks }));
}

/// A build of one stock in eight, then the others over all the days.
fn widened(market: &mut Market, root: &Path, days: &[i32]) {
    let eighth = market.stocks.iter().step_by(8).map(|stock| stock.code.clone());
    let eighth = Scope::new(false, &[], &eighth.collect::<Vec<_>>()).unwrap();
    let build = Histories::first_build(root, &eighth, days, market.input()).unwrap();
    fill("build of an eighth", build, market, root);
    let store = Store::open(root).unwrap();
    let every = (&Scope::every_stock(), "every stock");
    let wider = Histories::widening(&store, every, days[0], (market.basic(), CLIENT)).unwrap();
    fill("wider scope", wider, market, root);
}

/// A build of every stock without its first year (or half), then that.
fn in_two_pieces(market: &mut Market, root: &Path, days: &[i32]) {
    let (year, later) = days.split_at(243.min(days.len() / 2));
    let build = Histories::first_build(root, &Scope::every_stock(), later, market.input()).unwrap();
    fill("build", build, market, root);
    let store = Store::open(root).unwrap();
    let earlier = Histories::earlier(&store, year, market.input()).unwrap();
    fill("a year before", earlier, market, root);
}

/// Feed a merge its histories and commit it.
fn fill(name: &str, mut histories: Histories, market: &mut Market, root: &Path) {
    let wanted = histories.stocks().to_vec();
    let place: BTreeMap<String, usize> = (0..).zip(&market.stocks).map(|(at, s)| (s.code.clone(), at)).collect();
    let mut stage = Stage::start(format!("{name}: feed"));
    for stock in &wanted {
        let history = stage.apart(|| market.history(place[&stock.code], (stock.first, stock.last)));
        histories.stock(&stock.code, &history).unwrap();
    }
    stage.end();
    let factors: BTreeMap<String, Table> = wanted.iter().map(|s| market.factors(place[&s.code])).collect();
    let stage = Stage::start(format!("{name}: finish"));
    let plan = histories.finish(&factors).unwrap();
    let issues: usize = plan.added.values().sum();
    stage.end();
    let stage = Stage::start(format!("{name}: commit"));
    merge::commit(root, plan, None).unwrap();
    stage.end();
    println!("{}", json!({ "merge": name, "stocks": wanted.len(), "issues": issues }));
}

/// A stage's clock and peak: made-up data made in between is timed apart.
struct Stage {
    name: String,
    began: Instant,
    apart: Duration,
}

impl Stage {
    fn start(name: String) -> Stage {
        let _ = std::fs::write("/proc/self/clear_refs", "5"); // the peak counts from here (Linux)
        Stage {
            name,
            began: Instant::now(),
            apart: Duration::ZERO,
        }
    }

    fn apart<T>(&mut self, make: impl FnOnce() -> T) -> T {
        let began = Instant::now();
        let made = make();
        self.apart += began.elapsed();
        made
    }

    fn end(self) {
        let seconds = (self.began.elapsed() - self.apart).as_secs_f64();
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let peak = status.lines().find_map(|line| line.strip_prefix("VmHWM:"));
        let peak = peak.and_then(|kb| kb.trim().trim_end_matches(" kB").parse::<u64>().ok());
        let seconds = (seconds * 10.0).round() / 10.0;
        println!(
            "{}",
            json!({ "stage": self.name, "seconds": seconds, "peak_mb": peak.map(|kb| kb / 1024) })
        );
    }
}

struct Stock {
    code: String,
    text: String,
    first: usize,
    close: i64, // fen
}

struct Market {
    days: Vec<i32>,
    stocks: Vec<Stock>,
    listed: Vec<String>,
    seed: u64,
}

impl Market {
    /// stocks stocks in the order of BaoStock's codes, one in eight listed on one of the days.
    fn new(stocks: usize, days: &[i32]) -> Market {
        let codes = |boards: [u32; 3], exchange: &'static str| {
            let numbers = boards.into_iter().flat_map(|board| board * 1000..(board + 1) * 1000);
            numbers.map(move |n| {
                (
                    format!("{n:06}.{}", exchange.to_uppercase()),
                    format!("{exchange}.{n:06}"),
                )
            })
        };
        let (shanghai, shenzhen) = (codes([600, 601, 603], "sh"), codes([2, 300, 301], "sz"));
        let half = stocks / 2;
        let codes = shanghai.take(half).chain(shenzhen.take(stocks - half));
        let mut market = Market {
            days: days.to_vec(),
            stocks: Vec::new(),
            listed: Vec::new(),
            seed: 7,
        };
        for (at, (code, text)) in codes.enumerate() {
            let first = if at % 8 == 0 { market.below(days.len()) } else { 0 };
            market.listed.push(if first == 0 {
                "2001-01-01".into()
            } else {
                iso(days[first])
            });
            let close = 500 + market.below(5000) as i64;
            market.stocks.push(Stock {
                code,
                text,
                first,
                close,
            });
        }
        market
    }

    /// A number below n (a xorshift generator: the same on every run).
    fn below(&mut self, n: usize) -> usize {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed % n as u64) as usize
    }

    fn basic(&self) -> Table {
        let row =
            |(s, listed): (&Stock, &String)| [&s.text, "某某股份", listed, "", "1", "1"].map(str::to_string).to_vec();
        table(&BASIC, self.stocks.iter().zip(&self.listed).map(row).collect())
    }

    /// The day's texts from open to turn, then the status; one day in 50 suspended.
    fn bar(&mut self, at: usize) -> [String; 9] {
        let before = self.stocks[at].close;
        let price = |fen: i64| format!("{}.{:02}00", fen / 100, fen % 100);
        if self.below(50) == 0 {
            let flat = price(before);
            let zero = String::new();
            return [
                flat.clone(),
                flat.clone(),
                flat.clone(),
                flat.clone(),
                flat,
                "0".into(),
                zero.clone(),
                zero,
                "0".into(),
            ];
        }
        let limit = (before / 25).max(1) as usize;
        let open = before - limit as i64 / 2 + self.below(limit) as i64;
        let close = (before - limit as i64 / 2 + self.below(limit) as i64).max(100);
        let (low, high) = (open.min(close), open.max(close));
        let volume = 100 * (1000 + self.below(1_000_000)) as i64;
        let amount = volume as f64 * (low + high) as f64 / 200.0;
        self.stocks[at].close = close;
        [
            price(open),
            price(high),
            price(low),
            price(close),
            price(before),
            volume.to_string(),
            format!("{amount:.4}"),
            "1.234567".into(),
            "1".into(),
        ]
    }

    /// What a first build or a backfill reads besides the histories.
    fn input(&self) -> HistoryInput {
        HistoryInput {
            client: CLIENT.into(),
            stock_basic: self.basic(),
            ..HistoryInput::default()
        }
    }

    /// The stock's rows from first to last.
    fn history(&mut self, at: usize, (first, last): (i32, i32)) -> Table {
        let listed = self.days[self.stocks[at].first];
        let days: Vec<i32> = self
            .days
            .iter()
            .copied()
            .filter(|&d| d >= first.max(listed) && d <= last)
            .collect();
        let rows = days.into_iter().map(|day| {
            let mut row = vec![iso(day), self.stocks[at].text.clone()];
            row.extend(self.bar(at));
            row.push("0".into());
            row
        });
        let rows = rows.collect();
        table(&HISTORY, rows)
    }

    fn snapshot(&mut self, day: i32) -> Table {
        let rows = (0..self.stocks.len()).map(|at| {
            let [open, high, low, close, preclose, volume, amount, turn, status] = self.bar(at);
            let mut row = vec![
                iso(day),
                self.stocks[at].text.clone(),
                open,
                high,
                low,
                close,
                preclose,
                volume,
                amount,
            ];
            row.extend(["3".into(), turn, status]);
            row.extend(["", "", "", "", "", "0"].map(str::to_string));
            row
        });
        let rows = rows.collect();
        table(&SNAPSHOT, rows)
    }

    /// The factor table of a stock with an event a year.
    fn factors(&self, at: usize) -> (String, Table) {
        let stock = &self.stocks[at];
        let factor = |k: usize| format!("{:.6}", 1.0 + 0.02 * k as f64);
        let row = |(k, t): (usize, usize)| {
            [
                stock.text.clone(),
                iso(self.days[t]),
                "1.000000".into(),
                factor(k),
                factor(k),
            ]
            .to_vec()
        };
        let rows = (0..self.days.len()).step_by(243).enumerate().map(row).collect();
        (stock.code.clone(), table(&FACTORS, rows))
    }
}

fn table(fields: &[&str], rows: Vec<Vec<String>>) -> Table {
    Table {
        fields: fields.iter().map(|f| f.to_string()).collect(),
        rows,
    }
}

/// The last n weekdays up to a day.
fn weekdays(n: usize, last: &str) -> Vec<i32> {
    let last = parse_iso(last).expect("a day");
    let mut days: Vec<i32> = (0..).map(|k| last - k).filter(|d| (d + 3) % 7 < 5).take(n).collect();
    days.reverse();
    days
}
