//! A BaoStock stand-in for tests: a TCP server on 127.0.0.1 that checks requests as the real server would (header,
//! length, CRC32, login) and answers in BaoStock's wire format, with numbers made up from a fixed seed (decision
//! D20: no real market data in the repository).
//!
//! Three kinds of answers:
//! - [`Synthetic`]: tables generated per request (a calendar, 3,997 stocks and 3 indexes, bars, adjustment events,
//!   index members), paged as BaoStock pages them, the k-data replies zlib-compressed;
//! - a caller's own tables, in the same form;
//! - replay: the replies of [`RawEntry`] recordings, served for the requests they were recorded for.
//!
//! Faults ([`Fault`]) make the next matching request fail: a lost session, a closed connection, a stall, a broken
//! zlib stream, an error code, a rejected CRC. [`Unruly`] makes requests fail all along, from a seed.
//!
//! What the real server puts after the fields the Python client reads is unknown; the fake ends every reply body with
//! \x01 and the CRC32 of the body, the way requests end.

use std::collections::BTreeSet;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use flate2::Compression;
use flate2::write::ZlibEncoder;

use crate::cache::RawEntry;
use crate::clock::{civil, days_from_civil};
use crate::config::{Config, Limits};
use crate::protocol::{
    CLIENT_VERSION, COMPRESSED_TYPES, HEADER_LEN, LENGTH_DIGITS, NOT_LOGGED_IN, PAGE_ROWS, SPLIT, TRAILER, crc32,
    msg_type,
};
use crate::query::Query;

mod unruly;

pub use unruly::Unruly;
use unruly::{Lack, Turn};

/// How long a new connection waits for the ones before it to close, before it counts as open beside them: the client
/// closed them, and their threads may not know yet.
const CLOSING: Duration = Duration::from_millis(500);

/// `BSERR_MESSAGE_ERROR` (消息格式不正确): the fake's answer to a request whose header, length or CRC is wrong.
pub const MESSAGE_ERROR: &str = "10004019";

/// What a fault does to the request it hits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Answer 10001001 and forget the connection's login, as when the account logs in elsewhere.
    Kick,
    /// Close the connection without answering.
    Close,
    /// Send the first half of the reply, then close.
    CloseMidReply,
    /// Never answer; wait until the client hangs up.
    Stall,
    /// Answer with a compressed reply whose zlib stream is broken.
    CorruptZlib,
    /// Answer with an error code, in an exception message (type 04).
    Error { code: String, message: String },
    /// Answer with an error code in the query's own reply type, compressed if that type is.
    ErrorInReplyType { code: String, message: String },
    /// Answer as to a request whose CRC32 does not match.
    RejectCrc,
}

/// Makes the next `times` requests of `method` (and of `page`, and with a body field equal to `field`, if given)
/// fail as `action` says; an empty `method` is every request, logins and logouts too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    pub method: String,
    pub page: Option<u64>,
    pub field: Option<String>,
    /// The first request it may be, counted from 1 over all that the server receives.
    pub from: usize,
    pub action: Action,
    pub times: usize,
}

impl Fault {
    pub fn new(method: &str, action: Action) -> Fault {
        Fault {
            method: method.into(),
            page: None,
            field: None,
            from: 0,
            action,
            times: 1,
        }
    }

    /// Every request from the n-th on (counted from 1) for good, whatever it asks.
    pub fn all_from(n: usize, action: Action) -> Fault {
        Fault {
            from: n,
            times: usize::MAX,
            ..Fault::new("", action)
        }
    }

    fn hits(&self, n: usize, method: &str, page: u64, fields: &[String]) -> bool {
        n >= self.from
            && (self.method.is_empty() || self.method == method)
            && self.page.is_none_or(|p| p == page)
            && self.field.as_ref().is_none_or(|value| fields.contains(value))
    }

    /// Only requests with a body field equal to `value` (a code or a date, say).
    pub fn with_field(mut self, value: &str) -> Fault {
        self.field = Some(value.into());
        self
    }

    pub fn on_page(mut self, page: u64) -> Fault {
        self.page = Some(page);
        self
    }

    pub fn times(mut self, times: usize) -> Fault {
        self.times = times;
        self
    }
}

/// A request as the server received it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Received {
    /// Connections are numbered from 0 in the order they were accepted.
    pub connection: usize,
    /// The request line, `\n` included.
    pub bytes: Vec<u8>,
    pub msg_type: String,
    /// The body's fields, without the CRC.
    pub fields: Vec<String>,
}

