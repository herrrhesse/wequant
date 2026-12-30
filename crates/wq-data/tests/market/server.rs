//! The market behind a fake BaoStock server, and who starts an update or a build on it.

use std::any::Any;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use wq_data::backfill::{Added, backfill};
use wq_data::build::{self, Asked, build};
use wq_data::extend::extend;
use wq_data::update::{Failure, Outcome, Step, Watch, update, update_by};
use wq_source::fake::{Answer, FakeServer, Received};
use wq_source::{Query, Table};
use wq_store::date::{iso, parse_iso};

use super::*;

/// A server that answers for a market, with the rows of its days up to the one published last.
pub struct Exchange {
    pub market: Arc<Market>,
    pub server: FakeServer,
    pub published: Arc<AtomicUsize>,
}

impl Exchange {
    pub fn of(market: Market) -> Exchange {
        let (market, published) = (Arc::new(market), Arc::new(AtomicUsize::new(DAYS - 1)));
        let (behind, last) = (Arc::clone(&market), Arc::clone(&published));
        let server = FakeServer::answering(Box::new(move |query| {
            let Table { fields, rows } = behind.answer(query, last.load(Ordering::SeqCst));
            Answer {
                fields,
                rows,
                blank_when_empty: false,
            }
        }));
        Exchange {
            market,
            server,
            published,
        }
    }

    /// From now on the rows of the days after last are not there yet.
    pub fn publish(&self, last: usize) {
        self.published.store(last, Ordering::SeqCst);
    }

    /// An update in the evening of day t, for someone who hears it.
    pub fn update_for(&self, home: &Home, t: usize, watch: Arc<Listener>) -> Result<Outcome, Failure> {
        update(&home.root, self.server.config(), self.evening(t), watch)
    }

    /// One that adds at most so many days a version.
    pub fn update_by(&self, home: &Home, (most, t): (usize, usize), watch: Arc<Listener>) -> Result<Outcome, Failure> {
        update_by(most, &home.root, self.server.config(), self.evening(t), watch)
    }

    /// One that nobody stops.
    pub fn update(&self, home: &Home, t: usize) -> Outcome {
        let done = self.update_for(home, t, Arc::default()).unwrap();
        assert!(done.unfinished.is_none(), "{done:?}");
        done
    }

    /// A build of the last year in the morning of day t, for someone who hears it.
    pub fn build_for(
        &self,
        home: &Home,
        t: usize,
        scope: &Scope,
        watch: Arc<dyn Watch>,
    ) -> Result<build::Outcome, Failure> {
        self.build_at(home, self.morning(t), &asked(1, scope), watch)
    }

    pub fn build_at(
        &self,
        home: &Home,
        now: i64,
        asked: &Asked,
        watch: Arc<dyn Watch>,
    ) -> Result<build::Outcome, Failure> {
        build(&home.root, self.server.config(), asked, || now, watch, |_| ())
    }

    /// The days from the place since on that the home lacks, in the evening of day t, for someone who hears it; the
    /// pieces added.
    pub fn backfill_for(
        &self,
        home: &Home,
        (since, t): (usize, usize),
        watch: Arc<dyn Watch>,
    ) -> (Vec<Added>, Result<(), Failure>) {
        let (config, since) = (self.server.config(), self.market.days[since]);
        let mut pieces = Vec::new();
        let done = backfill(&home.root, config, since, self.evening(t), watch, |piece| {
            pieces.push(piece)
        });
        (pieces, done)
    }

    /// All of them, with nobody to stop it.
    pub fn backfill(&self, home: &Home, t: usize) -> Vec<Added> {
        let (pieces, done) = self.backfill_for(home, (0, t), Arc::<Listener>::default());
        done.unwrap();
        pieces
    }

    /// The scope's stocks added in the evening of day t, for someone who hears it; the pieces added.
    pub fn extend_for(
        &self,
        home: &Home,
        (scope, t): (&Scope, usize),
        watch: Arc<dyn Watch>,
    ) -> (Vec<Added>, Result<(), Failure>) {
        let mut pieces = Vec::new();
        let added = |piece| pieces.push(piece);
        let done = extend(
            &home.root,
            self.server.config(),
            (scope, "更多"),
            self.evening(t),
            watch,
            added,
        );
        (pieces, done)
    }

    /// All of them, with nobody to stop it.
    pub fn extend(&self, home: &Home, scope: &Scope, t: usize) -> Vec<Added> {
        let (pieces, done) = self.extend_for(home, (scope, t), quiet());
        done.unwrap();
        pieces
    }

