//! Data that comes in pieces is the data of one build: a build of the last days and the earlier ones after it, a scope
//! made wider, updates that bring new members and their history hold what a build of all the days and the whole scope
//! holds. Each piece asks a small BaoStock (Market) for the stocks and days the merge names, and gets no other row.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use wq_data::merge::{self, Histories, HistoryInput, MergeError, Params, RawInput, Refill, Stop};
use wq_source::Table;
use wq_store::date::{iso, parse_iso};
use wq_store::scope::Scope;
use wq_store::{Code, DType, GridElement, Store, code_str, read_version};

const CLIENT: &str = "0.9.4";
const CSI300: &str = "000300.SH";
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
const MEMBERS: [&str; 3] = ["updateDate", "code", "code_name"];
const INDEX: [&str; 8] = ["date", "code", "open", "high", "low", "close", "volume", "amount"];

/// The trading days, by their place.
const DAYS: usize = 24;

/// A stock's life over the days.
#[derive(Default, Clone)]
struct Stock {
    code: &'static str,
    /// The first day it is listed on and the last, where they are among the days.
    listed: Option<usize>,
    delisted: Option<usize>,
    /// Suspended on these days.
    idle: Vec<usize>,
    /// Goes ex on these days, its price halved.
    events: Vec<usize>,
    /// BaoStock leaves the preclose empty on these.
    unknown: Vec<usize>,
    /// BaoStock has no row for these.
    absent: Vec<usize>,
}

/// What BaoStock answers over the days.
struct Market {
    days: Vec<i32>,
    stocks: Vec<Stock>,
    /// Each member list of 沪深300, from the day it is dated on.
    lists: Vec<(usize, Vec<&'static str>)>,
}

fn stock(code: &'static str) -> Stock {
    Stock {
        code,
        ..Stock::default()
    }
}

/// A row of fields, those not named empty.
fn row(fields: &[&str], texts: &[(&str, String)]) -> Vec<String> {
    let text = |field: &&str| {
        texts
            .iter()
            .find(|(name, _)| name == field)
            .map(|(_, text)| text.clone())
    };
    fields.iter().map(|field| text(field).unwrap_or_default()).collect()
}

fn table(fields: &[&str], rows: Vec<Vec<String>>) -> Table {
    Table {
        fields: fields.iter().map(|f| f.to_string()).collect(),
        rows,
    }
}

/// 600000.SH as BaoStock writes it.
fn theirs(code: &str) -> String {
    let (digits, exchange) = code.split_once('.').unwrap();
    format!("{}.{digits}", exchange.to_lowercase())
}

impl Stock {
    fn has_row(&self, t: usize) -> bool {
        let listed = self.listed.is_none_or(|first| t >= first) && self.delisted.is_none_or(|last| t <= last);
        listed && !self.absent.contains(&t)
    }

    /// The close of day t in fen, moving a little every day and halved on each event's.
    fn close(&self, t: usize) -> i64 {
        let base = 4_000 + 640 * self.code[..6].bytes().map(i64::from).sum::<i64>() % 9_000;
        let traded = (0..=t).rev().find(|t| !self.idle.contains(t)).unwrap_or(0);
        let halved = self.events.iter().filter(|&&e| e <= traded).count() as u32;
        (base + 10 * [0, 3, -2, 5, 1, -4, 2][traded % 7]) / 2_i64.pow(halved)
    }

