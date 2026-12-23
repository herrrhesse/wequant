//! Which servers a program may connect to: only one on this computer, unless it is the desktop app a person builds to
//! be used. BaoStock allows one session at a time, so a test or a development build that logged in would end the
//! user's own.
//!
//! BaoStock's servers are within reach where both hold: the program was built with the feature `real-server` (only
//! tools/desktop/ci.py names it, for a release or for a build asked for by hand), and it took the permit
//! ([`allow_real_server`]), which only the desktop shell's run() does. So a test cannot reach them even when built with
//! every feature, nor can a process it starts. No environment variable, setting or argument stands in for either.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::{Error, Result};
use crate::protocol::{PORT, PUBLIC_HOST, VIP_HOST};

/// Set by allow_real_server alone, which exists only with the feature.
static PERMIT: AtomicBool = AtomicBool::new(false);

/// From now on this process may connect to BaoStock's servers. For the desktop shell's run() alone (clippy.toml).
#[cfg(feature = "real-server")]
pub fn allow_real_server() {
    PERMIT.store(true, Ordering::Relaxed);
}

/// Whether this process may connect to BaoStock's servers; it connects to none to find out.
pub fn reaches_baostock() -> bool {
    check(&format!("{PUBLIC_HOST}:{PORT}")).is_ok()
}

/// Error::Refused for an address (`host:port`) this process may not connect to. It looks no name up.
pub(crate) fn check(address: &str) -> Result<()> {
    allowed(address, PERMIT.load(Ordering::Relaxed))
}

/// An address on this computer is written as a number (127.0.0.1, ::1): what a name like localhost stands for is known
/// only once it is looked up.
fn allowed(address: &str, real_server: bool) -> Result<()> {
    let here = address.parse::<SocketAddr>().is_ok_and(|a| a.ip().is_loopback());
    let baostock = || [PUBLIC_HOST, VIP_HOST].map(|host| format!("{host}:{PORT}"));
    match here || (real_server && baostock().iter().any(|server| server == address)) {
        true => Ok(()),
        false => Err(Error::Refused {
            address: address.to_string(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAOSTOCK: [&str; 2] = ["public-api.baostock.com:10030", "vip-api.baostock.com:10030"];

    #[test]
    fn a_program_reaches_this_computer_and_only_with_the_permit_baostock() {
        for address in ["127.0.0.1:10030", "127.8.8.8:1", "[::1]:10030"] {
            assert_eq!(allowed(address, false), Ok(()), "{address}");
        }
        for address in BAOSTOCK {
            assert!(allowed(address, false).is_err(), "{address}");
            assert_eq!(allowed(address, true), Ok(()), "{address}");
        }
    }

    #[test]
    fn the_permit_is_for_baostocks_two_servers_at_their_port() {
        for address in [
            "public-api.baostock.com:80",
            "public-api.baostock.com",
            "www.baostock.com:10030",
            "public-api.baostock.com.example.org:10030",
            "192.0.2.1:10030",
        ] {
            assert!(allowed(address, true).is_err(), "{address}");
        }
    }

    /// No other test of this binary connects anywhere, so the permit it takes for a moment opens nothing.
    #[cfg(feature = "real-server")]
    #[test]
    fn a_build_that_could_reach_baostock_does_so_only_once_it_took_the_permit() {
        assert!(BAOSTOCK.iter().all(|address| check(address).is_err()) && !reaches_baostock());
        #[allow(clippy::disallowed_methods)]
        allow_real_server();
        let taken = (BAOSTOCK.map(check), reaches_baostock());
        PERMIT.store(false, Ordering::Relaxed);
        assert_eq!(taken, ([Ok(()), Ok(())], true));
    }
}