impl Received {
    pub fn method(&self) -> &str {
        self.fields.first().map(String::as_str).unwrap_or_default()
    }
}

/// The answer to a query: its fields and rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub fields: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// An empty answer's data field is blank instead of `{"record":[]}`.
    pub blank_when_empty: bool,
}

/// What answers the queries.
pub type Answers = Box<dyn Fn(&Query) -> Answer + Send + Sync>;

/// Generated answers. Every value depends only on (code, day), so pages and overlapping requests agree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Synthetic {
    /// The last day query_daily_history_k_AStock answers; later days come back empty, as before BaoStock publishes.
    pub published_through: String,
}

impl Default for Synthetic {
    fn default() -> Synthetic {
        Synthetic {
            published_through: "2026-12-11".into(),
        }
    }
}

/// Stocks in the universe; with the 3 indexes, query_stock_basic lists exactly two full pages.
pub const STOCKS: usize = 3997;
const INDEXES: [(&str, &str); 3] = [
    ("sh.000001", "合成指数甲"),
    ("sh.000300", "合成指数乙"),
    ("sh.000905", "合成指数丙"),
];
const SNAPSHOT_FIELDS: &str = "date,code,open,high,low,close,preclose,volume,amount,adjustflag,turn,tradestatus,pctChg,\
peTTM,pbMRQ,psTTM,pcfNcfTTM,isST";
const FACTOR_FIELDS: &str = "code,dividOperateDate,foreAdjustFactor,backAdjustFactor,adjustFactor";

struct Security {
    code: String,
    name: String,
    ipo: i64,
    out: Option<i64>,
    index: bool,
}

impl Synthetic {
    fn universe() -> Vec<Security> {
        let mut all: Vec<Security> = (0..STOCKS)
            .map(|i| {
                let (exchange, base) = [("sh", 600_000), ("sz", 1), ("sz", 300_001), ("sh", 688_001)][i % 4];
                let code = format!("{exchange}.{:06}", base + i / 4);
                let ipo = match i {
                    0 => days_from_civil(1999, 11, 10),
                    _ => days_from_civil(1991, 1, 1) + (mix(&[&code, "ipo"]) % 9_000) as i64,
                };
                let out = (i % 37 == 5).then(|| ipo + 2_000 + (mix(&[&code, "out"]) % 3_000) as i64);
                let name = match i {
                    _ if i % 7 == 0 => format!("合成 {i}A"),
                    _ if i % 11 == 0 => format!("*ST合成\u{3000}{i}"),
                    _ if i % 13 == 0 => format!("合成\"{i}\""),
                    _ if i % 17 == 0 => format!("合成\\{i}"),
                    _ => format!("合成{i}"),
                };
                Security {
                    code,
                    name,
                    ipo,
                    out,
                    index: false,
                }
            })
            .collect();
        all.extend(INDEXES.iter().map(|(code, name)| Security {
            code: code.to_string(),
            name: name.to_string(),
            ipo: days_from_civil(1991, 7, 15),
            out: None,
            index: true,
        }));
        all
    }

    /// Weekdays, less a synthetic set of holidays.
    fn is_trading_day(day: i64) -> bool {
        let (_, month, date) = civil(day);
        let weekday = (day + 3).rem_euclid(7); // 0 = Monday; 1970-01-01 was a Thursday
        weekday < 5
            && !(month == 1 && date == 1)
            && !(month == 10 && date <= 7)
            && !(month == 5 && date <= 3)
            && !mix(&[&day.to_string(), "holiday"]).is_multiple_of(50)
    }

