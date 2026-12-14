//! Single-flight LRU cache: one build per key at a time, bounded entry count.
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Mutex, OnceLock};

type Cell<V> = Arc<OnceLock<Result<Arc<V>, String>>>;

struct State<K, V> {
    map: HashMap<K, (Cell<V>, u64)>,
    tick: u64,
    evicted: u64,
}

/// Values are built at most once per resident key; concurrent callers of the same
/// key block on the first builder (`OnceLock`). Failures are cached like values
/// (every build is deterministic). Evicted cells stay valid for their holders.
pub(crate) struct SingleFlight<K, V> {
    cap: usize,
    state: Mutex<State<K, V>>,
}

impl<K: Copy + Eq + Hash, V> SingleFlight<K, V> {
    pub(crate) fn new(cap: usize) -> Self {
        Self { cap: cap.max(1), state: Mutex::new(State { map: HashMap::new(), tick: 0, evicted: 0 }) }
    }

    pub(crate) fn get_or_build(&self, key: K, build: impl FnOnce() -> Result<V, String>) -> Result<Arc<V>, String> {
        let cell = {
            let mut g = self.state.lock().unwrap_or_else(|p| p.into_inner());
            g.tick += 1;
            let tick = g.tick;
            let cell = {
                let e = g.map.entry(key).or_insert_with(|| (Arc::new(OnceLock::new()), tick));
                e.1 = tick;
                e.0.clone()
            };
            while g.map.len() > self.cap {
                let Some(old) = g.map.iter().filter(|(k, _)| **k != key).min_by_key(|(_, v)| v.1).map(|(k, _)| *k) else {
                    break;
                };
                g.map.remove(&old);
                g.evicted += 1;
            }
            cell
        };
        cell.get_or_init(|| build().map(Arc::new)).clone()
    }

    /// gate1177: the value of `key` when it is resident and built (no build, no wait, no LRU touch).
    pub(crate) fn get_built(&self, key: K) -> Option<Arc<V>> {
        let cell = self.state.lock().unwrap_or_else(|p| p.into_inner()).map.get(&key).map(|e| e.0.clone())?;
        cell.get().and_then(|r| r.as_ref().ok().cloned())
    }

    /// Resident keys (built or building).
    pub(crate) fn resident(&self) -> Vec<K> {
        self.state.lock().unwrap_or_else(|p| p.into_inner()).map.keys().copied().collect()
    }

    pub(crate) fn evicted(&self) -> u64 {
        self.state.lock().unwrap_or_else(|p| p.into_inner()).evicted
    }
}
