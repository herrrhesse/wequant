//! A session with BaoStock: one per process, with retries and a new login when it is lost, within what BaoStock is to
//! be spared (config::Limits).

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::clock::shanghai_stamp;
use crate::config::{Config, Event};
use crate::connection::{Connection, Making};
use crate::error::{Again, Error, NetworkKind, Result, Trouble};
use crate::protocol::{Cut, SPLIT, SUCCESS, encode_request, msg_type, reply_body};
use crate::query::Query;
use crate::reply::{next_page, parse_page};
use crate::table::Table;

/// The longest a logout is waited for: the connection closes either way.
const LOGOUT_TIMEOUT: Duration = Duration::from_secs(3);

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
    /// How often a query that failed is tried again, up to all of the config's waits.
    patience: usize,
    /// The last login did not come about.
    outside: bool,
    /// When another login last took the session over.
    taken: Option<Instant>,
    /// Something failed since the last answer.
    failing: bool,
    stats: Stats,
    _lock: SessionLock,
}

impl Session {
    /// Logs in, first waiting until no other session of this process is open. A login that fails is tried again as a
    /// query is.
    pub fn open(config: Config) -> Result<Session> {
        let mut session = Session::closed(config)?;
        let mut tries = 0;
        while let Err(error) = session.login() {
            session.failed("login", error, &mut tries)?;
        }
        Ok(session)
    }

    /// One that logs in for its first query, once no other session of this process is open.
    pub fn closed(config: Config) -> Result<Session> {
        let (address, options) = prepare(&config)?;
        Ok(Session::with(config, address, options, SessionLock::acquire()))
    }

    /// Logs in, or Busy if another session of this process is open.
    pub fn try_open(config: Config) -> Result<Session> {
        let (address, options) = prepare(&config)?;
        let lock = SessionLock::try_acquire().ok_or(Error::Busy)?;
        let mut session = Session::with(config, address, options, lock);
        session.login()?;
        Ok(session)
    }