    pub fn answer(&self, query: &Query) -> Answer {
        let rows = |fields: &str, rows: Vec<Vec<String>>, blank| Answer {
            fields: fields.split(',').map(str::to_string).collect(),
            rows,
            blank_when_empty: blank,
        };
        match query {
            Query::TradeDates { start_date, end_date } => {
                let days = (day(start_date)..=day(end_date))
                    .map(|d| {
                        vec![
                            date(d),
                            if Synthetic::is_trading_day(d) { "1" } else { "0" }.to_string(),
                        ]
                    })
                    .collect();
                rows("calendar_date,is_trading_day", days, false)
            }
            Query::StockBasic { code, code_name } => {
                let found = Synthetic::universe()
                    .into_iter()
                    .filter(|s| code.is_empty() || &s.code == code)
                    .filter(|s| code_name.is_empty() || s.name.contains(code_name.as_str()))
                    .map(|s| {
                        let out = s.out.map(date).unwrap_or_default();
                        let status = if s.out.is_some() { "0" } else { "1" };
                        let kind = if s.index { "2" } else { "1" };
                        vec![s.code, s.name, date(s.ipo), out, kind.into(), status.into()]
                    })
                    .collect();
                rows("code,code_name,ipoDate,outDate,type,status", found, false)
            }
            Query::AllStock { day: d } => {
                let on = day(d);
                let listed = Synthetic::universe()
                    .into_iter()
                    .filter(|s| listed(s, on) && Synthetic::is_trading_day(on))
                    .map(|s| {
                        let status = if bar_suspended(&s.code, on) { "0" } else { "1" };
                        vec![s.code, status.into(), s.name]
                    })
                    .collect();
                rows("code,tradeStatus,code_name", listed, true)
            }
            Query::HistoryKDataPlus {
                code,
                fields,
                start_date,
                end_date,
                ..
            } => {
                let Some(security) = Synthetic::universe().into_iter().find(|s| &s.code == code) else {
                    return rows(fields, Vec::new(), true);
                };
                let names: Vec<&str> = fields.split(',').collect();
                let bars = (day(start_date)..=day(end_date))
                    .filter(|&d| Synthetic::is_trading_day(d) && listed(&security, d))
                    .map(|d| names.iter().map(|f| bar_field(&security, d, f)).collect())
                    .collect();
                rows(fields, bars, false)
            }
            Query::DailyHistoryKAStock { date: d } => {
                let on = day(d);
                if !Synthetic::is_trading_day(on) || d > &self.published_through {
                    return rows(SNAPSHOT_FIELDS, Vec::new(), true);
                }
                let names: Vec<&str> = SNAPSHOT_FIELDS.split(',').collect();
                let bars = Synthetic::universe()
                    .iter()
                    .filter(|s| !s.index && listed(s, on))
                    .map(|s| names.iter().map(|f| bar_field(s, on, f)).collect())
                    .collect();
                rows(SNAPSHOT_FIELDS, bars, true)
            }
            Query::AdjustFactor {
                code,
                start_date,
                end_date,
            } => {
                let events = (day(start_date)..=day(end_date))
                    .filter(|&d| Synthetic::is_trading_day(d) && has_event(code, d))
                    .map(|d| factor_row(code, d))
                    .collect();
                rows(FACTOR_FIELDS, events, false)
            }
            Query::DailyAdjustFactor { date: d } => {
                let on = day(d);
                let events = Synthetic::universe()
                    .iter()
                    .filter(|s| !s.index && Synthetic::is_trading_day(on) && has_event(&s.code, on))
                    .map(|s| factor_row(&s.code, on))
                    .collect();
                rows(FACTOR_FIELDS, events, true)
            }
            Query::Hs300Stocks { date: d } | Query::Zz500Stocks { date: d } => {
                let (skip, take) = if matches!(query, Query::Hs300Stocks { .. }) {
                    (0, 300)
                } else {
                    (300, 500)
                };
                let on = if d.is_empty() {
                    day(&self.published_through)
                } else {
                    day(d)
                };
                let update = (on - 40..=on)
                    .rev()
                    .find(|&x| Synthetic::is_trading_day(x))
                    .unwrap_or(on);
                let mut stocks: Vec<Security> = Synthetic::universe()
                    .into_iter()
                    .filter(|s| !s.index && listed(s, on))
                    .collect();
                stocks.sort_by_key(|s| mix(&[&s.code, "weight"]));
                let members = stocks
                    .into_iter()
                    .skip(skip)
                    .take(take)
                    .map(|s| vec![date(update), s.code, s.name])
                    .collect();
                rows("updateDate,code,code_name", members, false)
            }
        }
    }
}

fn listed(security: &Security, day: i64) -> bool {
    security.ipo <= day && security.out.is_none_or(|out| day < out)
}

fn bar_suspended(code: &str, day: i64) -> bool {
    mix(&[code, &day.to_string(), "halt"]).is_multiple_of(23)
}

fn has_event(code: &str, day: i64) -> bool {
    !code.starts_with("sh.688") && mix(&[code, &day.to_string(), "event"]).is_multiple_of(199)
}

