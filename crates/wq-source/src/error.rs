//! What can go wrong talking to BaoStock, sorted so callers can tell the network from the protocol, the server's error
//! codes and a lost login.

use std::fmt;
use std::io::{self, ErrorKind};
use std::path::PathBuf;

use crate::protocol::NOT_LOGGED_IN;

/// BaoStock's error code for a client version it no longer serves (10001004, 客户端版本号过期).
pub const VERSION_EXPIRED: &str = "10001004";

pub type Result<T> = std::result::Result<T, Error>;

/// Why a network exchange failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkKind {
    /// The server could not be reached (name lookup or TCP connect).
    Connect,
    /// A read or write waited longer than the configured timeout (60 seconds by default).
    Timeout,
    /// The server closed the connection before its reply was complete.
    Disconnected,
    /// Any other socket error.
    Io,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The connection failed: see `kind`. Retried after a reconnect and a new login.
    Network { kind: NetworkKind, detail: String },
    /// This program may not connect to the server at `address`: a test or a development build, which never talk to
    /// BaoStock (guard.rs). Nothing was sent; trying again changes nothing.
    Refused { address: String },
    /// A reply that does not follow BaoStock's format (bad header, zlib stream, UTF-8, JSON or field count).
    /// Retried after a reconnect, since the stream may be out of step.
    Protocol(String),
    /// The server answered `method` with an error code other than 0 and other than 10001001. Retried, unless it says
    /// that this client is outdated.
    Server {
        method: String,
        code: String,
        message: String,
    },
    /// The server answered 10001001 (用户未登陆): another login took the session over. Retried after a new login.
    NotLoggedIn { method: String, message: String },
    /// Another login took the session over again soon after this one logged in anew: another program uses BaoStock.
    TakenOver,
    /// The caller wants the session to stop (client::Pause).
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

    /// The server refused this client's version (10001004): BaoStock changed its protocol and wq-source needs an
    /// update.
    pub fn is_version_expired(&self) -> bool {
        self.code() == Some(VERSION_EXPIRED)
    }

    /// The same request may be answered another time.
    pub fn may_pass(&self) -> bool {
        match self {
            Error::Network { .. } | Error::Protocol(_) | Error::NotLoggedIn { .. } => true,
            Error::Server { .. } => !self.is_version_expired(),
            Error::Refused { .. }
            | Error::TakenOver
            | Error::Stopped
            | Error::InvalidRequest(_)
            | Error::InvalidApiKey(_)
            | Error::Busy
            | Error::Cache { .. } => false,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Network { kind, detail } => {
                let what = match kind {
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
            Error::Stopped => write!(f, "the session was stopped"),
            Error::InvalidRequest(detail) => write!(f, "invalid BaoStock request: {detail}"),
            Error::InvalidApiKey(detail) => write!(f, "invalid BaoStock API key: {detail}"),
            Error::Busy => write!(f, "another BaoStock session is open in this process"),
            Error::Cache { path, detail, .. } => write!(f, "raw response file {}: {detail}", path.display()),
        }
    }
}

impl std::error::Error for Error {}
