//! Evaluated expressions kept in memory, keyed by panel identity and canonical form (wequant/expr/cache.py).

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};

use wq_kernels::ndarray::Array2;
use wq_store::date::iso;
use wq_store::sha256_hex;

use crate::panel::Panel;

/// Python's default size: 4 GiB.
pub const MAX_BYTES: usize = 4 << 30;

/// Results by key; the least recently used leave once max_bytes is exceeded, the newest always stays. Safe to share
/// between threads (a resident server's requests).
pub struct Cache {
    max_bytes: usize,
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    /// Each key's grid and when it was last used.
    grids: HashMap<String, (u64, Arc<Array2<f64>>)>,
    /// Keys by last use, oldest first.
    order: BTreeMap<u64, String>,
    tick: u64,
    nbytes: usize,
    hits: u64,
    misses: u64,
}

impl Default for Cache {
    fn default() -> Cache {
        Cache::new(MAX_BYTES)
    }
}

impl Cache {
    pub fn new(max_bytes: usize) -> Cache {
        Cache {
            max_bytes,
            inner: Mutex::new(Inner::default()),
        }
    }

    /// Bytes of the grids held.
    pub fn nbytes(&self) -> usize {
        self.lock().nbytes
    }

    /// Lookups that found a grid.
    pub fn hits(&self) -> u64 {
        self.lock().hits
    }

    /// Lookups that found none.
    pub fn misses(&self) -> u64 {
        self.lock().misses
    }

    /// The grid under key, now the most recently used, or None; counted as a hit or a miss.
    pub fn get(&self, key: &str) -> Option<Arc<Array2<f64>>> {
        let mut inner = self.lock();
        let tick = inner.next_tick();
        let Some((used, grid)) = inner.grids.get_mut(key) else {
            inner.misses += 1;
            return None;
        };
        let (old, grid) = (std::mem::replace(used, tick), Arc::clone(grid));
        inner.order.remove(&old);
        inner.order.insert(tick, key.to_string());
        inner.hits += 1;
        Some(grid)
    }

    /// Keep grid as the most recently used, then evict the least recently used beyond max_bytes.
    pub fn put(&self, key: &str, grid: Arc<Array2<f64>>) {
        let mut inner = self.lock();
        inner.drop_key(key);
        let tick = inner.next_tick();
        inner.nbytes += grid.len() * size_of::<f64>();
        inner.grids.insert(key.to_string(), (tick, grid));
        inner.order.insert(tick, key.to_string());
        while inner.grids.len() > 1 && inner.nbytes > self.max_bytes {
            // Each grid has one place in the order; a stale place would name a key already gone, forever.
            debug_assert_eq!(inner.order.len(), inner.grids.len(), "the order and the grids disagree");
            let oldest = inner.order.values().next().expect("a grid is held").clone();
            inner.drop_key(&oldest);
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Inner {
    fn next_tick(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    fn drop_key(&mut self, key: &str) {
        if let Some((used, grid)) = self.grids.remove(key) {
            self.order.remove(&used);
            self.nbytes -= grid.len() * size_of::<f64>();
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