/// `12.3400`: 4 decimals from a count of cents.
fn price(cents: u64) -> String {
    format!("{}.{:02}00", cents / 100, cents % 100)
}

/// `-1.234567`: a signed number with `decimals` places from a count of its smallest units.
fn signed(units: i64, decimals: u32) -> String {
    let scale = 10_i64.pow(decimals);
    let sign = if units < 0 { "-" } else { "" };
    format!(
        "{sign}{}.{:0width$}",
        units.abs() / scale,
        units.abs() % scale,
        width = decimals as usize
    )
}

fn bar_field(security: &Security, day: i64, field: &str) -> String {
    let code = security.code.as_str();
    let r = |salt: &str| mix(&[code, &day.to_string(), salt]);
    let suspended = !security.index && bar_suspended(code, day);
    let base = 100 + mix(&[code, "base"]) % 9_900;
    let preclose = base + r("pre") % (base / 10 + 1);
    let close = preclose - preclose / 20 + r("close") % (preclose / 10 + 1);
    let open = preclose - preclose / 40 + r("open") % (preclose / 20 + 1);
    let high = close.max(open) + r("high") % (preclose / 50 + 1);
    let low = close.min(open) - r("low") % (preclose / 50 + 1);
    let volume = 100 * (1 + r("volume") % 500_000);
    let traded = |text: String| if suspended { String::new() } else { text };
    match field {
        "date" => date(day),
        "code" => code.to_string(),
        "open" => traded(price(open)),
        "high" => traded(price(high)),
        "low" => traded(price(low)),
        "close" => traded(price(close)),
        "preclose" => price(preclose),
        "volume" => traded(volume.to_string()),
        "amount" => traded(signed((volume * (low + (high - low) / 2) * 100) as i64, 4)),
        "adjustflag" => "3".into(),
        "turn" => traded(signed((r("turn") % 30_000_000) as i64, 6)),
        "tradestatus" => if suspended { "0" } else { "1" }.into(),
        "pctChg" => traded(signed(
            (close as i64 - preclose as i64) * 100_000_000 / preclose as i64,
            6,
        )),
        "peTTM" | "pbMRQ" | "psTTM" | "pcfNcfTTM" => signed((r(field) % 400_000_000) as i64 - 50_000_000, 6),
        "isST" => if security.name.contains("ST") { "1" } else { "0" }.into(),
        _ => String::new(),
    }
}

fn factor_row(code: &str, day: i64) -> Vec<String> {
    let back = 1_000_000 + (mix(&[code, &day.to_string(), "factor"]) % 4_000_000) as i64;
    let fore = 1_000_000_000_000 / back;
    vec![
        code.to_string(),
        date(day),
        signed(fore, 6),
        signed(back, 6),
        signed(back, 6),
    ]
}

/// FNV-1a over the parts, then splitmix64: a well-spread number per input, the same everywhere.
fn mix(parts: &[&str]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for byte in part.bytes().chain([0xff]) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    let mut z = hash.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn day(text: &str) -> i64 {
    let part = |r: std::ops::Range<usize>| text.get(r).and_then(|t| t.parse().ok()).unwrap_or(1);
    days_from_civil(part(0..4) as i64, part(5..7), part(8..10))
}

fn date(day: i64) -> String {
    let (y, m, d) = civil(day);
    format!("{y:04}-{m:02}-{d:02}")
}

enum Source {
    Answers(Answers),
    Replay(Vec<RawEntry>),
}

struct State {
    source: Source,
    faults: Vec<Fault>,
    unruly: Option<Unruly>,
    log: Vec<Received>,
    /// Connections with a live login; a login elsewhere ends the others'.
    logged_in: BTreeSet<usize>,
    connections: usize,
    /// The connections open now, and the most there were at once.
    open: usize,
    most_open: usize,
}

struct Shared {
    stop: AtomicBool,
    state: Mutex<State>,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// A connection more is open: its number.
    fn accepted(&self) -> usize {
        let end = Instant::now() + CLOSING;
        while self.state().open > 0 && Instant::now() < end && !self.stop.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(1));
        }
        let mut state = self.state();
        state.connections += 1;
        state.open += 1;
        state.most_open = state.most_open.max(state.open);
        state.connections - 1
    }
}

/// The server; it stops when dropped.
pub struct FakeServer {
    address: SocketAddr,
    shared: Arc<Shared>,
    accept: Option<JoinHandle<()>>,
}