    fn with(config: Config, address: String, options: String, lock: SessionLock) -> Session {
        Session {
            patience: config.waits.len(),
            config,
            address,
            options,
            connection: None,
            outside: false,
            taken: None,
            failing: false,
            stats: Stats::default(),
            _lock: lock,
        }
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn stats(&self) -> &Stats {
        &self.stats
    }

    /// From now on a query that fails is tried again so often at most.
    pub fn be_patient(&mut self, times: usize) {
        self.patience = times;
    }

    /// Whether the last query failed before it was sent: BaoStock was not reached, or did not let this program in.
    pub fn is_outside(&self) -> bool {
        self.outside
    }

    /// A query's rows, every page read, retried as `config` says.
    pub fn query(&mut self, query: &Query) -> Result<Table> {
        self.fetch(query, &mut |_| {}).map(|fetched| fetched.table)
    }

    /// A query's rows and the replies they came in. `on_page` hears the number of rows read so far after each page
    /// with rows (from 0 again when a retry starts over).
    ///
    /// A failure that may pass within seconds is tried again after each of the config's waits, from the first page on:
    /// - after a network or protocol error on a new connection, the old one logged out and closed before the wait;
    /// - after 10001001 (another login took the session) on a new one too, but not a second time within `truce`:
    ///   TakenOver;
    /// - after a server error on the same one: it works, and logins are what BaoStock takes amiss.
    ///
    /// Every other one ends the query (Error::again); after Trouble::Blocked not even a logout is sent.
    pub fn fetch(&mut self, query: &Query, on_page: &mut dyn FnMut(usize)) -> Result<Fetched> {
        query.check()?;
        let mut tries = 0;
        loop {
            let mut frames = Vec::new();
            let result = self.ready().and_then(|()| self.try_query(query, on_page, &mut frames));
            match result {
                Ok(table) => {
                    if std::mem::take(&mut self.failing) {
                        self.config.listener.hear(&Event::Answered);
                    }
                    return Ok(Fetched { table, frames });
                }
                Err(error) => self.failed(&query.label(), error, &mut tries)?,
            }
        }
    }

    /// Takes a failed try down and waits before the next one; the error where there is none.
    fn failed(&mut self, asked: &str, error: Error, tries: &mut usize) -> Result<()> {
        self.stats.errors.push(error.to_string());
        self.part(&error);
        let error = self.unless_taken_again(error);
        let waits = &self.config.waits[..self.patience.min(self.config.waits.len())];
        let again = waits.get(*tries).copied().filter(|_| error.again() == Again::Soon);
        if error.trouble().is_some() {
            self.failing = true;
            self.config.listener.hear(&Event::Failed {
                asked: if self.outside { "login" } else { asked },
                error: &error,
                again,
            });
        }
        let Some(wait) = again else { return Err(error) };
        self.config.pause.wait(wait)?;
        *tries += 1;
        self.stats.retries += 1;
        Ok(())
    }

    /// A session lost again soon after the last time is lost to a program in use.
    fn unless_taken_again(&mut self, error: Error) -> Error {
        if !matches!(error, Error::NotLoggedIn { .. }) {
            return error;
        }
        let before = self.taken.replace(Instant::now());
        match before.is_some_and(|before| before.elapsed() < self.config.truce) {
            true => Error::TakenOver,
            false => error,
        }
    }

    /// What an error leaves of the connection: one that BaoStock answers on stays, one that may be half open is
    /// logged out, and to a server that blocked this computer nothing more is sent.
    fn part(&mut self, error: &Error) {
        match error {
            Error::Server { .. } if error.trouble() != Some(Trouble::Blocked) => {}
            Error::Network {
                kind: NetworkKind::Timeout,
                ..
            }
            | Error::Protocol(_)
            | Error::DayLimit => self.leave(),
            _ => self.connection = None,
        }
    }

    /// One try at a query, without retries, keeping whatever replies came back (for recording BaoStock's answers,
    /// errors included).
    pub fn attempt(&mut self, query: &Query) -> Attempt {
        let mut frames = Vec::new();
        let result = query
            .check()
            .and_then(|()| self.ready())
            .and_then(|()| self.try_query(query, &mut |_| {}, &mut frames));
        if let Err(error) = &result {
            self.part(error);
        }
        Attempt { frames, result }
    }

    /// Logs out and closes the connection.
    pub fn logout(mut self) -> Result<()> {
        self.close()
    }

    /// Logs out, if the connection still answers, and closes it; the next query logs in again.
    pub fn leave(&mut self) {
        if let Some(connection) = &mut self.connection {
            connection.timeout = self.config.timeout.min(LOGOUT_TIMEOUT);
            let _ = self.close();
        }
    }

    fn ready(&mut self) -> Result<()> {
        if self.connection.is_none() {
            self.login()?;
        }
        Ok(())
    }

    fn login(&mut self) -> Result<()> {
        self.connection = None;
        self.outside = true;
        self.may_log_in()?;
        let connection = self.connect(&Arc::default())?;
        self.log_in(connection)
    }

    /// A new connection to the server, which knows no one yet.
    pub(crate) fn connect(&self, making: &Arc<Making>) -> Result<Connection> {
        Connection::make(&self.address, self.config.timeout, &self.config.pause, making)
    }

    /// login.loginout.login on a new connection: `login`, user, password and options joined with \x01.
    pub(crate) fn log_in(&mut self, mut connection: Connection) -> Result<()> {
        let body = ["login", &self.config.user_id, &self.config.password, &self.options].join(&SPLIT.to_string());
        self.sent();
        self.stats.logins += 1;
        self.config.ledger.logged_in();
        let reply = connection.exchange(&encode_request(msg_type::LOGIN_REQUEST, &body))?;
        check_reply("login", &reply)?;
        self.connection = Some(connection);
        self.outside = false;
        if self.stats.logins > 1 {
            self.config.listener.hear(&Event::LoggedInAgain);
        }
        Ok(())
    }

    /// DayLimit once as many requests were sent today as may be.
    fn may_send(&self) -> Result<()> {
        match self.config.ledger.today() < self.config.limits.requests {
            true => Ok(()),
            false => Err(Error::DayLimit),
        }
    }

    /// Waits until the last login is long enough ago; ManyLogins where that takes longer than between two, DayLimit
    /// where nothing more may be sent today.
    pub(crate) fn may_log_in(&self) -> Result<()> {
        self.may_send()?;
        let limits = &self.config.limits;
        let wait = self.config.ledger.until_login(limits);
        if wait > limits.between_logins {
            return Err(Error::ManyLogins { wait });
        }
        match wait.is_zero() {
            true => Ok(()),
            false => self.config.pause.wait(wait),
        }
    }

    fn sent(&mut self) {
        self.stats.requests += 1;
        self.config.ledger.sent();
    }

    /// login.loginout.logout: `logout`, user and the time in Shanghai; then the connection closes.
    fn close(&mut self) -> Result<()> {
        let Some(mut connection) = self.connection.take() else {
            return Ok(());
        };
        let body = ["logout", &self.config.user_id, &shanghai_stamp()].join(&SPLIT.to_string());
        self.sent();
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
            self.may_send()?;
            self.sent();
            let connection = self
                .connection
                .as_mut()
                .ok_or_else(|| Error::network(NetworkKind::Io, "not connected"))?;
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
        self.leave();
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

#[cfg(test)]
mod tests {
    use super::*;

    /// As of a session whose connection broke: the query connects first.
    #[test]
    fn a_refused_server_ends_the_query_at_once() {
        let address = "192.0.2.1:10030"; // of the block kept for documentation
        let config = Config {
            server: Some(address.into()),
            ..Config::default()
        };
        let mut session = Session::closed(config).unwrap();
        let query = Query::trade_dates("2026-12-01", "2026-12-23");
        let refused = Error::Refused {
            address: address.into(),
        };
        assert_eq!(session.query(&query).unwrap_err(), refused);
        assert_eq!(session.stats().errors, [refused.to_string()], "tried again");
    }
}
