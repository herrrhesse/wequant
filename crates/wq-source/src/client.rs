//! The TCP client: one BaoStock session per process, with timeouts, retries and a new login when the session is lost.

use std::fmt;
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{self, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use crate::clock::shanghai_stamp;
use crate::error::{Error, NetworkKind, Result};
use crate::guard;
use crate::protocol::{
    Cut, PORT, PUBLIC_HOST, SPLIT, SUCCESS, VIP_HOST, encode_request, is_complete, msg_type, reply_body,
};
use crate::query::Query;
use crate::reply::{next_page, parse_page};
use crate::table::Table;

/// A reply larger than this is not BaoStock's (a whole-market day is a few hundred kilobytes compressed).
const MAX_REPLY: usize = 1 << 30;
/// The longest a session's drop waits for its logout reply.
const DROP_LOGOUT_TIMEOUT: Duration = Duration::from_secs(5);
/// The longest a connection may take to come about.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// How long apart a reply is looked for: soon at first, then no longer than a tenth of a quick answer takes.
const FIRST_NAP: Duration = Duration::from_millis(1);
const LONGEST_NAP: Duration = Duration::from_millis(10);
/// `ALPHABET` of login.loginout: the Base62 digits of an API key.
const BASE62: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// How to reach BaoStock and how patient to be.
#[derive(Clone)]
pub struct Config {
    /// baostock.login's user_id; `anonymous` by default.
    pub user_id: String,
    /// baostock.login's password; `123456` by default.
    pub password: String,
    /// A BaoStock API key (baostock.set_API_key). A key sends the login to vip-api.baostock.com with the key as its
    /// options; without one the client talks to public-api.baostock.com with options `0`.
    pub api_key: Option<String>,
    /// `host:port` to use instead of BaoStock's servers (the tests' fake server).
    pub server: Option<String>,
    /// How long one connect, read or write may wait.
    pub timeout: Duration,
    /// How many times a failed query is tried again.
    pub retries: u32,
    /// The wait before the first retry; it doubles before each next one.
    pub backoff: Duration,
    /// Another login that takes the session over twice within this time is of a program in use: the query ends
    /// (TakenOver), since to log in once more would only end that program's session again.
    pub truce: Duration,
    /// How the session waits, for a reply, a connection or the next try.
    pub pause: Pause,
}

/// Waits for some time, or no longer than until the caller wants the session to stop: whether it goes on.
#[derive(Clone)]
pub struct Pause(Arc<dyn Fn(Duration) -> bool + Send + Sync>);

impl Pause {
    pub fn new(wait: impl Fn(Duration) -> bool + Send + Sync + 'static) -> Pause {
        Pause(Arc::new(wait))
    }

    fn wait(&self, time: Duration) -> Result<()> {
        if (self.0)(time) { Ok(()) } else { Err(Error::Stopped) }
    }

    /// What `once` gives, asked again until it is there, less and less often: Stopped, or a Timeout after `timeout`.
    fn until<T>(&self, timeout: Duration, mut once: impl FnMut() -> Result<Option<T>>) -> Result<T> {
        let end = Instant::now() + timeout;
        let mut nap = FIRST_NAP;
        loop {
            if let Some(found) = once()? {
                return Ok(found);
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::network(NetworkKind::Timeout, format!("after {timeout:?}")));
            }
            self.wait(nap.min(left))?;
            nap = (nap * 2).min(LONGEST_NAP);
        }
    }
}

impl fmt::Debug for Pause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Pause")
    }
}

impl Default for Pause {
    fn default() -> Pause {
        Pause::new(|time| {
            thread::sleep(time);
            true
        })
    }
}

impl Default for Config {
    fn default() -> Config {
        Config {
            user_id: "anonymous".into(),
            password: "123456".into(),
            api_key: None,
            server: None,
            timeout: Duration::from_secs(60),
            retries: 3,
            backoff: Duration::from_secs(1),
            truce: Duration::from_secs(600),
            pause: Pause::default(),
        }
    }
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("user_id", &self.user_id)
            .field("password", &"***")
            .field("api_key", &self.api_key.as_ref().map(|_| "***"))
            .field("server", &self.server)
            .field("timeout", &self.timeout)
            .field("retries", &self.retries)
            .field("backoff", &self.backoff)
            .field("truce", &self.truce)
            .finish_non_exhaustive()
    }
}

impl Config {
    /// The API key, if one is set ("0", baostock's placeholder, counts as none); an error if it is malformed.
    fn key(&self) -> Result<Option<&str>> {
        match self.api_key.as_deref() {
            None | Some("") | Some("0") => Ok(None),
            Some(key) => check_api_key(key).map(|()| Some(key)),
        }
    }