impl FakeServer {
    /// A server with the default synthetic answers.
    pub fn start() -> FakeServer {
        FakeServer::synthetic(Synthetic::default())
    }

    pub fn synthetic(data: Synthetic) -> FakeServer {
        FakeServer::answering(Box::new(move |query| data.answer(query)))
    }

    /// A server with the caller's answers.
    pub fn answering(answers: Answers) -> FakeServer {
        FakeServer::launch(Source::Answers(answers))
    }

    /// A server that answers each recorded request with its recorded replies (page n with the n-th reply).
    pub fn replay(entries: Vec<RawEntry>) -> FakeServer {
        FakeServer::launch(Source::Replay(entries))
    }

    fn launch(source: Source) -> FakeServer {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1");
        listener.set_nonblocking(true).expect("nonblocking listener");
        let address = listener.local_addr().expect("local address");
        let state = State {
            source,
            faults: Vec::new(),
            unruly: None,
            log: Vec::new(),
            logged_in: BTreeSet::new(),
            connections: 0,
            open: 0,
            most_open: 0,
        };
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            state: Mutex::new(state),
        });
        let server = Arc::clone(&shared);
        let accept = thread::spawn(move || {
            while !server.stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let id = server.accepted();
                        let shared = Arc::clone(&server);
                        thread::spawn(move || {
                            serve(&shared, stream, id);
                            shared.state().open -= 1;
                        });
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(2)),
                    Err(_) => thread::sleep(Duration::from_millis(2)),
                }
            }
        });
        FakeServer {
            address,
            shared,
            accept: Some(accept),
        }
    }

    pub fn address(&self) -> String {
        self.address.to_string()
    }

    /// A client config for this server: a 2-second timeout, no wait between retries and nothing to spare it.
    pub fn config(&self) -> Config {
        Config {
            server: Some(self.address()),
            timeout: Duration::from_secs(2),
            waits: vec![Duration::ZERO; 3],
            limits: Limits::none(),
            ..Config::default()
        }
    }

    pub fn fault(&self, fault: Fault) {
        self.shared.state().faults.push(fault);
    }

    /// From now on requests go wrong as unruly says.
    pub fn be_unruly(&self, unruly: Unruly) {
        self.shared.state().unruly = Some(unruly);
    }

    /// Every request received so far, in order.
    pub fn requests(&self) -> Vec<Received> {
        self.shared.state().log.clone()
    }

    /// How many connections were made.
    pub fn connections(&self) -> usize {
        self.shared.state().connections
    }

    /// The most connections that were open at the same time.
    pub fn most_open(&self) -> usize {
        self.shared.state().most_open
    }

    /// How many requests of `method` arrived (pages count one each).
    pub fn count(&self, method: &str) -> usize {
        self.shared.state().log.iter().filter(|r| r.method() == method).count()
    }
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(accept) = self.accept.take() {
            let _ = accept.join();
        }
    }
}

/// What to do with one request.
enum Reply {
    Send(Vec<u8>),
    SendHalfAndClose(Vec<u8>),
    Close,
    Stall,
}

fn serve(shared: &Shared, mut stream: TcpStream, id: usize) {
    // On Windows an accepted socket inherits the listener's nonblocking mode.
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(20)));
    let _ = stream.set_nodelay(true);
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        if shared.stop.load(Ordering::SeqCst) {
            return;
        }
        if let Some(end) = buffer.iter().position(|&b| b == b'\n') {
            let request: Vec<u8> = buffer.drain(..=end).collect();
            let reply = handle(shared, id, request);
            let sent = match reply {
                Reply::Send(frame) => stream.write_all(&frame).and_then(|()| stream.flush()),
                Reply::SendHalfAndClose(frame) => {
                    let _ = stream.write_all(&frame[..frame.len() / 2]);
                    return;
                }
                Reply::Close => return,
                Reply::Stall => {
                    // Wait for the client to hang up (or the server to stop), answering nothing.
                    loop {
                        if shared.stop.load(Ordering::SeqCst) {
                            return;
                        }
                        match stream.read(&mut chunk) {
                            Ok(0) => return,
                            Ok(_) => {}
                            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                            Err(_) => return,
                        }
                    }
                }
            };
            if sent.is_err() {
                return;
            }
            continue;
        }
        match stream.read(&mut chunk) {
            Ok(0) => return,
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) => {}
            Err(_) => return,
        }
    }
}