    fn row(&self, fields: &[&str], days: &[i32], t: usize) -> Vec<String> {
        let idle = self.idle.contains(&t);
        let (before, close) = (if t == 0 { self.close(0) } else { self.close(t - 1) }, self.close(t));
        let before = if self.events.contains(&t) { before / 2 } else { before };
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
    fn history(&self, code: &str, first: i32, last: i32) -> Table {
        let stock = self.stocks.iter().find(|s| s.code == code).unwrap();
        let asked = (0..DAYS).filter(|&t| (first..=last).contains(&self.days[t]) && stock.has_row(t));
        table(&HISTORY, asked.map(|t| stock.row(&HISTORY, &self.days, t)).collect())
    }

    /// Every stock with a row on the day.
    fn snapshot(&self, t: usize) -> Table {
        let rows = self.stocks.iter().filter(|stock| stock.has_row(t));
        table(
            &SNAPSHOT,
            rows.map(|stock| stock.row(&SNAPSHOT, &self.days, t)).collect(),
        )
    }

    /// Every stock's factor table as of the day.
    fn factors(&self, as_of: usize) -> BTreeMap<String, Table> {
        let one = |stock: &Stock| (stock.code.to_string(), table(&FACTORS, self.events(stock, 0..=as_of)));
        self.stocks.iter().map(one).collect()
    }

    /// The factor rows of the stocks that go ex on the day.
    fn daily_factors(&self, t: usize) -> Table {
        table(
            &FACTORS,
            self.stocks.iter().flat_map(|stock| self.events(stock, t..=t)).collect(),
        )
    }

    fn events(&self, stock: &Stock, days: std::ops::RangeInclusive<usize>) -> Vec<Vec<String>> {
        let events = stock.events.iter().enumerate().filter(|(_, t)| days.contains(t));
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

    fn basic(&self) -> Table {
        let date = |t: Option<usize>, none: &str| t.map_or(none.to_string(), |t| iso(self.days[t]));
        let rows = self.stocks.iter().map(|stock| {
            let texts = [
                ("code", theirs(stock.code)),
                ("code_name", format!("名{}", &stock.code[..6])),
                ("ipoDate", date(stock.listed, "2001-01-01")),
                ("outDate", date(stock.delisted, "")),
                ("type", "1".into()),
                ("status", "1".into()),
            ];
            row(&BASIC, &texts)
        });
        table(&BASIC, rows.collect())
    }

    /// The member list asked for on day t: the last one dated up to it.
    fn list(&self, t: usize) -> Table {
        let (dated, codes) = self.lists.iter().rev().find(|(dated, _)| *dated <= t).unwrap();
        let rows = codes.iter().map(|code| {
            let texts = [("updateDate", iso(self.days[*dated])), ("code", theirs(code))];
            row(&MEMBERS, &texts)
        });
        table(&MEMBERS, rows.collect())
    }

    fn lists(&self, asked: impl IntoIterator<Item = i32>) -> BTreeMap<i32, Table> {
        let list = |day| (day, self.list(self.days.binary_search(&day).unwrap()));
        asked.into_iter().map(list).collect()
    }

    fn index_bars(&self, days: &[usize]) -> BTreeMap<String, Table> {
        let rows = days.iter().map(|&t| {
            let texts = [("date", iso(self.days[t])), ("code", theirs(CSI300))];
            let points = ["open", "high", "low", "close"].map(|field| (field, format!("35{t:02}.0000")));
            let sums = [("volume", "1000".to_string()), ("amount", "1000.0000".to_string())];
            row(&INDEX, &[&texts[..], &points, &sums].concat())
        });
        [(CSI300.to_string(), table(&INDEX, rows.collect()))].into()
    }

    /// What a build or a backfill of the days reads, the lists asked for on their first day, on each day one changes
    /// and on the closing one: a build's last day, or the version's first.
    fn input(&self, days: &[usize], closing: usize) -> HistoryInput {
        let changes = self.lists.iter().map(|(dated, _)| *dated).filter(|t| days.contains(t));
        let asked = changes.chain([days[0], closing]).map(|t| self.days[t]);
        HistoryInput {
            client: CLIENT.into(),
            stock_basic: self.basic(),
            index_bars: self.index_bars(days),
            members: [(CSI300.to_string(), self.lists(asked))].into(),
        }
    }

    fn dates(&self, days: &[usize]) -> Vec<i32> {
        days.iter().map(|&t| self.days[t]).collect()
    }
}

/// A data directory filled from a market, one piece after the other.
struct Home<'a> {
    root: PathBuf,
    market: &'a Market,
}

impl Drop for Home<'_> {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl<'a> Home<'a> {
    /// The first version, of the scope's stocks over the days.
    fn built(market: &'a Market, scope: &Scope, days: std::ops::Range<usize>) -> Home<'a> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "wq-pieces-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let root = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&root); // left by a run that crashed under the same pid
        fs::create_dir_all(&root).unwrap();
        let home = Home { root, market };
        let days: Vec<usize> = days.collect();
        let last = days[days.len() - 1];
        let input = market.input(&days, last);
        home.fill(
            Histories::first_build(&home.root, scope, &market.dates(&days), input).unwrap(),
            last,
        );
        home
    }

    fn store(&self) -> Store {
        Store::open(&self.root).unwrap()
    }

    /// The places of the version's first day and its last.
    fn span(&self) -> (usize, usize) {
        let store = self.store();
        let place = |day: Option<&i32>| self.market.days.binary_search(day.unwrap()).unwrap();
        (place(store.calendar().first()), place(store.calendar().last()))
    }

