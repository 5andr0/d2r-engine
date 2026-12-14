//! Background window production with a byte-budgeted LRU of finished windows.
use super::{ComputeUnavailable, ProducedWindow, WindowEngine, WindowOutcome};
use crate::generation::stream_source::WindowKey;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
pub struct ProducerConfig {
    /// Producer threads (each holds up to one window in flight, ~1.4 GB transient:
    /// BMTC1101 packet ~220 MB + compute outputs ~212 MB + roles ~0.9 GB).
    pub workers: usize,
    /// Budget for finished windows kept (role bytes). The most recent window is
    /// always kept, so one window may exceed the budget.
    pub window_budget_bytes: u64,
}
impl Default for ProducerConfig {
    fn default() -> Self {
        Self { workers: 2, window_budget_bytes: 4 << 30 }
    }
}

#[derive(Clone)]
pub enum WindowState {
    /// Not produced (not demanded yet, queued, in flight, or evicted).
    Pending,
    Ready(Arc<ProducedWindow>),
    Outside,
    ComputeUnavailable(Arc<ComputeUnavailable>),
    Failed(String),
}

#[derive(Clone, Debug, Default)]
pub struct ProducerStats {
    pub produced: u64,
    pub outside: u64,
    pub compute_unavailable: u64,
    pub failed: u64,
    pub evicted: u64,
    pub resident_windows: usize,
    pub resident_bytes: u64,
    pub peak_resident_bytes: u64,
    /// Per finished window: (key, wall ms).
    pub window_ms: Vec<(String, f64)>,
}

enum Slot {
    Ready(Arc<ProducedWindow>, u64),
    Outside,
    Unavailable(Arc<ComputeUnavailable>),
    Failed(String),
}

#[derive(Default)]
struct State {
    queue: VecDeque<WindowKey>,
    in_flight: HashSet<WindowKey>,
    done: HashMap<WindowKey, Slot>,
    /// Ready keys, least recently used first.
    lru: VecDeque<WindowKey>,
    /// Non-ready outcomes in insertion order (bounded).
    small: VecDeque<WindowKey>,
    stats: ProducerStats,
    stop: bool,
}

const MAX_SMALL_OUTCOMES: usize = 4096;