/// The request line split into (type, body fields), or why the server rejects it.
fn parse_request(bytes: &[u8]) -> Result<(String, Vec<String>), &'static str> {
    let text = std::str::from_utf8(bytes).map_err(|_| "not UTF-8")?;
    let text = text.strip_suffix('\n').ok_or("no newline")?;
    if text.len() < HEADER_LEN || !text.is_char_boundary(HEADER_LEN) {
        return Err("short header");
    }
    let (head, rest) = text.split_at(HEADER_LEN);
    let parts: Vec<&str> = head.split(SPLIT).collect();
    if parts.len() != 3 || parts[0] != CLIENT_VERSION || parts[2].len() != LENGTH_DIGITS {
        return Err("bad header");
    }
    let (body, crc) = rest.rsplit_once(SPLIT).ok_or("no CRC")?;
    if crc32(format!("{head}{body}").as_bytes()) != crc {
        return Err("CRC mismatch");
    }
    if parts[2].parse::<usize>().ok() != Some(body.chars().count()) {
        return Err("length mismatch");
    }
    Ok((parts[1].to_string(), body.split(SPLIT).map(str::to_string).collect()))
}

/// The query and page a request asks for (the inverse of Query::body).
fn request_query(msg: &str, fields: &[String]) -> Option<(Query, u64)> {
    let f = |i: usize| fields.get(i).cloned().unwrap_or_default();
    let page = || f(2).parse().unwrap_or(0);
    let (method, params, page): (&str, Vec<(&str, String)>, u64) = match msg {
        msg_type::TRADE_DATES_REQUEST => (
            "query_trade_dates",
            vec![("start_date", f(4)), ("end_date", f(5))],
            page(),
        ),
        msg_type::STOCK_BASIC_REQUEST => ("query_stock_basic", vec![("code", f(4)), ("code_name", f(5))], page()),
        msg_type::ALL_STOCK_REQUEST => ("query_all_stock", vec![("day", f(4))], page()),
        msg_type::K_DATA_PLUS_REQUEST => (
            "query_history_k_data_plus",
            vec![
                ("code", f(4)),
                ("fields", f(5)),
                ("start_date", f(6)),
                ("end_date", f(7)),
                ("frequency", f(8)),
                ("adjustflag", f(9)),
            ],
            page(),
        ),
        msg_type::DAILY_K_ASTOCK_REQUEST => ("query_daily_history_k_AStock", vec![("date", f(2))], 1),
        msg_type::ADJUST_FACTOR_REQUEST => (
            "query_adjust_factor",
            vec![("code", f(4)), ("start_date", f(5)), ("end_date", f(6))],
            page(),
        ),
        msg_type::DAILY_ADJUST_FACTOR_REQUEST => ("query_daily_adjust_factor", vec![("date", f(2))], 1),
        msg_type::HS300_REQUEST => ("query_hs300_stocks", vec![("date", f(4))], page()),
        msg_type::ZZ500_REQUEST => ("query_zz500_stocks", vec![("date", f(4))], page()),
        _ => return None,
    };
    if f(0) != method || page == 0 {
        return None;
    }
    let params: Vec<(String, String)> = params.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    Query::from_parts(method, &params).ok().map(|query| (query, page))
}

fn reply_type(request: &str) -> &'static str {
    match request {
        msg_type::LOGIN_REQUEST => msg_type::LOGIN_RESPONSE,
        msg_type::LOGOUT_REQUEST => msg_type::LOGOUT_RESPONSE,
        msg_type::TRADE_DATES_REQUEST => msg_type::TRADE_DATES_RESPONSE,
        msg_type::STOCK_BASIC_REQUEST => msg_type::STOCK_BASIC_RESPONSE,
        msg_type::ALL_STOCK_REQUEST => msg_type::ALL_STOCK_RESPONSE,
        msg_type::K_DATA_PLUS_REQUEST => msg_type::K_DATA_PLUS_RESPONSE,
        msg_type::DAILY_K_ASTOCK_REQUEST => msg_type::DAILY_K_ASTOCK_RESPONSE,
        msg_type::ADJUST_FACTOR_REQUEST => msg_type::ADJUST_FACTOR_RESPONSE,
        msg_type::DAILY_ADJUST_FACTOR_REQUEST => msg_type::DAILY_ADJUST_FACTOR_RESPONSE,
        msg_type::HS300_REQUEST => msg_type::HS300_RESPONSE,
        msg_type::ZZ500_REQUEST => msg_type::ZZ500_RESPONSE,
        _ => msg_type::EXCEPTION,
    }
}

