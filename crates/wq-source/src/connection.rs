//! One TCP connection to a BaoStock server, and never a second one beside it.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::config::Pause;
use crate::error::{Error, NetworkKind, Result};
use crate::guard;
use crate::protocol::is_complete;

/// A reply larger than this is not BaoStock's (a whole-market day is a few hundred kilobytes compressed).
const MAX_REPLY: usize = 1 << 30;
/// The longest a connection may take to come about.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// Held by the thread that connects: one that was given up is over before the next begins, so that BaoStock, which
/// blocks an address for two connections at once, never sees the second.
static CONNECTING: Mutex<()> = Mutex::new(());

/// How far a connection being made is, and whether it is still wanted.
#[derive(Debug, Default)]
pub(crate) struct Making {
    looked_up: OnceLock<Duration>,
    given_up: AtomicBool,
}

impl Making {
    /// How long the name lookup took; None where the connecting got no further.
    pub fn looked_up(&self) -> Option<Duration> {
        self.looked_up.get().copied()
    }
}

/// One TCP connection to a BaoStock server: requests out, replies in.
#[derive(Debug)]
pub struct Connection {
    /// Does not block: whoever waits for it can stop.
    stream: TcpStream,
    pub(crate) timeout: Duration,
    pause: Pause,
}

impl Connection {
    /// Connects to `address` (`host:port`), every read and write limited to `timeout`, the connecting to 15 seconds of
    /// it. Error::Refused, before anything is sent or looked up, for a server this program may not connect to
    /// (guard.rs).
    pub fn open(address: &str, timeout: Duration, pause: &Pause) -> Result<Connection> {
        Connection::make(address, timeout, pause, &Arc::default())
    }

    /// As [`Self::open`], making says afterwards how far it got.
    pub(crate) fn make(address: &str, timeout: Duration, pause: &Pause, making: &Arc<Making>) -> Result<Connection> {
        guard::check(address)?;
        let limit = timeout.min(CONNECT_TIMEOUT);
        let (sender, found) = mpsc::channel();
        // nothing ends a name lookup or a connect halfway: they have a thread, which closes what no one waits for
        thread::spawn({
            let (making, address) = (Arc::clone(making), address.to_string());
            move || {
                let _alone = CONNECTING.lock().unwrap_or_else(PoisonError::into_inner);
                let _ = sender.send(connect(&address, limit, &making));
            }
        });
        let made = pause.until(limit + CONNECT_TIMEOUT, || match found.try_recv() {
            Ok(stream) => stream.map(Some),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(Error::network(NetworkKind::Connect, "the connecting stopped")),
        });
        if made.is_err() {
            making.given_up.store(true, Ordering::SeqCst);
        }
        let stream = made.map_err(|error| match error {
            Error::Network {
                kind: NetworkKind::Timeout,
                detail,
            } => {
                let kind = match making.looked_up() {
                    Some(_) => NetworkKind::Connect,
                    None => NetworkKind::Offline,
                };
                Error::network(kind, format!("{address}: {detail}"))
            }
            error => error,
        })?;
        let pause = pause.clone();
        Ok(Connection { stream, timeout, pause })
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

/// A connection to an address, unless it is no longer wanted by then.
#[allow(clippy::disallowed_methods)] // the one place that connects, behind the guard
fn connect(address: &str, timeout: Duration, making: &Making) -> Result<TcpStream> {
    guard::check(address)?;
    let wanted = || match making.given_up.load(Ordering::SeqCst) {
        true => Err(Error::Stopped),
        false => Ok(()),
    };
    wanted()?;
    let began = Instant::now();
    let targets = address
        .to_socket_addrs()
        .map_err(|e| Error::network(NetworkKind::Offline, format!("{address}: {e}")))?;
    let _ = making.looked_up.set(began.elapsed());
    let mut last = Error::network(NetworkKind::Offline, format!("{address}: no address"));
    for target in targets {
        wanted()?;
        match TcpStream::connect_timeout(&target, timeout) {
            Ok(stream) => {
                let setup = stream.set_nonblocking(true).and_then(|()| stream.set_nodelay(true));
                setup.map_err(|e| Error::network(NetworkKind::Connect, e.to_string()))?;
                return Ok(stream);
            }
            Err(e) => last = Error::network(why_not(e.kind()), format!("{address}: {e}")),
        }
    }
    Err(last)
}

/// This computer is without a network, or the server takes no connection.
fn why_not(kind: ErrorKind) -> NetworkKind {
    match kind {
        ErrorKind::NetworkUnreachable | ErrorKind::NetworkDown => NetworkKind::Offline,
        _ => NetworkKind::Connect,
    }
}

#[cfg(all(test, feature = "fake"))]
mod tests {
    use super::*;
    use crate::fake::FakeServer;

    #[test]
    fn a_connection_given_up_does_not_come_about_afterwards() {
        let server = FakeServer::start();
        let making = Making::default();
        making.given_up.store(true, Ordering::SeqCst);
        let made = connect(&server.address(), Duration::from_secs(2), &making);
        assert_eq!(made.map(|_| ()), Err(Error::Stopped));
        assert_eq!(server.connections(), 0);
    }
}
