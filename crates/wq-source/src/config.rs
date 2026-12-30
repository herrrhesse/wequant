//! How to reach BaoStock, how patient to be with it, and what it is spared.

use std::fmt;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crate::error::{Error, NetworkKind, Result};
use crate::ledger::Ledger;
use crate::protocol::{PORT, PUBLIC_HOST, VIP_HOST};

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
    /// The waits before a query that failed is tried again, the first one first: as many tries more.
    pub waits: Vec<Duration>,
    /// Another login that takes the session over twice within this time is of a program in use: the query ends
    /// (TakenOver), since to log in once more would only end that program's session again.
    pub truce: Duration,
    /// What BaoStock is spared.
    pub limits: Limits,
    /// What it was sent today, to be compared with the limits.
    pub ledger: Ledger,
    /// How the session waits, for a reply, a connection or the next try.
    pub pause: Pause,
    /// Who hears what went wrong.
    pub listener: Listener,
}

/// What a program must not do to BaoStock. It blocks an address for more than 50,000 requests a day, and says nothing
/// more to one that logs in again and again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The most requests a day (Beijing's), logins and pages included. What is left up to BaoStock's own number is for
    /// the logouts, and for other computers at the same address.
    pub requests: u64,
    /// The least time between two logins.
    pub between_logins: Duration,
    /// The most logins within some time.
    pub logins: (usize, Duration),
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            requests: 45_000,
            between_logins: Duration::from_secs(5),
            logins: (10, Duration::from_secs(600)),
        }
    }
}

impl Limits {
    /// None at all, for a stand-in on this computer.
    pub fn none() -> Limits {
        Limits {
            requests: u64::MAX,
            between_logins: Duration::ZERO,
            logins: (usize::MAX, Duration::ZERO),
        }
    }
}

/// Something that happened between a program and BaoStock, for its log.
#[derive(Debug)]
pub enum Event<'a> {
    /// What was asked (a query, or the login) failed, and is asked again after a wait, if there is one.
    Failed {
        asked: &'a str,
        error: &'a Error,
        again: Option<Duration>,
    },
    /// Logged in once more after a failure.
    LoggedInAgain,
    /// Something asked was answered, after failures.
    Answered,
}

/// Hears each [`Event`].
#[derive(Clone)]
pub struct Listener(Arc<dyn Fn(&Event<'_>) + Send + Sync>);

impl Listener {
    pub fn new(hear: impl Fn(&Event<'_>) + Send + Sync + 'static) -> Listener {
        Listener(Arc::new(hear))
    }

    pub(crate) fn hear(&self, event: &Event<'_>) {
        (self.0)(event);
    }
}

impl Default for Listener {
    fn default() -> Listener {
        Listener::new(|_| {})
    }
}

/// Waits for some time, or no longer than until the caller wants the session to stop: whether it goes on.
#[derive(Clone)]
pub struct Pause(Arc<dyn Fn(Duration) -> bool + Send + Sync>);

impl Pause {
    pub fn new(wait: impl Fn(Duration) -> bool + Send + Sync + 'static) -> Pause {
        Pause(Arc::new(wait))
    }

    pub(crate) fn wait(&self, time: Duration) -> Result<()> {
        if (self.0)(time) { Ok(()) } else { Err(Error::Stopped) }
    }

    /// What `once` gives, asked again until it is there, less and less often: Stopped, or a Timeout after `timeout`.
    pub(crate) fn until<T>(&self, timeout: Duration, mut once: impl FnMut() -> Result<Option<T>>) -> Result<T> {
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
            waits: [5, 15, 30].map(Duration::from_secs).to_vec(),
            truce: Duration::from_secs(600),
            limits: Limits::default(),
            ledger: Ledger::default(),
            pause: Pause::default(),
            listener: Listener::default(),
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
            .field("waits", &self.waits)
            .field("truce", &self.truce)
            .field("limits", &self.limits)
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
    pub(crate) fn login_options(&self) -> Result<String> {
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
