//! What can go wrong talking to BaoStock, sorted so callers can tell the network from the protocol, the server's error
//! codes and a lost login.

use std::fmt;
use std::io::{self, ErrorKind};
use std::path::PathBuf;
use std::time::Duration;

use crate::protocol::NOT_LOGGED_IN;

pub type Result<T> = std::result::Result<T, Error>;

/// Why a network exchange failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkKind {
    /// The server's name was not found, or there is no way out of this computer: most likely it is not online.
    Offline,
    /// The server took no connection.
    Connect,
    /// A read or write waited longer than the configured timeout (60 seconds by default).
    Timeout,
    /// The server closed the connection before its reply was complete.
    Disconnected,
    /// Any other socket error.
    Io,
}

/// What is wrong with BaoStock, as far as it makes a difference to whoever waits for its answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    NoNetwork,
    NoConnection,
    /// It took the connection and gave no answer, or half of one.
    NoAnswer,
    /// An answer that does not read, or a request that did not arrive as it was sent.
    Garbled,
    ServerError,
    /// This computer's address is on its blacklist.
    Blocked,
    /// It has as many logins as it takes.
    LoginFull,
    LoginRefused,
    /// It no longer serves this version of the client.
    Outdated,
    TakenOver,
    ManyLogins,
    DayLimit,
    /// It does not take the request, whoever sends it.
    BadRequest,
}

/// When a request that failed may be sent again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Again {
    /// After some seconds: it may well pass.
    Soon,
    /// After minutes.
    Later,
    /// Not by itself: it would change nothing, or make it worse.
    Never,
}

impl Trouble {
    /// What an error code of BaoStock's stands for (its page of error codes, 2026-12-30).
    fn of_code(code: &str) -> Trouble {
        match code {
            "10001011" => Trouble::Blocked,
            "10001005" => Trouble::LoginFull,
            "10001004" => Trouble::Outdated,
            "10001002" | "10001003" | "10001006" | "10001007" | "10001008" | "10001009" | "10001012" => {
                Trouble::LoginRefused
            }
            "10004019" | "10004020" => Trouble::Garbled, // the message's own form, not what it asks for
            code if code.starts_with("10004") => Trouble::BadRequest,
            _ => Trouble::ServerError,
        }
    }

    fn again(self) -> Again {
        match self {
            Trouble::NoNetwork
            | Trouble::NoConnection
            | Trouble::NoAnswer
            | Trouble::Garbled
            | Trouble::ServerError => Again::Soon,
            Trouble::LoginFull | Trouble::ManyLogins => Again::Later,
            Trouble::Blocked
            | Trouble::LoginRefused
            | Trouble::Outdated
            | Trouble::TakenOver
            | Trouble::DayLimit
            | Trouble::BadRequest => Again::Never,
        }
    }

    /// Its name in the App's answers and in the log.
    pub fn name(self) -> &'static str {
        match self {
            Trouble::NoNetwork => "no_network",
            Trouble::NoConnection => "no_connection",
            Trouble::NoAnswer => "no_answer",
            Trouble::Garbled => "garbled",
            Trouble::ServerError => "server_error",
            Trouble::Blocked => "blocked",
            Trouble::LoginFull => "login_full",
            Trouble::LoginRefused => "login_refused",
            Trouble::Outdated => "outdated",
            Trouble::TakenOver => "taken_over",
            Trouble::ManyLogins => "many_logins",
            Trouble::DayLimit => "day_limit",
            Trouble::BadRequest => "bad_request",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The connection failed: see `kind`.
    Network { kind: NetworkKind, detail: String },
    /// This program may not connect to the server at `address`: a test or a development build, which never talk to
    /// BaoStock (guard.rs). Nothing was sent; trying again changes nothing.
    Refused { address: String },
    /// A reply that does not follow BaoStock's format (bad header, zlib stream, UTF-8, JSON or field count): the
    /// stream may be out of step.
    Protocol(String),
    /// The server answered `method` with an error code other than 0 and other than 10001001.
    Server {
        method: String,
        code: String,
        message: String,
    },
    /// The server answered 10001001 (用户未登陆): another login took the session over.
    NotLoggedIn { method: String, message: String },
    /// Another login took the session over again soon after this one logged in anew: another program uses BaoStock.
    TakenOver,
    /// As many requests as may be sent a day were sent today (config::Limits); this one was not.
    DayLimit,
    /// There were as many logins as may be within some time (config::Limits): the next may come after so long.
    ManyLogins { wait: Duration },
    /// The caller wants the session to stop (config::Pause).
    Stopped,
    /// The request itself is malformed (a code, date or parameter the client refuses to send).
    InvalidRequest(String),
    /// The configured API key is not a well-formed BaoStock key (bs- prefix, 33 characters, Base62, checksum).
    InvalidApiKey(String),
    /// Another BaoStock session is open in this process; BaoStock allows one at a time.
    Busy,
    /// A raw response file could not be read or written; kind where the system says why (a full disk).
    Cache {
        path: PathBuf,
        detail: String,
        kind: Option<ErrorKind>,
    },
}

impl Error {
    pub(crate) fn network(kind: NetworkKind, detail: impl Into<String>) -> Error {
        Error::Network {
            kind,
            detail: detail.into(),
        }
    }