    /// `host:port` of the server to use: the override, else vip-api for a key starting with `bs-`, else public-api.
    pub fn address(&self) -> Result<String> {
        if let Some(server) = &self.server {
            return Ok(server.clone());
        }
        let host = match self.key()? {
            Some(key) if key.starts_with("bs-") => VIP_HOST,
            _ => PUBLIC_HOST,
        };
        Ok(format!("{host}:{PORT}"))
    }

    /// The login message's options field: the API key, or `0`.
    fn login_options(&self) -> Result<String> {
        Ok(self.key()?.unwrap_or("0").to_string())
    }
}

/// login.loginout.valid_API_key: `bs-`, a 2-character role, a 27-character payload and a checksum character, all
/// Base62; the checksum is the sum of the role's and payload's digit values mod 62.
pub fn check_api_key(key: &str) -> Result<()> {
    let bad = |why: &str| Err(Error::InvalidApiKey(why.to_string()));
    let chars: Vec<char> = key.chars().collect();
    if chars.len() != 33 {
        return bad("length must be 33");
    }
    if !key.starts_with("bs-") {
        return bad("prefix must be bs-");
    }
    let digit = |c: &char| BASE62.find(*c);
    if chars[3..].iter().any(|c| digit(c).is_none()) {
        return bad("contains non-Base62 characters");
    }
    let sum: usize = chars[3..32].iter().filter_map(digit).sum();
    if BASE62.as_bytes()[sum % 62] as char != chars[32] {
        return bad("checksum mismatch");
    }
    Ok(())
}

static OPEN: Mutex<bool> = Mutex::new(false);
static CLOSED: Condvar = Condvar::new();

fn open_flag() -> MutexGuard<'static, bool> {
    OPEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The right to talk to BaoStock: one holder per process, since a second login would end the first session.
/// (The Python version ran BaoStock in a child process; the Rust one holds this lock instead.)
#[derive(Debug)]
pub struct SessionLock(());

impl SessionLock {
    /// Waits until no other session is open.
    pub fn acquire() -> SessionLock {
        let mut open = open_flag();
        while *open {
            open = CLOSED.wait(open).unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        *open = true;
        SessionLock(())
    }

    /// The lock if no other session is open.
    pub fn try_acquire() -> Option<SessionLock> {
        let mut open = open_flag();
        if *open {
            return None;
        }
        *open = true;
        Some(SessionLock(()))
    }
}

impl Drop for SessionLock {
    fn drop(&mut self) {
        *open_flag() = false;
        CLOSED.notify_all();
    }
}

/// One TCP connection to a BaoStock server: requests out, replies in.
#[derive(Debug)]
pub struct Connection {
    /// Does not block: whoever waits for it can stop.
    stream: TcpStream,
    timeout: Duration,
    pause: Pause,
}

impl Connection {
    /// Connects to `address` (`host:port`), every read and write limited to `timeout`, the connecting to 15 seconds of
    /// it. Error::Refused, before anything is sent or looked up, for a server this program may not connect to
    /// (guard.rs).
    pub fn open(address: &str, timeout: Duration, pause: &Pause) -> Result<Connection> {
        guard::check(address)?;
        let limit = timeout.min(CONNECT_TIMEOUT);
        let (sender, found) = mpsc::channel();
        let target = address.to_string();
        // nothing ends a name lookup or a connect halfway: they have a thread, left alone if the caller stops waiting
        thread::spawn(move || sender.send(Connection::connect(&target, limit)));
        let stream = pause.until(limit + CONNECT_TIMEOUT, || match found.try_recv() {
            Ok(stream) => stream.map(Some),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(Error::network(NetworkKind::Connect, "the connecting stopped")),
        })?;
        let pause = pause.clone();
        Ok(Connection { stream, timeout, pause })
    }

    #[allow(clippy::disallowed_methods)] // the one place that connects, behind the guard
    fn connect(address: &str, timeout: Duration) -> Result<TcpStream> {
        guard::check(address)?;
        let targets = address
            .to_socket_addrs()
            .map_err(|e| Error::network(NetworkKind::Connect, format!("{address}: {e}")))?;
        let mut last = format!("{address}: no address");
        for target in targets {
            match TcpStream::connect_timeout(&target, timeout) {
                Ok(stream) => {
                    let setup = stream.set_nonblocking(true).and_then(|()| stream.set_nodelay(true));
                    setup.map_err(|e| Error::network(NetworkKind::Connect, e.to_string()))?;
                    return Ok(stream);
                }
                Err(e) => last = format!("{address}: {e}"),
            }
        }
        Err(Error::network(NetworkKind::Connect, last))
    }