    /// Feed the histories as asked for and commit; as_of is the day the factors are of.
    fn fill(&self, mut histories: Histories, as_of: usize) {
        for stock in histories.stocks().to_vec() {
            let rows = self.market.history(&stock.code, stock.first, stock.last);
            histories.stock(&stock.code, &rows).unwrap();
        }
        let plan = histories.finish(&self.market.factors(as_of)).unwrap();
        merge::commit(&self.root, plan, None).unwrap();
    }

    /// The days from first to the version's first one.
    fn backfill(&self, first: usize) {
        let (store, (start, last)) = (self.store(), self.span());
        let days: Vec<usize> = (first..start).collect();
        let input = self.market.input(&days, start);
        self.fill(
            Histories::earlier(&store, &self.market.dates(&days), input).unwrap(),
            last,
        );
    }

    /// The stocks of scope from a day on.
    fn extend(&self, scope: &Scope, since: usize) {
        let (store, since) = (self.store(), self.market.days[since]);
        let basic = (self.market.basic(), CLIENT);
        self.fill(
            Histories::widening(&store, (scope, "更多"), since, basic).unwrap(),
            self.span().1,
        );
    }

    /// The days up to last, then the history of the members they brought.
    fn update(&self, last: usize) {
        self.update_alone(last);
        self.join();
    }

    fn update_alone(&self, last: usize) {
        let (market, (_, before)) = (self.market, self.span());
        let days: Vec<usize> = (before + 1..=last).collect();
        let asked = merge::days_to_ask(Some(market.days[before]), &market.dates(&days));
        self.merge(
            &days,
            RawInput {
                snapshots: days.iter().map(|&t| (market.days[t], market.snapshot(t))).collect(),
                members: [(CSI300.to_string(), market.lists(asked))].into(),
                ..RawInput::default()
            },
        );
    }