    pub(crate) fn protocol(detail: impl Into<String>) -> Error {
        Error::Protocol(detail.into())
    }

    pub(crate) fn cache(path: impl Into<PathBuf>, detail: impl fmt::Display) -> Error {
        Error::Cache {
            path: path.into(),
            detail: detail.to_string(),
            kind: None,
        }
    }

    pub(crate) fn file(path: impl Into<PathBuf>, error: &io::Error) -> Error {
        Error::Cache {
            path: path.into(),
            detail: error.to_string(),
            kind: Some(error.kind()),
        }
    }

    /// The error a reply's code stands for: NotLoggedIn for 10001001, Server otherwise.
    pub(crate) fn from_code(method: &str, code: &str, message: &str) -> Error {
        if code == NOT_LOGGED_IN {
            Error::NotLoggedIn {
                method: method.to_string(),
                message: message.to_string(),
            }
        } else {
            Error::Server {
                method: method.to_string(),
                code: code.to_string(),
                message: message.to_string(),
            }
        }
    }

    /// The server's error code, for Server and NotLoggedIn.
    pub fn code(&self) -> Option<&str> {
        match self {
            Error::Server { code, .. } => Some(code),
            Error::NotLoggedIn { .. } => Some(NOT_LOGGED_IN),
            _ => None,
        }
    }

    /// What is wrong with BaoStock; None where it is something else.
    pub fn trouble(&self) -> Option<Trouble> {
        Some(match self {
            Error::Network { kind, .. } => match kind {
                NetworkKind::Offline => Trouble::NoNetwork,
                NetworkKind::Connect => Trouble::NoConnection,
                NetworkKind::Timeout | NetworkKind::Disconnected | NetworkKind::Io => Trouble::NoAnswer,
            },
            Error::Protocol(_) => Trouble::Garbled,
            Error::Server { code, .. } => Trouble::of_code(code),
            Error::NotLoggedIn { .. } | Error::TakenOver => Trouble::TakenOver,
            Error::DayLimit => Trouble::DayLimit,
            Error::ManyLogins { .. } => Trouble::ManyLogins,
            Error::Refused { .. }
            | Error::Stopped
            | Error::InvalidRequest(_)
            | Error::InvalidApiKey(_)
            | Error::Busy
            | Error::Cache { .. } => return None,
        })
    }

    /// When the same request may be sent again. A session taken over once is one to log in to again.
    pub fn again(&self) -> Again {
        match (self, self.trouble()) {
            (Error::NotLoggedIn { .. }, _) => Again::Soon,
            (_, Some(trouble)) => trouble.again(),
            (_, None) => Again::Never,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Network { kind, detail } => {
                let what = match kind {
                    NetworkKind::Offline => "cannot find BaoStock's server",
                    NetworkKind::Connect => "cannot connect to BaoStock",
                    NetworkKind::Timeout => "BaoStock did not answer in time",
                    NetworkKind::Disconnected => "BaoStock closed the connection",
                    NetworkKind::Io => "network error",
                };
                write!(f, "{what}: {detail}")
            }
            Error::Refused { address } => write!(f, "this build does not connect to {address}, only to this computer"),
            Error::Protocol(detail) => write!(f, "malformed BaoStock reply: {detail}"),
            // As the Python adapter's BaoStockError: "{method}: {code} {message}".
            Error::Server { method, code, message } => write!(f, "{method}: {code} {message}"),
            Error::NotLoggedIn { method, message } => write!(f, "{method}: {NOT_LOGGED_IN} {message}"),
            Error::TakenOver => write!(f, "another program logs in to BaoStock again and again"),
            Error::DayLimit => write!(f, "as many requests as BaoStock takes a day were sent today"),
            Error::ManyLogins { wait } => write!(f, "too many logins, the next may come in {} s", wait.as_secs()),
            Error::Stopped => write!(f, "the session was stopped"),
            Error::InvalidRequest(detail) => write!(f, "invalid BaoStock request: {detail}"),
            Error::InvalidApiKey(detail) => write!(f, "invalid BaoStock API key: {detail}"),
            Error::Busy => write!(f, "another BaoStock session is open in this process"),
            Error::Cache { path, detail, .. } => write!(f, "raw response file {}: {detail}", path.display()),
        }
    }
}

impl std::error::Error for Error {}