    /// Sends one request (already encoded) and reads its reply up to and including the trailer. A read that waits
    /// past the timeout, or a connection that closes first, is an error at once.
    pub fn exchange(&mut self, request: &[u8]) -> Result<Vec<u8>> {
        let mut sent = 0;
        while sent < request.len() {
            sent += self.waited("sending", |stream| stream.write(&request[sent..]))?;
        }
        let mut received = Vec::new();
        let mut chunk = vec![0u8; 64 * 1024];
        loop {
            let during = format!("after {} bytes of the reply", received.len());
            let n = self.waited(&during, |stream| stream.read(&mut chunk))?;
            if n == 0 {
                return Err(Error::network(
                    NetworkKind::Disconnected,
                    format!("after {} bytes of the reply", received.len()),
                ));
            }
            received.extend_from_slice(&chunk[..n]);
            if is_complete(&received) {
                return Ok(received);
            }
            if received.len() > MAX_REPLY {
                return Err(Error::protocol(format!("no end marker in {} bytes", received.len())));
            }
        }
    }

    /// A read or a write of the stream, waited for.
    fn waited(&mut self, during: &str, mut once: impl FnMut(&mut TcpStream) -> io::Result<usize>) -> Result<usize> {
        let stream = &mut self.stream;
        let found = self.pause.until(self.timeout, || match once(stream) {
            Ok(n) => Ok(Some(n)),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => Ok(None),
            Err(e) => Err(network_error(&e)),
        });
        found.map_err(|error| match error {
            Error::Network { kind, detail } => Error::network(kind, format!("{during}: {detail}")),
            error => error,
        })
    }
}

fn network_error(error: &io::Error) -> Error {
    let kind = match error.kind() {
        io::ErrorKind::TimedOut => NetworkKind::Timeout,
        io::ErrorKind::ConnectionReset
        | io::ErrorKind::ConnectionAborted
        | io::ErrorKind::BrokenPipe
        | io::ErrorKind::UnexpectedEof => NetworkKind::Disconnected,
        _ => NetworkKind::Io,
    };
    Error::network(kind, error.to_string())
}

/// What a session has done so far.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stats {
    /// Every request sent: logins, logouts and each page.
    pub requests: u64,
    pub logins: u64,
    pub retries: u64,
    /// Every failure, retried or not, as text.
    pub errors: Vec<String>,
}

/// A query's answer with the replies it came in, as received (each page's bytes, trailer included).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    pub table: Table,
    pub frames: Vec<Vec<u8>>,
}

/// One try at a query: the replies received and what they amount to.
#[derive(Debug)]
pub struct Attempt {
    pub frames: Vec<Vec<u8>>,
    pub result: Result<Table>,
}

/// A logged-in BaoStock session. Only one exists per process at a time; dropping it logs out.
#[derive(Debug)]
pub struct Session {
    config: Config,
    address: String,
    options: String,
    /// None: the connection broke or the session was lost; the next query connects and logs in first.
    connection: Option<Connection>,
    /// When another login last took the session over.
    taken: Option<Instant>,
    stats: Stats,
    _lock: SessionLock,
}

impl Session {
    /// Logs in, first waiting until no other session of this process is open. A login that fails is tried again as a
    /// query is.
    pub fn open(config: Config) -> Result<Session> {
        let (address, options) = prepare(&config)?;
        Session::start(config, address, options, SessionLock::acquire())
    }

    /// Logs in, or Busy if another session of this process is open.
    pub fn try_open(config: Config) -> Result<Session> {
        let (address, options) = prepare(&config)?;
        let lock = SessionLock::try_acquire().ok_or(Error::Busy)?;
        Session::start(config, address, options, lock)
    }