fn handle(shared: &Shared, id: usize, request: Vec<u8>) -> Reply {
    let mut state = shared.state();
    let parsed = parse_request(&request);
    let (msg, fields) = parsed.clone().unwrap_or_default();
    state.log.push(Received {
        connection: id,
        bytes: request,
        msg_type: msg.clone(),
        fields: fields.clone(),
    });
    if parsed.is_err() {
        return Reply::Send(error_frame(msg_type::EXCEPTION, MESSAGE_ERROR, "消息格式不正确", &[]));
    }
    let user = fields.get(1).cloned().unwrap_or_default();
    let method = fields.first().cloned().unwrap_or_default();
    let reply = reply_type(&msg);
    let session = matches!(msg.as_str(), msg_type::LOGIN_REQUEST | msg_type::LOGOUT_REQUEST);
    let asked = if session { None } else { request_query(&msg, &fields) };
    if !session && asked.is_none() {
        return Reply::Send(error_frame(
            msg_type::EXCEPTION,
            "10004020",
            "错误的消息类型",
            &[&method],
        ));
    }
    let page = asked.as_ref().map_or(0, |(_, page)| *page);
    let n = state.log.len();
    let (mut action, mut lack) = (None, Lack::Nothing);
    if let Some(at) = state
        .faults
        .iter()
        .position(|fault| fault.hits(n, &method, page, &fields))
    {
        action = Some(state.faults[at].action.clone());
        state.faults[at].times -= 1;
        if state.faults[at].times == 0 {
            state.faults.remove(at);
        }
    } else if let Some(turn) = state
        .unruly
        .and_then(|unruly| unruly.turn(n, asked.as_ref().map(|(query, _)| query)))
    {
        match turn {
            Turn::Fails(how) => action = Some(how),
            Turn::Lacks(rows) => lack = rows,
        }
    }
    if let Some(action) = action {
        let error = |reply: &str, code: &str, message: &str| error_frame(reply, code, message, &[&method, &user]);
        return match action {
            Action::Kick => {
                state.logged_in.remove(&id);
                Reply::Send(error(msg_type::EXCEPTION, NOT_LOGGED_IN, "用户未登陆"))
            }
            Action::Close => Reply::Close,
            Action::Stall => Reply::Stall,
            Action::CloseMidReply => match &asked {
                Some((query, page)) => {
                    Reply::SendHalfAndClose(answer_frame(&state.source, (query, *page), &user, reply, lack))
                }
                None => Reply::SendHalfAndClose(error(reply, "0", "success")),
            },
            Action::CorruptZlib => {
                let mut broken = vec![0x78, 0x9c, 0xff, 0xff, 0x00, 0x13, 0x37];
                broken.extend_from_slice(b"not a deflate stream");
                Reply::Send(raw_frame(msg_type::K_DATA_PLUS_RESPONSE, &broken))
            }
            Action::Error { code, message } => {
                let kind = if session { reply } else { msg_type::EXCEPTION };
                Reply::Send(error(kind, &code, &message))
            }
            Action::ErrorInReplyType { code, message } => Reply::Send(error(reply, &code, &message)),
            Action::RejectCrc => Reply::Send(error(msg_type::EXCEPTION, MESSAGE_ERROR, "消息格式不正确")),
        };
    }
    let Some((query, page)) = asked else {
        if msg == msg_type::LOGIN_REQUEST {
            state.logged_in.clear();
            state.logged_in.insert(id);
        } else {
            state.logged_in.remove(&id);
        }
        return Reply::Send(error_frame(reply, "0", "success", &[&method, &user]));
    };
    if !state.logged_in.contains(&id) {
        return Reply::Send(error_frame(
            msg_type::EXCEPTION,
            NOT_LOGGED_IN,
            "用户未登陆",
            &[&method, &user],
        ));
    }
    Reply::Send(answer_frame(&state.source, (&query, page), &user, reply, lack))
}