    /// Seven o'clock in Shanghai on day t.
    pub fn evening(&self, t: usize) -> i64 {
        i64::from(self.market.days[t]) * 86_400 + 11 * 3600
    }

    /// Nine o'clock in Shanghai on day t.
    pub fn morning(&self, t: usize) -> i64 {
        i64::from(self.market.days[t]) * 86_400 + 3600
    }
}

pub fn asked(years: u32, scope: &Scope) -> Asked {
    Asked {
        years,
        scope: scope.clone(),
        pool_name: None,
    }
}

/// Hears an update, and tells it to stop once it has asked so often whether to.
#[derive(Default)]
pub struct Listener {
    pub steps: Mutex<Vec<Step>>,
    asked: AtomicUsize,
    patience: Option<usize>,
    /// Is told at once that BaoStock cannot be used, rather than have the job wait.
    in_a_hurry: bool,
}

impl Listener {
    pub fn in_a_hurry() -> Arc<Listener> {
        Arc::new(Listener {
            in_a_hurry: true,
            ..Listener::default()
        })
    }

    pub fn stopping(patience: usize) -> Arc<Listener> {
        Arc::new(Listener {
            patience: Some(patience),
            ..Listener::default()
        })
    }

    pub fn was_stopped(&self) -> bool {
        self.patience
            .is_some_and(|most| self.asked.load(Ordering::SeqCst) > most)
    }
}

impl Watch for Listener {
    fn report(&self, step: Step) {
        self.steps.lock().unwrap().push(step);
    }

    /// Only the questions without a wait count: how often a session waits for a reply is up to the clock.
    fn wait(&self, time: Duration) -> bool {
        if time.is_zero() {
            self.asked.fetch_add(1, Ordering::SeqCst);
        } else {
            std::thread::sleep(time.min(Duration::from_millis(5)));
        }
        !self.was_stopped()
    }

    fn is_patient(&self) -> bool {
        !self.in_a_hurry
    }

    fn commit(&self) -> Option<Box<dyn Any>> {
        (!self.was_stopped()).then(|| Box::new(()) as Box<dyn Any>)
    }
}

/// Tells a backfill to stop at the n-th step of a stage in the piece that begins in a year.
pub struct StopsAt {
    pub stage: &'static str,
    pub year: i32,
    pub n: usize,
    seen: AtomicUsize,
}

impl StopsAt {
    pub fn new(stage: &'static str, year: i32, n: usize) -> Arc<StopsAt> {
        Arc::new(StopsAt {
            stage,
            year,
            n,
            seen: AtomicUsize::new(0),
        })
    }
}

