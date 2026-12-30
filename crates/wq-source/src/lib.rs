//! The BaoStock TCP client and its recorded responses (P3).
//!
//! The protocol follows the baostock 0.9.4 Python package (see [`protocol`]). The client sends only the queries
//! WeQuant uses ([`Query`]) and hands back their rows as text ([`Table`]); numbers and dates are wq-data's business.
//!
//! - [`Session`]: a login, one per process at a time ([`SessionLock`]), on one connection at a time; reads wait at most
//!   60 seconds, a closed connection fails at once, a failure that may pass is tried again after 5, 15 and 30 seconds,
//!   and 10001001 (the session was taken over) logs in again, once in ten minutes. Whoever opens it can stop it in the
//!   middle of any wait ([`Pause`]).
//! - [`Trouble`]: what is wrong with BaoStock, and whether to ask again. Once it blocked this computer nothing more is
//!   sent.
//! - [`Limits`] and [`Ledger`]: what BaoStock is spared, counted by the computer and the day.
//! - [`check`]: how far the way to BaoStock leads, for a user who wants to know.
//! - [`RawCache`]: every answer kept as received under `raw/baostock/`, so a request is never sent twice.
//! - A program reaches only servers on this computer, the released desktop app BaoStock's too (guard.rs).
//! - `fake` (feature `fake`): a stand-in server for tests, speaking the same wire format with synthetic numbers.

pub mod cache;
pub mod check;
pub mod client;
mod clock;
pub mod config;
pub mod connection;
pub mod error;
#[cfg(feature = "fake")]
pub mod fake;
mod guard;
pub mod ledger;
pub mod protocol;
pub mod query;
pub mod record;
pub mod reply;
pub mod table;

#[cfg(all(feature = "test-clock", feature = "real-server"))]
compile_error!("what is downloaded from BaoStock says when it really was");

pub use cache::{FetchOptions, RawCache, RawEntry};
pub use check::{Part, Step, check};
pub use client::{Attempt, Fetched, Session, SessionLock, Stats};
#[cfg(feature = "test-clock")]
pub use clock::follow;
pub use config::{Config, Event, Limits, Listener, Pause, check_api_key};
pub use connection::Connection;
pub use error::{Again, Error, NetworkKind, Result, Trouble};
#[cfg(feature = "real-server")]
pub use guard::allow_real_server;
pub use guard::reaches_baostock;
pub use ledger::Ledger;
pub use query::Query;
pub use reply::table_from_frames;
pub use table::{Record, Table};
