//! Values computed before, kept in memory: a strategy edited in one place needs only that place computed again.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use wq_store::date::iso;
use wq_store::sha256_hex;

use super::market::Cells;
use crate::panel::Panel;

/// Values by key, up to max_bytes: the ones used longest ago go first. Safe to share between threads.
pub struct Cache {
    max_bytes: usize,
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    /// Each key's values and when they were last used.
    values: HashMap<String, (u64, Arc<Cells>)>,
    clock: u64,
    nbytes: usize,
}

impl Cache {
    pub fn new(max_bytes: usize) -> Cache {
        Cache {
            max_bytes,
            held: Mutex::default(),
        }
    }

    pub fn get(&self, key: &str) -> Option<Arc<Cells>> {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        held.clock += 1;
        let now = held.clock;
        let (used, cells) = held.values.get_mut(key)?;
        *used = now;
        Some(Arc::clone(cells))
    }

    /// Keeps cells, unless they alone are more than the cache holds.
    pub fn put(&self, key: &str, cells: Arc<Cells>) {
        let bytes = cells.nbytes();
        if bytes > self.max_bytes {
            return;
        }
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        held.clock += 1;
        let now = held.clock;
        held.nbytes += bytes;
        if let Some((_, before)) = held.values.insert(key.to_string(), (now, cells)) {
            held.nbytes -= before.nbytes();
        }
        while held.nbytes > self.max_bytes {
            let oldest = held.values.iter().min_by_key(|(_, (used, _))| *used);
            let oldest = oldest.expect("bytes are held").0.clone();
            let (_, gone) = held.values.remove(&oldest).expect("just found");
            held.nbytes -= gone.nbytes();
        }
    }
}

/// What an expression's values depend on besides the expression: the data (Panel::key), first and last day, codes,
/// and the trading day after the panel's last (it can end the last week or month, S4.8).
pub fn panel_key(panel: &Panel) -> String {
    let codes = sha256_hex(panel.codes().join("\n").as_bytes());
    let day = |day: Option<&i32>| day.map_or_else(String::new, |&day| iso(day));
    let (first, last) = (day(panel.dates().first()), day(panel.dates().last()));
    let after = panel.after().map_or_else(String::new, |day| format!("-a{}", iso(day)));
    format!("{}-{first}-{last}-{codes}{after}", panel.key())
}

#[cfg(test)]
mod tests {
    use super::*;
    use wq_kernels::ndarray::Array2;

    /// 100 bytes hold three values of 32: a fourth takes the place of the one used longest ago.
    #[test]
    fn a_full_cache_drops_what_was_used_longest_ago() {
        let cells = |value: f64| Arc::new(Cells::Numbers(Array2::from_elem((1, 4), value)));
        let cache = Cache::new(100);
        for (key, value) in [("a", 1.0), ("b", 2.0), ("c", 3.0)] {
            cache.put(key, cells(value));
        }
        assert_eq!(cache.get("a"), Some(cells(1.0)));
        cache.put("d", cells(4.0));
        let held = ["a", "b", "c", "d"].map(|key| cache.get(key).is_some());
        assert_eq!(held, [true, false, true, true]);
        cache.put("large", Arc::new(Cells::Numbers(Array2::zeros((1, 13)))));
        assert!(cache.get("large").is_none() && cache.get("a").is_some());
    }
}
