//! A small BaoStock (Market) and data directories filled from it (Home), for the tests of the merges and of the update.

#![allow(dead_code)] // each test file uses a part

pub mod server;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use wq_data::merge::{self, Histories, HistoryInput, Params, RawInput, Refill};
use wq_source::Table;
use wq_store::date::{iso, parse_iso};
use wq_store::scope::Scope;
use wq_store::{Code, DType, GridElement, Store, code_str, read_version};

pub const CLIENT: &str = "0.9.4";
pub const CSI300: &str = "000300.SH";
pub const HISTORY: [&str; 12] = [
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
pub const SNAPSHOT: [&str; 18] = [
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
pub const FACTORS: [&str; 5] = [
    "code",
    "dividOperateDate",
    "foreAdjustFactor",
    "backAdjustFactor",
    "adjustFactor",
];
pub const BASIC: [&str; 6] = ["code", "code_name", "ipoDate", "outDate", "type", "status"];
pub const MEMBERS: [&str; 3] = ["updateDate", "code", "code_name"];
pub const INDEX: [&str; 8] = ["date", "code", "open", "high", "low", "close", "volume", "amount"];

/// The trading days, by their place.
pub const DAYS: usize = 24;

/// A stock's life over the days.
#[derive(Default, Clone)]
pub struct Stock {
    pub code: &'static str,
    /// The first day it is listed on and the last, where they are among the days.
    pub listed: Option<usize>,
    pub delisted: Option<usize>,
    /// Suspended on these days.
    pub idle: Vec<usize>,
    /// Goes ex on these days, its price halved.
    pub events: Vec<usize>,
    /// BaoStock leaves the preclose empty on these.
    pub unknown: Vec<usize>,
    /// BaoStock has no row for these.
    pub absent: Vec<usize>,
    /// BaoStock gives a wrong price on these.
    pub mispriced: Vec<usize>,
    /// Its factor table lacks the events of these days, and has one on those though the price goes on.
    pub unpublished: Vec<usize>,
    pub misdated: Vec<usize>,
}

/// What BaoStock answers over the days.
pub struct Market {
    pub days: Vec<i32>,
    pub stocks: Vec<Stock>,
    /// Each member list of 沪深300, from the day it is dated on.
    pub lists: Vec<(usize, Vec<&'static str>)>,
    /// The days as of which the server's member list is empty.
    pub unlisted: Vec<usize>,
    /// Asked for the rows of the first day, the server gives those of the second.
    pub mixed: Option<(usize, usize)>,
    /// The days the server has no index bar of.
    pub unindexed: Vec<usize>,
    /// The days the server's index bar has a volume of that is no number.
    pub misquoted: Vec<usize>,
    /// The server gives the first field of the index bars since a day before this one another name.
    pub misnamed: Option<i32>,
    /// The server gives the first field of this stock's history another name.
    pub garbled: Option<&'static str>,
    /// And that of this stock's factor table.
    pub misfactored: Option<&'static str>,
    /// The server says that this stock was listed on this day.
    pub mislisted: Option<(&'static str, usize)>,
}

pub fn stock(code: &'static str) -> Stock {
    Stock {
        code,
        ..Stock::default()
    }
}

/// A row of fields, those not named empty.
pub fn row(fields: &[&str], texts: &[(&str, String)]) -> Vec<String> {
    let text = |field: &&str| {
        texts
            .iter()
            .find(|(name, _)| name == field)
            .map(|(_, text)| text.clone())
    };
    fields.iter().map(|field| text(field).unwrap_or_default()).collect()
}

pub fn table(fields: &[&str], rows: Vec<Vec<String>>) -> Table {
    Table {
        fields: fields.iter().map(|f| f.to_string()).collect(),
        rows,
    }
}

/// 600000.SH as BaoStock writes it.
pub fn theirs(code: &str) -> String {
    let (digits, exchange) = code.split_once('.').unwrap();
    format!("{}.{digits}", exchange.to_lowercase())
}

impl Stock {
    pub fn is_listed(&self, t: usize) -> bool {
        self.listed.is_none_or(|first| t >= first) && self.delisted.is_none_or(|last| t <= last)
    }

    pub fn has_row(&self, t: usize) -> bool {
        self.is_listed(t) && !self.absent.contains(&t)
    }

    /// The close of day t in fen, moving a little every day and halved on each event's.
    pub fn close(&self, t: usize) -> i64 {
        let base = 4_000 + 640 * self.code[..6].bytes().map(i64::from).sum::<i64>() % 9_000;
        let traded = (0..=t).rev().find(|t| !self.idle.contains(t)).unwrap_or(0);
        let halved = self.events.iter().filter(|&&e| e <= traded).count() as u32;
        (base + 10 * [0, 3, -2, 5, 1, -4, 2][traded % 7]) / 2_i64.pow(halved)
    }

    pub fn row(&self, fields: &[&str], days: &[i32], t: usize) -> Vec<String> {
        let idle = self.idle.contains(&t);
        let (before, close) = (if t == 0 { self.close(0) } else { self.close(t - 1) }, self.close(t));
        let before = if self.events.contains(&t) { before / 2 } else { before };
        let close = if self.mispriced.contains(&t) { close + 50 } else { close };
        let yuan = |fen: i64| format!("{}.{:02}00", fen / 100, fen % 100);
        let volume = if idle { 0 } else { 10_000 + 100 * t as i64 };
        let preclose = if self.unknown.contains(&t) {
            String::new()
        } else {
            yuan(before)
        };
        let texts = [
            ("date", iso(days[t])),
            ("code", theirs(self.code)),
            ("open", yuan(close)),
            ("high", yuan(close)),
            ("low", yuan(close)),
            ("close", yuan(close)),
            ("preclose", preclose),
            ("volume", volume.to_string()),
            ("amount", yuan(volume * close)),
            ("turn", if idle { String::new() } else { "0.500000".into() }),
            ("tradestatus", if idle { "0" } else { "1" }.into()),
            ("isST", "0".into()),
        ];
        row(fields, &texts)
    }
}

impl Market {
    /// The stocks' rows on the days from first to last, and no other.
    pub fn history(&self, code: &str, first: i32, last: i32) -> Table {
        let stock = self.stocks.iter().find(|s| s.code == code).unwrap();
        let asked = (0..DAYS).filter(|&t| (first..=last).contains(&self.days[t]) && stock.has_row(t));
        table(&HISTORY, asked.map(|t| stock.row(&HISTORY, &self.days, t)).collect())
    }

    /// The rows of day t as a merge takes them.
    pub fn read(&self, t: usize) -> merge::Day {
        merge::Day::read(self.days[t], &self.snapshot(t), CLIENT).unwrap()
    }

    /// Every stock with a row on the day.
    pub fn snapshot(&self, t: usize) -> Table {
        let rows = self.stocks.iter().filter(|stock| stock.has_row(t));
        table(
            &SNAPSHOT,
            rows.map(|stock| stock.row(&SNAPSHOT, &self.days, t)).collect(),
        )
    }

    /// Every stock's factor table as of the day.
    pub fn factors(&self, as_of: usize) -> BTreeMap<String, Table> {
        let one = |stock: &Stock| (stock.code.to_string(), table(&FACTORS, self.events(stock, 0..=as_of)));
        self.stocks.iter().map(one).collect()
    }

    /// The factor rows of the stocks that go ex on the day.
    pub fn daily_factors(&self, t: usize) -> Table {
        table(
            &FACTORS,
            self.stocks.iter().flat_map(|stock| self.events(stock, t..=t)).collect(),
        )
    }

    pub fn events(&self, stock: &Stock, days: std::ops::RangeInclusive<usize>) -> Vec<Vec<String>> {
        let known = stock.events.iter().filter(|t| !stock.unpublished.contains(t));
        let mut published: Vec<&usize> = known.chain(&stock.misdated).collect();
        published.sort_unstable();
        let events = published.into_iter().enumerate().filter(|(_, t)| days.contains(t));
        let row_of = |(n, &t): (usize, &usize)| {
            let texts = [
                ("code", theirs(stock.code)),
                ("dividOperateDate", iso(self.days[t])),
                ("backAdjustFactor", format!("{}.000000", 2_i32.pow(n as u32 + 1))),
            ];
            row(&FACTORS, &texts)
        };
        events.map(row_of).collect()
    }

    pub fn basic(&self) -> Table {
        let date = |t: Option<usize>, none: &str| t.map_or(none.to_string(), |t| iso(self.days[t]));
        let rows = self.stocks.iter().map(|stock| {
            let said = self.mislisted.filter(|(code, _)| *code == stock.code);
            let listed = said.map(|(_, day)| day).or(stock.listed);
            let texts = [
                ("code", theirs(stock.code)),
                ("code_name", format!("名{}", &stock.code[..6])),
                ("ipoDate", date(listed, "2001-01-01")),
                ("outDate", date(stock.delisted, "")),
                ("type", "1".into()),
                ("status", "1".into()),
            ];
            row(&BASIC, &texts)
        });
        table(&BASIC, rows.collect())
    }

    /// The member list asked for on day t: the last one dated up to it, without a row before the first.
    pub fn list(&self, t: usize) -> Table {
        let given = self.lists.iter().rev().filter(|_| !self.unlisted.contains(&t));
        let Some((dated, codes)) = given.into_iter().find(|(dated, _)| *dated <= t) else {
            return table(&MEMBERS, Vec::new());
        };
        let rows = codes.iter().map(|code| {
            let texts = [("updateDate", iso(self.days[*dated])), ("code", theirs(code))];
            row(&MEMBERS, &texts)
        });
        table(&MEMBERS, rows.collect())
    }

    pub fn lists(&self, asked: impl IntoIterator<Item = i32>) -> BTreeMap<i32, Table> {
        let list = |day| (day, self.list(self.days.binary_search(&day).unwrap()));
        asked.into_iter().map(list).collect()
    }

    pub fn index_bars(&self, days: &[usize]) -> BTreeMap<String, Table> {
        let days = days.iter().filter(|t| !self.unindexed.contains(t));
        let rows = days.map(|&t| {
            let texts = [("date", iso(self.days[t])), ("code", theirs(CSI300))];
            let points = ["open", "high", "low", "close"].map(|field| (field, format!("35{t:02}.0000")));
            let volume = if self.misquoted.contains(&t) { "none" } else { "1000" };
            let sums = [("volume", volume.to_string()), ("amount", "1000.0000".to_string())];
            row(&INDEX, &[&texts[..], &points, &sums].concat())
        });
        [(CSI300.to_string(), table(&INDEX, rows.collect()))].into()
    }

    /// What a build or a backfill of the days reads, the lists asked for on their first day, on each day one changes
    /// and on the closing one: a build's last day, or the version's first.
    pub fn input(&self, days: &[usize], closing: usize) -> HistoryInput {
        let changes = self.lists.iter().map(|(dated, _)| *dated).filter(|t| days.contains(t));
        let asked = changes.chain([days[0], closing]).map(|t| self.days[t]);
        HistoryInput {
            client: CLIENT.into(),
            stock_basic: self.basic(),
            index_bars: self.index_bars(days),
            members: [(CSI300.to_string(), self.lists(asked))].into(),
        }
    }

    pub fn dates(&self, days: &[usize]) -> Vec<i32> {
        days.iter().map(|&t| self.days[t]).collect()
    }
}

/// A data directory filled from a market, one piece after the other.
pub struct Home<'a> {
    pub root: PathBuf,
    pub market: &'a Market,
}

impl Drop for Home<'_> {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl<'a> Home<'a> {
    /// Without any data.
    pub fn empty(market: &'a Market) -> Home<'a> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "wq-pieces-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let root = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&root); // left by a run that crashed under the same pid
        fs::create_dir_all(&root).unwrap();
        Home { root, market }
    }

    /// The first version, of the scope's stocks over the days.
    pub fn built(market: &'a Market, scope: &Scope, days: impl IntoIterator<Item = usize>) -> Home<'a> {
        let home = Home::empty(market);
        home.build(scope, days);
        home
    }

    pub fn build(&self, scope: &Scope, days: impl IntoIterator<Item = usize>) {
        let days: Vec<usize> = days.into_iter().collect();
        let last = days[days.len() - 1];
        let (dates, input) = (self.market.dates(&days), self.market.input(&days, last));
        self.fill(Histories::first_build(&self.root, scope, &dates, input).unwrap(), last);
    }

    pub fn store(&self) -> Store {
        Store::open(&self.root).unwrap()
    }

    /// The places of the version's first day and its last.
    pub fn span(&self) -> (usize, usize) {
        let store = self.store();
        let place = |day: Option<&i32>| self.market.days.binary_search(day.unwrap()).unwrap();
        (place(store.calendar().first()), place(store.calendar().last()))
    }

    /// Feed the histories as asked for and commit; as_of is the day the factors are of.
    pub fn fill(&self, mut histories: Histories, as_of: usize) {
        for stock in histories.stocks().to_vec() {
            let rows = self.market.history(&stock.code, stock.first, stock.last);
            histories.stock(&stock.code, &rows).unwrap();
        }
        let plan = histories.finish(&self.market.factors(as_of)).unwrap();
        merge::commit(&self.root, plan, None).unwrap();
    }

    /// The days from first to the version's first one.
    pub fn backfill(&self, first: usize) {
        let (store, (start, last)) = (self.store(), self.span());
        let days: Vec<usize> = (first..start).collect();
        let input = self.market.input(&days, start);
        self.fill(
            Histories::earlier(&store, &self.market.dates(&days), input).unwrap(),
            last,
        );
    }

    /// The stocks of scope from a day on.
    pub fn extend(&self, scope: &Scope, since: usize) {
        let (store, since) = (self.store(), self.market.days[since]);
        let basic = (self.market.basic(), CLIENT);
        self.fill(
            Histories::widening(&store, (scope, "更多"), since, basic).unwrap(),
            self.span().1,
        );
    }

    /// The days up to last, then the history of the members they brought.
    pub fn update(&self, last: usize) {
        self.update_alone(last);
        self.join();
    }

    pub fn update_alone(&self, last: usize) {
        let (market, (_, before)) = (self.market, self.span());
        let days: Vec<usize> = (before + 1..=last).collect();
        let asked = merge::days_to_ask(Some(market.days[before]), &market.dates(&days));
        self.merge(
            &days,
            RawInput {
                snapshots: days.iter().map(|&t| (market.days[t], market.read(t))).collect(),
                members: [(CSI300.to_string(), market.lists(asked))].into(),
                ..RawInput::default()
            },
        );
    }

    /// The days up to last of the stocks of a list, from their histories, with the member list of every day.
    pub fn update_by_stock(&self, list: &[&str], last: usize) {
        let days: Vec<usize> = (self.span().1 + 1..=last).collect();
        let (from, to) = (self.market.days[days[0]], self.market.days[last]);
        let histories = list
            .iter()
            .map(|code| (code.to_string(), self.market.history(code, from, to)));
        self.merge(
            &days,
            RawInput {
                histories: histories.collect(),
                members: [(CSI300.to_string(), self.market.lists(self.market.dates(&days)))].into(),
                ..RawInput::default()
            },
        );
    }

    /// Merge raw's rows of the days with what they ask for beyond them.
    pub fn merge(&self, days: &[usize], raw: RawInput) {
        let (market, store) = (self.market, self.store());
        let mut raw = RawInput {
            client: CLIENT.into(),
            daily_factors: days
                .iter()
                .map(|&t| (market.days[t], market.daily_factors(t)))
                .collect(),
            stock_basic: Some(market.basic()),
            index_bars: market.index_bars(days),
            ..raw
        };
        let days = market.dates(days);
        let ahead = merge::ahead(&store, &raw, &days).unwrap();
        let codes = ahead.factors;
        raw.factors = market.factors(DAYS - 1);
        raw.factors.retain(|code, _| codes.contains(code));
        let params = Params {
            days,
            factor_codes: codes,
        };
        let basic = raw.stock_basic.clone();
        let plan = merge::plan(&store, raw, &params).unwrap();
        merge::commit(&self.root, plan, None).unwrap();
        let store = self.store();
        let lack = Histories::joining(&store, (basic, CLIENT)).unwrap();
        let lack = lack.map_or(0, |histories| histories.stocks().len());
        assert_eq!(ahead.joining, lack, "the stocks said to lack their history");
    }

    pub fn rederive(&self) {
        let plan = merge::rederive(&self.store()).unwrap();
        merge::commit(&self.root, plan, None).unwrap();
    }

    /// The last day again, from the same answers.
    pub fn refill(&self) {
        let (store, (_, last)) = (self.store(), self.span());
        let mut refill = Refill::begin(&store, CLIENT, &[self.market.days[last]]).unwrap();
        refill.day(Some(&self.market.snapshot(last)), None).unwrap();
        let plan = refill.finish().unwrap();
        merge::commit(&self.root, plan, None).unwrap();
    }

    /// The day since when the version says that members may lack their history.
    pub fn lacks_since(&self) -> Option<usize> {
        let since = merge::joining_since(self.store().doc())?;
        Some(self.market.days.binary_search(&since).unwrap())
    }

    /// The history of the members the updates brought, if there are any.
    pub fn join(&self) {
        let store = self.store();
        let new = Histories::joining(&store, (Some(self.market.basic()), CLIENT)).unwrap();
        if let Some(new) = new {
            self.fill(new, self.span().1);
        }
    }

    /// Everything the version says but its problems, the stocks by their codes: they come in the order the pieces
    /// brought them.
    pub fn holds(&self) -> BTreeMap<String, String> {
        let store = self.store();
        let doc = read_version(&self.root, store.id()).unwrap();
        let calendar: Vec<String> = store.calendar().iter().map(|&day| iso(day)).collect();
        let mut found: BTreeMap<String, String> = [
            ("calendar".into(), format!("{calendar:?}")),
            ("scope".into(), format!("{:?}", doc.scope)),
            (
                "index bars".into(),
                format!("{:?}", doc.files["meta/index_bars"].sha256),
            ),
            ("members".into(), format!("{:?}", members(&store))),
        ]
        .into();
        let factors = store.table("meta/factors").unwrap();
        let column = (
            factors.column::<u32>("col").unwrap(),
            factors.column::<i32>("ex_date").unwrap(),
            factors.column::<f64>("factor").unwrap(),
        );
        for (col, code) in store.codes().iter().enumerate() {
            let rows = (0..column.0.len()).filter(|&i| column.0[i] as usize == col);
            let rows: Vec<_> = rows.map(|i| (iso(column.1[i]), column.2[i])).collect();
            found.insert(format!("{code} factors"), format!("{rows:?}"));
            found.insert(
                format!("{code} security"),
                format!("{:?}", store.securities().unwrap()[col]),
            );
        }
        for field in doc.grid.keys() {
            let cells = match wq_store::fields::spec(field).unwrap().dtype {
                DType::I8 => columns::<i8>(&store, field),
                DType::I16 => columns::<i16>(&store, field),
                DType::I32 => columns::<i32>(&store, field),
                DType::I64 => columns::<i64>(&store, field),
                _ => columns::<f64>(&store, field),
            };
            for (code, cells) in store.codes().iter().zip(cells) {
                found.insert(format!("{code} {field}"), cells);
            }
        }
        found
    }
}

pub const OVERRIDES: &str = "[\"600040.SH\"]\nkind = \"merger\"\nevidence = \"公告\"\nsource = \"交易所\"\n";

/// Write the user's overrides file.
pub fn override_with(home: &Home, text: &str) {
    let path = home.root.join(wq_store::delistings::OVERRIDES);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// The spans of the index's members, in the order they are stored.
pub fn members(store: &Store) -> Vec<String> {
    let table = store.table("meta/members").unwrap();
    let code = table.column::<Code>("code").unwrap();
    let (start, end) = (
        table.column::<i32>("start").unwrap(),
        table.column::<i32>("end").unwrap(),
    );
    let span = |i: usize| format!("{} {} {}", code_str(&code[i]), iso(start[i]), iso(end[i]));
    (0..table.rows()).map(span).collect()
}

pub fn columns<T: GridElement + std::fmt::Debug>(store: &Store, field: &str) -> Vec<String> {
    let grid = store.field::<T>(field).unwrap();
    let (rows, cols) = grid.shape();
    let column = |col: usize| (0..rows).map(|row| grid.get(row, col)).collect::<Vec<_>>();
    (0..cols).map(|col| format!("{:?}", column(col))).collect()
}

/// Fail with what differs between a home filled in pieces and one built in one go.
pub fn assert_same(pieces: &Home, whole: &BTreeMap<String, String>, how: &str) {
    assert_equal(&pieces.holds(), whole, how);
    assert!(wq_store::validate(&pieces.root).ok(), "{how}");
}

pub fn assert_equal(held: &BTreeMap<String, String>, whole: &BTreeMap<String, String>, how: &str) {
    let keys: BTreeSet<&String> = held.keys().chain(whole.keys()).collect();
    let differ: Vec<String> = keys
        .into_iter()
        .filter(|&key| held.get(key) != whole.get(key))
        .map(|key| {
            format!(
                "{key}:\n  in pieces {:?}\n  in one go {:?}",
                held.get(key),
                whole.get(key)
            )
        })
        .collect();
    assert!(
        differ.is_empty(),
        "{how}: {} differ\n{}",
        differ.len(),
        differ[..differ.len().min(4)].join("\n")
    );
}

/// Members of 沪深300 throughout: 600010.SH with events, 600020.SH suspended for days on end, 600030.SH with precloses
/// left out. 600040.SH leaves for good, 600050.SH too and comes back, 600060.SH joins late, 600070.SH is delisted a
/// member, 000010.SZ is listed as one, 000020.SZ trades on no day before the last ones, 000030.SZ is a member for two
/// days, on which it is suspended. 300010.SZ and 300020.SZ are no index's, and have no row on the twelfth day.
pub fn market() -> Market {
    let monday = parse_iso("2025-12-15").unwrap();
    let days: Vec<i32> = (0..).filter(|d| d % 7 < 5).take(DAYS).map(|d| monday + d).collect();
    let with = |code, change: fn(&mut Stock)| {
        let mut stock = stock(code);
        change(&mut stock);
        stock
    };
    let stocks = vec![
        with("600010.SH", |s| s.events = vec![3, 9, 13, 20]),
        with("600020.SH", |s| s.idle = (5..12).collect()),
        with("600030.SH", |s| {
            (s.events, s.unknown) = (vec![8], (0..DAYS).step_by(2).collect())
        }),
        with("600040.SH", |s| s.events = vec![12]),
        with("600050.SH", |s| (s.events, s.idle) = (vec![6, 15], vec![7, 8, 17])),
        with("600060.SH", |s| (s.events, s.unknown) = (vec![2, 18], vec![3, 14])),
        with("600070.SH", |s| s.delisted = Some(10)),
        with("000010.SZ", |s| (s.listed, s.events) = (Some(7), vec![16])),
        with("000020.SZ", |s| s.idle = (0..19).collect()),
        with("000030.SZ", |s| (s.idle, s.unknown) = (vec![4, 5, 6], vec![7])),
        with("300010.SZ", |s| (s.events, s.absent) = (vec![5, 14], vec![11])),
        with("300020.SZ", |s| (s.idle, s.absent) = (vec![0, 1, 2, 23], vec![11])),
    ];
    let always = ["600010.SH", "600020.SH", "600030.SH", "000020.SZ"];
    let list = |more: &[&'static str]| [&always[..], more].concat();
    let lists = vec![
        (0, list(&["600040.SH", "600050.SH", "600070.SH"])),
        (4, list(&["600050.SH", "600070.SH", "000030.SZ"])),
        (6, list(&["600070.SH"])),
        (7, list(&["600070.SH", "000010.SZ"])),
        (14, list(&["000010.SZ", "600060.SH"])),
        (18, list(&["000010.SZ", "600060.SH", "600050.SH"])),
    ];
    Market {
        days,
        stocks,
        lists,
        unlisted: Vec::new(),
        mixed: None,
        unindexed: Vec::new(),
        misquoted: Vec::new(),
        misnamed: None,
        garbled: None,
        misfactored: None,
        mislisted: None,
    }
}

/// The market with ten months from each of its trading days to the next, from October 2006 to December 2025.
pub fn over_years() -> Market {
    let day = |t: usize| {
        let month = 9 + 10 * t; // from January 2006
        let first = parse_iso(&format!("{}-{:02}-01", 2006 + month / 12, month % 12 + 1)).unwrap();
        (first..).find(|day| (day + 3) % 7 < 5).unwrap()
    };
    Market {
        days: (0..DAYS).map(day).collect(),
        ..complete()
    }
}

/// The market with every row BaoStock should have and none on the day a stock is delisted: a stock that lacks one is
/// asked for once more by each job.
pub fn complete() -> Market {
    let mut market = market();
    market
        .stocks
        .iter_mut()
        .for_each(|stock| stock.absent = stock.delisted.into_iter().collect());
    market
}

/// The market with one change of the index's members before each day an update of any length, or a build, asks for its
/// list: the first of January's and its own last. 000010.SZ and 600060.SH come in new.
pub fn monthly() -> Market {
    let always = ["600010.SH", "600020.SH", "600030.SH", "000020.SZ"];
    let list = |more: &[&'static str]| [&always[..], more].concat();
    Market {
        lists: vec![
            (0, list(&["600040.SH", "600050.SH", "600070.SH"])),
            (9, list(&["600070.SH", "000010.SZ"])),
            (18, list(&["000010.SZ", "600050.SH", "600060.SH"])),
        ],
        ..complete()
    }
}

pub fn scope(indexes: &[&str], stocks: &[&str]) -> Scope {
    let owned = |codes: &[&str]| codes.iter().map(|code| code.to_string()).collect::<Vec<_>>();
    Scope::new(false, &owned(indexes), &owned(stocks)).unwrap()
}

pub fn index() -> Scope {
    scope(&[CSI300], &[])
}

pub fn index_and_list() -> Scope {
    scope(&[CSI300], &["300010.SZ", "300020.SZ"])
}

pub fn list() -> Scope {
    scope(&[], &["300010.SZ", "300020.SZ"])
}