/// Background producer over a shared [`WindowEngine`]. `demand` replaces the queue
/// (priority order, nearest first); output per key is deterministic regardless of
/// the worker count or order.
pub struct WindowProducer {
    engine: Arc<WindowEngine>,
    state: Arc<(Mutex<State>, Condvar)>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl State {
    fn touch(&mut self, key: WindowKey) {
        if let Some(i) = self.lru.iter().position(|k| *k == key) {
            self.lru.remove(i);
            self.lru.push_back(key);
        }
    }
    fn insert(&mut self, key: WindowKey, outcome: std::result::Result<WindowOutcome, String>, budget: u64, wall: f64) {
        let slot = match outcome {
            Ok(WindowOutcome::Ready(w)) => {
                let bytes = w.bytes();
                self.stats.produced += 1;
                self.stats.resident_bytes += bytes;
                self.lru.push_back(key);
                Slot::Ready(Arc::new(w), bytes)
            }
            Ok(WindowOutcome::Outside(_)) => {
                self.stats.outside += 1;
                Slot::Outside
            }
            Ok(WindowOutcome::ComputeUnavailable(c)) => {
                self.stats.compute_unavailable += 1;
                Slot::Unavailable(Arc::new(c))
            }
            Err(e) => {
                self.stats.failed += 1;
                Slot::Failed(e)
            }
        };
        if !matches!(slot, Slot::Ready(..)) {
            self.small.push_back(key);
            while self.small.len() > MAX_SMALL_OUTCOMES {
                let old = self.small.pop_front().unwrap();
                self.done.remove(&old);
            }
        }
        self.done.insert(key, slot);
        self.stats.window_ms.push((key.to_string(), wall));
        while self.stats.resident_bytes > budget && self.lru.len() > 1 {
            let old = self.lru.pop_front().unwrap();
            if let Some(Slot::Ready(_, b)) = self.done.remove(&old) {
                self.stats.resident_bytes -= b;
                self.stats.evicted += 1;
            }
        }
        self.stats.resident_windows = self.lru.len();
        self.stats.peak_resident_bytes = self.stats.peak_resident_bytes.max(self.stats.resident_bytes);
    }
    fn state(&self, key: &WindowKey) -> WindowState {
        match self.done.get(key) {
            None => WindowState::Pending,
            Some(Slot::Ready(w, _)) => WindowState::Ready(w.clone()),
            Some(Slot::Outside) => WindowState::Outside,
            Some(Slot::Unavailable(c)) => WindowState::ComputeUnavailable(c.clone()),
            Some(Slot::Failed(e)) => WindowState::Failed(e.clone()),
        }
    }
}

impl WindowProducer {
    pub fn start(engine: Arc<WindowEngine>, cfg: ProducerConfig) -> Self {
        let state = Arc::new((Mutex::new(State::default()), Condvar::new()));
        let threads = (0..cfg.workers.max(1))
            .map(|w| {
                let (state, engine) = (Arc::clone(&state), Arc::clone(&engine));
                std::thread::Builder::new()
                    .name(format!("d2r-endless-window-{w}"))
                    .spawn(move || {
                        loop {
                            let key = {
                                let (m, cv) = &*state;
                                let mut g = m.lock().unwrap_or_else(|p| p.into_inner());
                                loop {
                                    if g.stop {
                                        return;
                                    }
                                    if let Some(k) = g.queue.pop_front() {
                                        if g.done.contains_key(&k) || g.in_flight.contains(&k) {
                                            continue;
                                        }
                                        g.in_flight.insert(k);
                                        break k;
                                    }
                                    g = cv.wait(g).unwrap_or_else(|p| p.into_inner());
                                }
                            };
                            let t = Instant::now();
                            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| engine.produce(key)))
                                .map_err(|_| "window producer panicked".to_string())
                                .and_then(|r| r.map_err(|e| e.to_string()));
                            let wall = t.elapsed().as_secs_f64() * 1e3;
                            let (m, cv) = &*state;
                            let mut g = m.lock().unwrap_or_else(|p| p.into_inner());
                            g.in_flight.remove(&key);
                            g.insert(key, outcome, cfg.window_budget_bytes, wall);
                            cv.notify_all();
                        }
                    })
                    .expect("spawn window producer")
            })
            .collect();
        Self { engine, state, threads }
    }
    pub fn engine(&self) -> &Arc<WindowEngine> {
        &self.engine
    }
    /// Replace the pending demand (priority order, nearest first).
    pub fn demand(&self, keys: Vec<WindowKey>) {
        let (m, cv) = &*self.state;
        let mut g = m.lock().unwrap_or_else(|p| p.into_inner());
        g.queue = keys.into_iter().collect();
        cv.notify_all();
    }
    /// Current state; a ready window becomes most recently used.
    pub fn state(&self, key: WindowKey) -> WindowState {
        let mut g = self.state.0.lock().unwrap_or_else(|p| p.into_inner());
        g.touch(key);
        g.state(&key)
    }
    /// Blocks until `key` leaves `Pending` or the timeout passes.
    pub fn wait(&self, key: WindowKey, timeout: Duration) -> WindowState {
        let end = Instant::now() + timeout;
        let (m, cv) = &*self.state;
        let mut g = m.lock().unwrap_or_else(|p| p.into_inner());
        loop {
            let s = g.state(&key);
            if !matches!(s, WindowState::Pending) {
                g.touch(key);
                return s;
            }
            let now = Instant::now();
            if now >= end {
                return s;
            }
            g = cv.wait_timeout(g, end - now).unwrap_or_else(|p| p.into_inner()).0;
        }
    }
    /// Drops a finished window from the LRU (the caller keeps its own `Arc`).
    pub fn release(&self, key: WindowKey) {
        let mut g = self.state.0.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(Slot::Ready(_, b)) = g.done.get(&key) {
            let b = *b;
            g.done.remove(&key);
            g.lru.retain(|k| *k != key);
            g.stats.resident_bytes -= b;
            g.stats.resident_windows = g.lru.len();
        }
    }
    pub fn stats(&self) -> ProducerStats {
        self.state.0.lock().unwrap_or_else(|p| p.into_inner()).stats.clone()
    }
}

impl Drop for WindowProducer {
    fn drop(&mut self) {
        {
            let (m, cv) = &*self.state;
            m.lock().unwrap_or_else(|p| p.into_inner()).stop = true;
            cv.notify_all();
        }
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}