fn answer_frame(source: &Source, (query, page): (&Query, u64), user: &str, reply: &str, lack: Lack) -> Vec<u8> {
    let method = query.method();
    match source {
        Source::Replay(entries) => {
            let recorded = entries.iter().find(|e| e.query().ok().as_ref() == Some(query));
            match recorded.and_then(|e| e.frames.get(page as usize - 1)) {
                Some(frame) => frame.clone(),
                None => error_frame(msg_type::EXCEPTION, "10004006", "没有录制这个请求", &[method, user]),
            }
        }
        Source::Answers(answers) => {
            let Answer {
                fields,
                rows,
                blank_when_empty,
            } = answers(query);
            let rows = lack.left(rows);
            let paged = query.layout().paged;
            let first = if paged { (page as usize - 1) * PAGE_ROWS } else { 0 };
            let last = if paged {
                (first + PAGE_ROWS).min(rows.len())
            } else {
                rows.len()
            };
            let slice = rows.get(first.min(last)..last).unwrap_or_default();
            let data = if slice.is_empty() && blank_when_empty {
                String::new()
            } else {
                json_rows(slice)
            };
            let fields = fields.join(",");
            let p = page.to_string();
            let per = PAGE_ROWS.to_string();
            let parts: Vec<&str> = match query {
                Query::TradeDates { start_date, end_date } => {
                    vec![method, user, &p, &per, &data, start_date, end_date, &fields]
                }
                Query::StockBasic { code, code_name } => {
                    vec![method, user, &p, &per, &data, code, code_name, &fields]
                }
                Query::AllStock { day } => vec![method, user, &p, &per, &data, day, &fields],
                Query::HistoryKDataPlus {
                    code,
                    start_date,
                    end_date,
                    frequency,
                    adjustflag,
                    ..
                } => vec![
                    method, user, &p, &per, &data, code, &fields, start_date, end_date, frequency, adjustflag,
                ],
                Query::DailyHistoryKAStock { date } | Query::DailyAdjustFactor { date } => {
                    vec![method, user, &data, &fields, date]
                }
                Query::AdjustFactor {
                    code,
                    start_date,
                    end_date,
                } => {
                    vec![method, user, &p, &per, &data, code, start_date, end_date, &fields]
                }
                Query::Hs300Stocks { date } | Query::Zz500Stocks { date } => {
                    vec![method, user, &p, &per, &data, date, &fields]
                }
            };
            let body = ["0", "success"]
                .iter()
                .copied()
                .chain(parts)
                .collect::<Vec<_>>()
                .join(&SPLIT.to_string());
            frame(reply, &body)
        }
    }
}

/// `{"record":[[...],\n [...]]}` with a space after each comma, so the client has whitespace to remove. Characters
/// from U+2000 up are written as \u escapes on even rows and as themselves on odd rows: an escaped U+3000 survives
/// the client's whitespace removal, a literal one does not.
fn json_rows(rows: &[Vec<String>]) -> String {
    let rows: Vec<String> = rows
        .iter()
        .enumerate()
        .map(|(n, row)| {
            let cells: Vec<String> = row.iter().map(|cell| json_string(cell, n % 2 == 0)).collect();
            format!("[{}]", cells.join(", "))
        })
        .collect();
    format!("{{\"record\": [{}]}}", rows.join(",\n "))
}

fn json_string(text: &str, escape_wide: bool) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 || (escape_wide && (c as u32) >= 0x2000) => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A reply frame: header, body (zlib-compressed for the compressed types) with \x01 and its CRC32, trailer.
pub fn frame(reply: &str, body: &str) -> Vec<u8> {
    let body = format!("{body}{SPLIT}{}", crc32(body.as_bytes()));
    if COMPRESSED_TYPES.contains(&reply) {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(body.as_bytes()).expect("compress in memory");
        raw_frame(reply, &encoder.finish().expect("compress in memory"))
    } else {
        raw_frame(reply, body.as_bytes())
    }
}

fn raw_frame(reply: &str, body: &[u8]) -> Vec<u8> {
    let mut out = format!(
        "{CLIENT_VERSION}{SPLIT}{reply}{SPLIT}{:0width$}",
        body.len(),
        width = LENGTH_DIGITS
    )
    .into_bytes();
    out.extend_from_slice(body);
    out.extend_from_slice(TRAILER);
    out
}

fn error_frame(reply: &str, code: &str, message: &str, rest: &[&str]) -> Vec<u8> {
    let body = [code, message]
        .iter()
        .chain(rest)
        .copied()
        .collect::<Vec<_>>()
        .join(&SPLIT.to_string());
    frame(reply, &body)
}