impl Watch for StopsAt {
    fn report(&self, step: Step) {
        if step.stage == self.stage && step.params.get("first_year") == Some(&self.year.into()) {
            self.seen.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn wait(&self, time: Duration) -> bool {
        std::thread::sleep(time.min(Duration::from_millis(5)));
        self.seen.load(Ordering::SeqCst) < self.n
    }

    fn commit(&self) -> Option<Box<dyn Any>> {
        self.wait(Duration::ZERO).then(|| Box::new(()) as Box<dyn Any>)
    }
}

impl Market {
    /// What BaoStock answers a query with the days up to last there; no rows for a stock it does not know.
    fn answer(&self, query: &Query, last: usize) -> Table {
        let place = |day: &str| self.days[..=last].binary_search(&parse_iso(day).unwrap()).ok();
        let stock = |code: &str| self.stocks.iter().find(|stock| theirs(stock.code) == code);
        match query {
            Query::TradeDates { start_date, end_date } => self.calendar(start_date, end_date),
            Query::StockBasic { .. } => self.basic(),
            Query::DailyHistoryKAStock { date } => {
                let given = |t| {
                    self.mixed
                        .filter(|(asked, _)| *asked == t)
                        .map_or(t, |(_, given)| given)
                };
                place(date).map_or(table(&SNAPSHOT, Vec::new()), |t| self.snapshot(given(t)))
            }
            Query::DailyAdjustFactor { date } => {
                place(date).map_or(table(&FACTORS, Vec::new()), |t| self.daily_factors(t))
            }
            Query::AdjustFactor { code, end_date, .. } => {
                let known = self.days[..=last].partition_point(|&day| iso(day) <= *end_date);
                let events = |stock| self.events(stock, 0..=known.saturating_sub(1));
                let mut found = table(&FACTORS, stock(code).map_or_else(Vec::new, events));
                if self.misfactored.is_some_and(|stock| theirs(stock) == *code) {
                    found.fields[0] = "stock".into();
                }
                found
            }
            Query::HistoryKDataPlus {
                code,
                fields,
                start_date,
                end_date,
                ..
            } => {
                let (first, end) = (parse_iso(start_date).unwrap(), parse_iso(end_date).unwrap());
                let days: Vec<usize> = (0..=last).filter(|&t| (first..=end).contains(&self.days[t])).collect();
                let mut found = match code.as_str() {
                    "sh.000300" => self.index_bars(&days).remove(CSI300).unwrap(),
                    "sh.000905" => table(&INDEX, Vec::new()),
                    _ => stock(code).map_or_else(
                        || table(&HISTORY, Vec::new()),
                        |stock| self.history(stock.code, first, end.min(self.days[last])),
                    ),
                };
                if self.garbled.is_some_and(|garbled| theirs(garbled) == *code) {
                    found.fields[0] = "day".into();
                    return found;
                }
                assert_eq!(*fields, found.fields.join(","));
                if code == "sh.000300" && self.misnamed.is_some_and(|before| first < before) {
                    found.fields[0] = "day".into();
                }
                found
            }
            Query::Hs300Stocks { date } => self.list(place(date).unwrap()),
            Query::Zz500Stocks { .. } => table(&MEMBERS, Vec::new()),
            query => panic!("an update does not ask for {}", query.label()),
        }
    }

    /// Every day from one to another; after the market's own days, each weekday is a trading day.
    fn calendar(&self, first: &str, last: &str) -> Table {
        let end = self.days[DAYS - 1];
        let trades = |day: i32| self.days.contains(&day) || (day > end && (day + 3) % 7 < 5);
        let days = parse_iso(first).unwrap()..=parse_iso(last).unwrap();
        let rows = days.map(|day| vec![iso(day), i32::from(trades(day)).to_string()]);
        table(&["calendar_date", "is_trading_day"], rows.collect())
    }
}

pub const FACTOR_TABLES: &str = "query_adjust_factor";
pub const EVENTS: &str = "query_daily_adjust_factor";
pub const HISTORIES: &str = "query_history_k_data_plus";

pub fn quiet() -> Arc<Listener> {
    Arc::default()
}

/// Built of the last year before the evening of day t.
pub fn built<'a>(exchange: &'a Exchange, scope: &Scope, t: usize) -> Home<'a> {
    let home = Home::empty(&exchange.market);
    let done = exchange.build_at(&home, exchange.evening(t), &asked(1, scope), quiet());
    assert_eq!(done.unwrap().version, Some(1));
    home
}

pub fn key(request: &Received) -> String {
    format!("{} {}", request.method(), request.fields.join(" "))
}

/// How often each request about one stock or one day's events was sent, of those from the n-th on.
pub fn sent(exchange: &Exchange, from: usize) -> BTreeMap<String, usize> {
    let mut sent = BTreeMap::new();
    for request in &exchange.server.requests()[from..] {
        let of_a_stock = |field: &String| field.starts_with("sh.6") || field.starts_with("sz.");
        if request.method() == EVENTS || request.fields.iter().any(of_a_stock) {
            *sent.entry(key(request)).or_default() += 1;
        }
    }
    sent
}

/// The first day of each of a stock's histories that the requests are for, in the order they were sent.
pub fn histories(requests: &[Received]) -> Vec<(String, String)> {
    let of_a_stock = requests.iter().filter(|request| request.method() == HISTORIES);
    let fields = of_a_stock.map(|request| {
        let find = |is: fn(&&String) -> bool| request.fields.iter().find(is).cloned();
        (
            find(|field| field.starts_with("sh.") || field.starts_with("sz.")).unwrap(),
            find(|field| parse_iso(field).is_some()).unwrap(),
        )
    });
    fields
        .filter(|(code, _)| code.starts_with("sh.6") || code.starts_with("sz."))
        .collect()
}

pub fn about<'a>(sent: &'a BTreeMap<String, usize>, method: &str) -> Vec<&'a str> {
    let of = |key: &&String| key.split(' ').next() == Some(method);
    sent.keys().filter(of).map(String::as_str).collect()
}

pub fn so_far(exchange: &Exchange) -> usize {
    exchange.server.requests().len()
}