    fn start(config: Config, address: String, options: String, lock: SessionLock) -> Result<Session> {
        let mut session = Session {
            config,
            address,
            options,
            connection: None,
            taken: None,
            stats: Stats::default(),
            _lock: lock,
        };
        let mut tries = 0;
        while let Err(error) = session.login() {
            session.failed(error, &mut tries)?;
        }
        Ok(session)
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn stats(&self) -> &Stats {
        &self.stats
    }

    /// A query's rows, every page read, retried as `config` says.
    pub fn query(&mut self, query: &Query) -> Result<Table> {
        self.fetch(query, &mut |_| {}).map(|fetched| fetched.table)
    }

    /// A query's rows and the replies they came in. `on_page` hears the number of rows read so far after each page
    /// with rows (from 0 again when a retry starts over).
    ///
    /// A failure is tried again up to `retries` times, after `backoff`, then twice that, and so on, starting over
    /// from the first page:
    /// - a network or protocol error drops the connection; the retry connects and logs in again;
    /// - 10001001 (another login took the session) logs in again on a new connection, but not a second time within
    ///   `truce`: TakenOver;
    /// - other error codes are retried on the same connection, as the Python version does;
    /// - an outdated client, an invalid request or key, and an exhausted retry budget end the query.
    pub fn fetch(&mut self, query: &Query, on_page: &mut dyn FnMut(usize)) -> Result<Fetched> {
        query.check()?;
        let mut tries = 0;
        loop {
            let mut frames = Vec::new();
            let result = self.ready().and_then(|()| self.try_query(query, on_page, &mut frames));
            match result {
                Ok(table) => return Ok(Fetched { table, frames }),
                Err(error) => self.failed(error, &mut tries)?,
            }
        }
    }

    /// Takes a failed try down and waits before the next one; the error where there is none.
    fn failed(&mut self, error: Error, tries: &mut u32) -> Result<()> {
        self.stats.errors.push(error.to_string());
        if !matches!(error, Error::Server { .. }) {
            self.connection = None;
        }
        if matches!(error, Error::NotLoggedIn { .. }) {
            let before = self.taken.replace(Instant::now());
            if before.is_some_and(|before| before.elapsed() < self.config.truce) {
                return Err(Error::TakenOver);
            }
        }
        if !retryable(&error) || *tries >= self.config.retries {
            return Err(error);
        }
        let backoff = self.config.backoff.saturating_mul(1 << (*tries).min(16));
        self.config.pause.wait(backoff)?;
        *tries += 1;
        self.stats.retries += 1;
        Ok(())
    }

    /// One try at a query, without retries, keeping whatever replies came back (for recording BaoStock's answers,
    /// errors included).
    pub fn attempt(&mut self, query: &Query) -> Attempt {
        let mut frames = Vec::new();
        let result = query
            .check()
            .and_then(|()| self.ready())
            .and_then(|()| self.try_query(query, &mut |_| {}, &mut frames));
        if matches!(
            result,
            Err(Error::Network { .. } | Error::Protocol(_) | Error::NotLoggedIn { .. })
        ) {
            self.connection = None;
        }
        Attempt { frames, result }
    }

    /// Logs out and closes the connection.
    pub fn logout(mut self) -> Result<()> {
        self.close()
    }

    fn ready(&mut self) -> Result<()> {
        if self.connection.is_none() {
            self.login()?;
        }
        Ok(())
    }

    /// login.loginout.login on a new connection: `login`, user, password and options joined with \x01.
    fn login(&mut self) -> Result<()> {
        self.connection = None;
        let mut connection = Connection::open(&self.address, self.config.timeout, &self.config.pause)?;
        let body = ["login", &self.config.user_id, &self.config.password, &self.options].join(&SPLIT.to_string());
        self.stats.requests += 1;
        self.stats.logins += 1;
        let reply = connection.exchange(&encode_request(msg_type::LOGIN_REQUEST, &body))?;
        check_reply("login", &reply)?;
        self.connection = Some(connection);
        Ok(())
    }

    /// login.loginout.logout: `logout`, user and the time in Shanghai; then the connection closes.
    fn close(&mut self) -> Result<()> {
        let Some(mut connection) = self.connection.take() else {
            return Ok(());
        };
        let body = ["logout", &self.config.user_id, &shanghai_stamp()].join(&SPLIT.to_string());
        self.stats.requests += 1;
        let reply = connection.exchange(&encode_request(msg_type::LOGOUT_REQUEST, &body))?;
        check_reply("logout", &reply)
    }

    /// Every page of a query on the current connection: the first page, then the next one for as long as a page
    /// comes back full (ResultData.next()).
    fn try_query(&mut self, query: &Query, on_page: &mut dyn FnMut(usize), frames: &mut Vec<Vec<u8>>) -> Result<Table> {
        let layout = query.layout();
        let mut table = Table::default();
        let mut number = 1;
        loop {
            let body = query.body(&self.config.user_id, number);
            let connection = self
                .connection
                .as_mut()
                .ok_or_else(|| Error::network(NetworkKind::Io, "not connected"))?;
            self.stats.requests += 1;
            let frame = connection.exchange(&encode_request(layout.request_type, &body))?;
            frames.push(frame);
            let page = parse_page(query, frames.last().map(Vec::as_slice).unwrap_or_default(), number == 1)?;
            let next = next_page(&layout, &page)?;
            if number == 1 {
                table.fields = page.fields;
            }
            if !page.rows.is_empty() {
                table.rows.extend(page.rows);
                on_page(table.rows.len());
            }
            match next {
                Some(n) => number = n,
                None => return Ok(table),
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(connection) = &mut self.connection {
            connection.timeout = self.config.timeout.min(DROP_LOGOUT_TIMEOUT);
            let _ = self.close();
        }
    }
}

/// A login's or logout's reply: an error unless its code is 0. No code means a lost session here, not even 10001001.
fn check_reply(method: &str, reply: &[u8]) -> Result<()> {
    let body = reply_body(reply, Cut::DropLast)?;
    let parts: Vec<&str> = body.split(SPLIT).collect();
    if parts.len() < 2 {
        return Err(Error::protocol(format!(
            "{method}: reply body has {} fields",
            parts.len()
        )));
    }
    if parts[0] != SUCCESS {
        return Err(Error::Server {
            method: method.into(),
            code: parts[0].into(),
            message: parts[1].into(),
        });
    }
    Ok(())
}

/// The server address and login options of a config, after checking its user, password and API key.
fn prepare(config: &Config) -> Result<(String, String)> {
    for (name, value) in [("user_id", &config.user_id), ("password", &config.password)] {
        if value.is_empty() || value.contains([SPLIT, '\n']) {
            return Err(Error::InvalidRequest(format!(
                "login {name} is empty or holds a separator"
            )));
        }
    }
    Ok((config.address()?, config.login_options()?))
}

fn retryable(error: &Error) -> bool {
    match error {
        Error::Network { .. } | Error::Protocol(_) | Error::NotLoggedIn { .. } => true,
        Error::Server { .. } => !error.is_version_expired(),
        Error::Refused { .. }
        | Error::TakenOver
        | Error::Stopped
        | Error::InvalidRequest(_)
        | Error::InvalidApiKey(_)
        | Error::Busy
        | Error::Cache { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic key with a valid checksum.
    fn key() -> String {
        let body = "Ab".to_string() + &"x".repeat(27);
        let sum: usize = body.chars().map(|c| BASE62.find(c).unwrap()).sum();
        format!("bs-{body}{}", BASE62.as_bytes()[sum % 62] as char)
    }

    #[test]
    fn api_keys() {
        check_api_key(&key()).unwrap();
        let mut wrong = key();
        wrong.pop();
        wrong.push('!');
        assert!(check_api_key(&wrong).is_err());
        assert!(check_api_key("bs-short").is_err());
        assert!(check_api_key(&key().replacen("bs-", "xx-", 1)).is_err());
        let mut checksum = key().into_bytes();
        checksum[32] = if checksum[32] == b'0' { b'1' } else { b'0' };
        assert!(check_api_key(&String::from_utf8(checksum).unwrap()).is_err());
    }

    /// As of a session whose connection broke: the query connects first.
    #[test]
    fn a_refused_server_ends_the_query_at_once() {
        let address = "192.0.2.1:10030"; // of the block kept for documentation
        let mut session = Session {
            config: Config {
                backoff: Duration::ZERO,
                ..Config::default()
            },
            address: address.into(),
            options: "0".into(),
            connection: None,
            taken: None,
            stats: Stats::default(),
            _lock: SessionLock::acquire(),
        };
        let query = Query::trade_dates("2026-12-01", "2026-12-23");
        let refused = Error::Refused {
            address: address.into(),
        };
        assert_eq!(session.query(&query).unwrap_err(), refused);
        assert_eq!(session.stats().errors, [refused.to_string()], "tried again");
    }

    #[test]
    fn the_key_picks_the_server_and_the_login_options() {
        let public = Config::default();
        assert_eq!(public.address().unwrap(), "public-api.baostock.com:10030");
        assert_eq!(public.login_options().unwrap(), "0");
        let vip = Config {
            api_key: Some(key()),
            ..Config::default()
        };
        assert_eq!(vip.address().unwrap(), "vip-api.baostock.com:10030");
        assert_eq!(vip.login_options().unwrap(), key());
        let bad = Config {
            api_key: Some("not-a-key".into()),
            ..Config::default()
        };
        assert!(matches!(bad.address(), Err(Error::InvalidApiKey(_))));
        let test = Config {
            server: Some("127.0.0.1:1".into()),
            ..Config::default()
        };
        assert_eq!(test.address().unwrap(), "127.0.0.1:1");
        assert!(!format!("{vip:?}").contains(&key()));
    }
}