    /// The days up to last of the stocks of a list, from their histories, with the member list of every day.
    fn update_by_stock(&self, list: &[&str], last: usize) {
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
    fn merge(&self, days: &[usize], raw: RawInput) {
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
        let codes = merge::ahead(&store, &raw, &days).unwrap().factors;
        raw.factors = market.factors(DAYS - 1);
        raw.factors.retain(|code, _| codes.contains(code));
        let params = Params {
            days,
            factor_codes: codes,
        };
        let plan = merge::plan(&store, &raw, &params).unwrap();
        merge::commit(&self.root, plan, None).unwrap();
    }

    fn rederive(&self) {
        let plan = merge::rederive(&self.store()).unwrap();
        merge::commit(&self.root, plan, None).unwrap();
    }

    /// The last day again, from the same answers.
    fn refill(&self) {
        let (store, (_, last)) = (self.store(), self.span());
        let mut refill = Refill::begin(&store, CLIENT, &[self.market.days[last]]).unwrap();
        refill.day(Some(&self.market.snapshot(last)), None).unwrap();
        let plan = refill.finish().unwrap();
        merge::commit(&self.root, plan, None).unwrap();
    }

    /// The day since when the version says that members may lack their history.
    fn lacks_since(&self) -> Option<usize> {
        let since = merge::joining_since(self.store().doc())?;
        Some(self.market.days.binary_search(&since).unwrap())
    }

    /// The history of the members the updates brought, if there are any.
    fn join(&self) {
        let store = self.store();
        let new = Histories::joining(&store, (Some(self.market.basic()), CLIENT)).unwrap();
        if let Some(new) = new {
            self.fill(new, self.span().1);
        }
    }

    /// Everything the version says but its problems, the stocks by their codes: they come in the order the pieces
    /// brought them.
    fn holds(&self) -> BTreeMap<String, String> {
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

/// The spans of the index's members, in the order they are stored.
fn members(store: &Store) -> Vec<String> {
    let table = store.table("meta/members").unwrap();
    let code = table.column::<Code>("code").unwrap();
    let (start, end) = (
        table.column::<i32>("start").unwrap(),
        table.column::<i32>("end").unwrap(),
    );
    let span = |i: usize| format!("{} {} {}", code_str(&code[i]), iso(start[i]), iso(end[i]));
    (0..table.rows()).map(span).collect()
}

fn columns<T: GridElement + std::fmt::Debug>(store: &Store, field: &str) -> Vec<String> {
    let grid = store.field::<T>(field).unwrap();
    let (rows, cols) = grid.shape();
    let column = |col: usize| (0..rows).map(|row| grid.get(row, col)).collect::<Vec<_>>();
    (0..cols).map(|col| format!("{:?}", column(col))).collect()
}

/// Fail with what differs between a home filled in pieces and one built in one go.
fn assert_same(pieces: &Home, whole: &BTreeMap<String, String>, how: &str) {
    let held = pieces.holds();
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
    assert!(wq_store::validate(&pieces.root).ok(), "{how}");
}

/// Members of 沪深300 throughout: 600010.SH with events, 600020.SH suspended for days on end, 600030.SH with precloses
/// left out. 600040.SH leaves for good, 600050.SH too and comes back, 600060.SH joins late, 600070.SH is delisted a
/// member, 000010.SZ is listed as one, 000020.SZ trades on no day before the last ones, 000030.SZ is a member for two
/// days, on which it is suspended. 300010.SZ and 300020.SZ are no index's, and have no row on the twelfth day.
fn market() -> Market {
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
    Market { days, stocks, lists }
}

fn scope(indexes: &[&str], stocks: &[&str]) -> Scope {
    let owned = |codes: &[&str]| codes.iter().map(|code| code.to_string()).collect::<Vec<_>>();
    Scope::new(false, &owned(indexes), &owned(stocks)).unwrap()
}

fn index() -> Scope {
    scope(&[CSI300], &[])
}

fn index_and_list() -> Scope {
    scope(&[CSI300], &["300010.SZ", "300020.SZ"])
}

fn list() -> Scope {
    scope(&[], &["300010.SZ", "300020.SZ"])
}

/// Built from each day on, the days before it added in two merges.
#[test]
fn earlier_days_added_to_a_build_make_the_build_of_all() {
    let market = market();
    let whole = Home::built(&market, &index_and_list(), 0..DAYS).holds();
    for cut in 1..DAYS {
        let home = Home::built(&market, &index_and_list(), cut..DAYS);
        home.backfill(cut / 2);
        if cut > 1 {
            home.backfill(0);
        }
        assert_same(&home, &whole, &format!("days {cut} on, then {} on, then all", cut / 2));
    }
}

/// The list's stocks from a day on, the index's from a later one, then both from the first. On the twelfth day the list
/// has no row: it is a trading day all the same.
#[test]
fn a_scope_made_wider_holds_what_a_build_of_it_does() {
    let market = market();
    let whole = Home::built(&market, &index_and_list(), 0..DAYS).holds();
    for cut in 1..DAYS {
        let home = Home::built(&market, &list(), cut / 2..DAYS);
        home.extend(&index(), cut);
        if cut > 1 {
            home.backfill(0);
        }
        home.extend(&index(), 0);
        let how = format!("the list from day {}, the index from day {cut}, then all", cut / 2);
        assert_same(&home, &whole, &how);
    }
}

/// One day after the other, each with the history of the members it brings.
#[test]
fn updates_and_the_history_of_new_members_make_the_build_of_all_days() {
    let market = market();
    let whole = Home::built(&market, &index_and_list(), 0..DAYS).holds();
    let home = Home::built(&market, &index_and_list(), 0..1);
    (1..DAYS).for_each(|day| home.update(day));
    assert_same(&home, &whole, "day by day");
}

/// A list's updates read its stocks' histories. On the twelfth day neither has a row.
#[test]
fn updates_of_a_list_by_stock_make_the_build_of_all_days() {
    let market = market();
    let whole = Home::built(&market, &list(), 0..DAYS).holds();
    for ends in [&[4, DAYS - 1][..], &[10, 12, DAYS - 1]] {
        let home = Home::built(&market, &list(), 0..2);
        for &last in ends {
            home.update_by_stock(&["300010.SZ", "300020.SZ"], last);
        }
        assert_same(&home, &whole, &format!("updates up to {ends:?}"));
    }
}

/// Updates cut short before the history of the member they brought on day 14: the last one fetches it too, whatever was
/// done to the data in between. Earlier days are added with every stock's whole history, the new member's among them.
#[test]
fn members_whose_history_was_left_out_get_it_with_a_later_update() {
    let market = market();
    let whole = Home::built(&market, &index_and_list(), 0..DAYS).holds();
    type Change = fn(&Home);
    let between: [(&str, Change, Option<usize>); 5] = [
        ("nothing", |_| {}, Some(13)),
        ("derived anew", |home| home.rederive(), Some(13)),
        ("a day filled again", |home| home.refill(), Some(13)),
        ("a wider scope", |home| home.extend(&list(), 3), Some(13)),
        ("earlier days", |home| home.backfill(0), None),
    ];
    for (what, change, lacks) in between {
        let home = Home::built(&market, &index(), 3..5);
        (5..14).for_each(|day| home.update_alone(day));
        assert_eq!(home.lacks_since(), None, "{what}");
        (14..17).for_each(|day| home.update_alone(day));
        change(&home);
        assert_eq!(home.lacks_since(), lacks, "{what}");
        (17..DAYS - 1).for_each(|day| home.update_alone(day));
        assert_eq!(home.lacks_since(), lacks, "{what}");
        home.update(DAYS - 1);
        assert_eq!(home.lacks_since(), None, "{what}");
        if home.span().0 > 0 {
            home.backfill(0);
        }
        if what != "a wider scope" {
            home.extend(&list(), 0);
        }
        assert_same(&home, &whole, what);
    }
}

/// 600060.SH joins on day 14, and BaoStock has no row of it before: the data lacks nothing more once it was asked for.
#[test]
fn members_without_a_history_are_asked_for_once() {
    let mut market = market();
    let late = market.stocks.iter_mut().find(|stock| stock.code == "600060.SH");
    late.unwrap().absent = (0..14).collect();
    let home = Home::built(&market, &index(), 9..14);
    home.update_alone(14);
    assert_eq!(home.lacks_since(), Some(13));
    home.join();
    assert_eq!(home.lacks_since(), None);
    assert_eq!(told(&home)[1], json!({ "count": 0 }));
    let version = home.store().id();
    home.join();
    assert_eq!(home.store().id(), version);
}

/// Members of December alone and of some days of January: one update over both months knows of them from the lists of
/// the first trading day of January and of its own last day.
#[test]
fn an_update_over_the_end_of_a_month_knows_its_members() {
    let market = Market {
        lists: vec![
            (0, vec!["600010.SH", "600040.SH"]),
            (9, vec!["600010.SH", "600060.SH"]),
            (18, vec!["600010.SH", "600040.SH", "000030.SZ"]),
        ],
        ..market()
    };
    let whole = Home::built(&market, &index(), 0..DAYS).holds();
    let home = Home::built(&market, &index(), 0..5);
    home.update(DAYS - 1);
    assert_same(&home, &whole, "one update");
}

/// Two more ways at once: the index from each day on, its earlier days, the list, then an update.
#[test]
fn an_update_after_the_pieces_makes_the_build_of_all_days() {
    let market = market();
    let whole = Home::built(&market, &index_and_list(), 0..DAYS).holds();
    for cut in 1..DAYS - 1 {
        let home = Home::built(&market, &index(), cut..DAYS - 1);
        home.backfill(0);
        home.extend(&list(), 0);
        home.update(DAYS - 1);
        assert_same(
            &home,
            &whole,
            &format!("the index from day {cut}, all days, the list, the last day"),
        );
    }
}

/// 600040.SH is out of the index on the third day alone. The list's one stock has its first row on the sixth:
/// a build of the list, or a backfill of it, asks for the days before too, and gets none.
#[test]
fn a_member_that_was_out_before_the_version_s_first_day_was_out_in_every_piece() {
    let late = Stock {
        listed: Some(5),
        ..stock("300010.SZ")
    };
    let market = Market {
        stocks: vec![stock("600010.SH"), stock("600040.SH"), late],
        lists: vec![
            (0, vec!["600010.SH", "600040.SH"]),
            (2, vec!["600010.SH"]),
            (3, vec!["600010.SH", "600040.SH"]),
        ],
        ..market()
    };
    let whole = Home::built(&market, &scope(&[CSI300], &["300010.SZ"]), 0..DAYS).holds();
    let list = scope(&[], &["300010.SZ"]);
    let built = Home::built(&market, &list, 0..DAYS);
    let filled = Home::built(&market, &list, 7..DAYS);
    filled.backfill(0);
    for (home, how) in [(built, "built"), (filled, "backfilled")] {
        assert_eq!(home.span().0, 5, "{how}");
        home.extend(&index(), 0);
        home.backfill(3);
        home.backfill(0);
        assert_same(&home, &whole, how);
    }
}

/// The merge the last version is from, as the version tells it.
fn told(home: &Home) -> Value {
    let doc = read_version(&home.root, home.store().id()).unwrap();
    json!([doc.reason.code, doc.reason.params, doc.source])
}

fn source(first: &str, last: &str) -> Value {
    json!({ "kind": "baostock", "source": "baostock@0.9.4", "first": first, "last": last })
}

fn source_on(base: u64, first: &str, last: &str) -> Value {
    let mut source = source(first, last);
    source["base_version"] = base.into();
    source
}

/// The list from 2026-01-02 to 01-07, the index from 01-06, then from the weekend before, whose Monday counts; the days
/// from 2025-12-30 on, of which the first has no row; the history of 600050.SH, a member again on 2026-01-08; a stock
/// delisted before, one listed on 2026-01-02.
#[test]
fn a_version_tells_what_its_merge_was_of() {
    let mut market = market();
    let late = market.stocks.iter_mut().find(|stock| stock.code == "600040.SH");
    late.unwrap().listed = Some(14);
    let home = Home::built(&market, &list(), 14..18);
    assert_eq!(
        told(&home),
        json!(["first_build", { "days": 4 }, source("2026-01-02", "2026-01-07")])
    );

    let years = |first: i32, days: i32| json!({ "first_year": first, "last_year": 2026, "days": days });
    let wider = |days: i32| {
        let mut params = years(2026, days);
        params["name"] = "更多".into();
        params
    };
    home.extend(&index(), 16);
    assert_eq!(
        told(&home),
        json!(["scope_extend", wider(2), source_on(1, "2026-01-06", "2026-01-07")])
    );
    let (store, saturday) = (home.store(), parse_iso("2026-01-03").unwrap());
    let more = (&index(), "更多");
    home.fill(
        Histories::widening(&store, more, saturday, (market.basic(), CLIENT)).unwrap(),
        17,
    );
    assert_eq!(
        told(&home),
        json!(["scope_extend", wider(1), source_on(2, "2026-01-05", "2026-01-05")])
    );
    let since = |home: &Home| {
        let scope = read_version(&home.root, home.store().id()).unwrap().scope.unwrap();
        scope.layers.into_iter().map(|layer| layer.since).collect::<Vec<_>>()
    };
    assert_eq!(since(&home), ["2026-01-05", "2026-01-02"]);

    home.backfill(11);
    assert_eq!(
        told(&home),
        json!([
            "history_backfill",
            years(2025, 2),
            source_on(3, "2025-12-31", "2026-01-01")
        ])
    );
    assert_eq!(since(&home), ["2026-01-05", "2025-12-31"]);

    home.update(18);
    assert_eq!(
        told(&home),
        json!(["members_joined", { "count": 1 }, source_on(5, "2026-01-05", "2026-01-07")])
    );

    home.extend(&scope(&[], &["600070.SH"]), 15);
    assert_eq!(
        told(&home),
        json!(["scope_extend", wider(0), source_on(6, "2026-01-05", "2026-01-08")])
    );
    home.extend(&scope(&[], &["600040.SH"]), 12);
    let mut whole = years(2025, 7);
    whole["name"] = "更多".into();
    assert_eq!(
        told(&home),
        json!(["scope_extend", whole, source_on(7, "2026-01-02", "2026-01-08")])
    );
}

/// Three stocks have rows from the version's first day on: 600040.SH, a member of the days before alone, and 000020.SZ
/// and 000030.SZ, suspended then, whose first bars come later.
#[test]
fn days_that_no_stock_has_a_row_for_are_not_added() {
    let mut market = market();
    market.stocks.iter_mut().for_each(|stock| stock.absent.extend(0..4));
    let home = Home::built(&market, &index(), 4..DAYS);
    let (store, days) = (home.store(), [0, 1, 2, 3]);
    let mut earlier = Histories::earlier(&store, &market.dates(&days), market.input(&days, 4)).unwrap();
    let mut later = Vec::new();
    for stock in earlier.stocks().to_vec() {
        let rows = market.history(&stock.code, stock.first, stock.last);
        earlier.stock(&stock.code, &rows).unwrap();
        later.extend((!rows.rows.is_empty()).then_some(stock.code));
    }
    assert_eq!(later, ["600040.SH", "000020.SZ", "000030.SZ"]);
    assert!(earlier.is_empty());
    let stopped = earlier.finish(&market.factors(DAYS - 1)).err();
    assert!(matches!(stopped, Some(MergeError::Stop(Stop::NoBars))), "{stopped:?}");
}
