//! What this computer sent BaoStock today and when it logged in last, kept in a file so that a program started anew
//! goes on counting: BaoStock counts by address, whichever data folder the answers are for.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::clock::shanghai_day;
use crate::config::Limits;

/// The logins remembered: as many as any limit asks about.
const REMEMBERED: usize = 32;

/// Counts the requests of one computer. Its clones count together.
#[derive(Clone, Debug, Default)]
pub struct Ledger {
    path: Option<PathBuf>,
    count: Arc<Mutex<Count>>,
    asked: Arc<AtomicU64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Count {
    /// The day in Beijing, 2026-12-30.
    day: String,
    requests: u64,
    /// When each of the last logins was, in milliseconds since 1970, the last one last.
    logins: Vec<u64>,
}

impl Ledger {
    /// The ledger in a file, which need not be there yet. One that does not read counts as empty, and one that cannot
    /// be written goes on for as long as the program does.
    pub fn at(path: impl Into<PathBuf>) -> Ledger {
        let path = path.into();
        let count = Count::read(&path).unwrap_or_default();
        Ledger {
            path: Some(path),
            count: Arc::new(Mutex::new(count)),
            asked: Arc::default(),
        }
    }

    /// The requests sent today, by Beijing's day.
    pub fn today(&self) -> u64 {
        self.now().requests
    }

    /// The requests this one and its clones have counted, on whatever day.
    pub fn asked(&self) -> u64 {
        self.asked.load(Ordering::Relaxed)
    }

    /// One request more is sent.
    pub(crate) fn sent(&self) {
        self.asked.fetch_add(1, Ordering::Relaxed);
        let mut count = self.now();
        count.requests += 1;
        self.write(&count);
    }

    pub(crate) fn logged_in(&self) {
        let mut count = self.now();
        count.logins.push(millis());
        let older = count.logins.len().saturating_sub(REMEMBERED);
        count.logins.drain(..older);
        self.write(&count);
    }

    /// How long until the limits allow another login.
    pub(crate) fn until_login(&self, limits: &Limits) -> Duration {
        self.now().until_login(limits, millis())
    }

    /// The count of today, which begins at none.
    fn now(&self) -> MutexGuard<'_, Count> {
        let mut count = self.count.lock().unwrap_or_else(PoisonError::into_inner);
        let day = shanghai_day();
        if count.day != day {
            (count.day, count.requests) = (day, 0);
        }
        count
    }

    fn write(&self, count: &Count) {
        if let Some(path) = &self.path {
            let _ = count.write(path); // the count in memory goes on
        }
    }
}

impl Count {
    fn until_login(&self, limits: &Limits, now: u64) -> Duration {
        let since = |login: &u64| Duration::from_millis(now.saturating_sub(*login));
        let is_past = |login: &&u64| **login <= now; // a clock set back leaves some ahead of it
        let left = |of: Duration, login: Option<&u64>| login.map_or(Duration::ZERO, |at| of.saturating_sub(since(at)));
        let mut last = self.logins.iter().rev().filter(is_past);
        let (most, within) = limits.logins;
        let gap = left(limits.between_logins, last.clone().next());
        gap.max(left(within, last.nth(most.saturating_sub(1))))
    }

    fn read(path: &Path) -> Option<Count> {
        let found: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        let logins = found.get("logins")?.as_array()?;
        Some(Count {
            day: found.get("day")?.as_str()?.into(),
            requests: found.get("requests")?.as_u64()?,
            logins: logins.iter().filter_map(Value::as_u64).collect(),
        })
    }

    /// Whole or not at all; a computer that loses its power loses the last few.
    fn write(&self, path: &Path) -> std::io::Result<()> {
        let text = json!({"day": self.day, "requests": self.requests, "logins": self.logins}).to_string();
        let new = path.with_extension("new");
        fs::write(&new, text)?;
        fs::rename(&new, path)
    }
}

/// Now, by the computer's own clock: a test's clock may stand still, and BaoStock's does not.
fn millis() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    now.as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_started_anew_goes_on_with_the_count_of_the_day() {
        let path = std::env::temp_dir().join(format!("wq-ledger-{}.json", std::process::id()));
        let ledger = Ledger::at(&path);
        (0..3).for_each(|_| ledger.sent());
        assert_eq!((ledger.today(), Ledger::at(&path).today()), (3, 3));
        assert_eq!((ledger.clone().asked(), Ledger::at(&path).asked()), (3, 0));
        let mut yesterday = Count::read(&path).unwrap();
        yesterday.day = "2000-01-01".into();
        yesterday.write(&path).unwrap();
        assert_eq!(Ledger::at(&path).today(), 0);
        fs::write(&path, "{").unwrap();
        assert_eq!(Ledger::at(&path).today(), 0, "a file that does not read");
        fs::remove_file(&path).unwrap();
    }

    /// Logins at 100, 104 and 109 seconds; at most three within a minute, and five seconds between two.
    #[test]
    fn a_login_waits_for_the_last_one_and_for_the_first_of_too_many() {
        let count = Count {
            logins: vec![100_000, 104_000, 109_000],
            ..Count::default()
        };
        let limits = |most| Limits {
            requests: 0,
            between_logins: Duration::from_secs(5),
            logins: (most, Duration::from_secs(60)),
        };
        let wait = |most, at: u64| count.until_login(&limits(most), at * 1000).as_secs();
        assert_eq!([wait(9, 109), wait(9, 111), wait(9, 114)], [5, 3, 0]);
        assert_eq!([wait(3, 120), wait(3, 160)], [40, 0]);
        assert_eq!(wait(3, 103), 2, "a clock set back: of one login only");
    }
}
