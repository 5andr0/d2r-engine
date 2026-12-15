//! Process-wide allocator reclamation hooks shared across engine crates.
//!
//! Persistent worker pools (`warm pool`, `d2r-map-generated`, `viewer-producer`, `perf worker`,
//! `stage worker`, `frame worker`, floor/dropper threads) allocate buffers that are frequently
//! freed on other threads (`srccache-free`, `source payload release`). In thread-local allocators
//! such as `rusty_alloc`, cross-thread frees stay queued until the owning thread calls
//! `collect(true)`. Registering each pool's wake `Condvar` lets bulk release events wake idle
//! workers once to drain their cross-thread free lists and decommit empty spans without any
//! per-frame polling or background timer.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};

static THREAD_COLLECT: OnceLock<fn()> = OnceLock::new();
static FULL_TRIM: OnceLock<fn()> = OnceLock::new();
static COLLECT_EPOCH: AtomicU64 = AtomicU64::new(0);
static IDLE_WAKERS: Mutex<Vec<Weak<Condvar>>> = Mutex::new(Vec::new());

/// Register the host binary's allocator hooks (`thread_collect` runs per-thread forced heap
/// collection; `full_trim` adopts abandoned segments and purges retired arena chunks).
pub fn register_allocator_hooks(thread_collect: fn(), full_trim: fn()) {
    let _ = THREAD_COLLECT.set(thread_collect);
    let _ = FULL_TRIM.set(full_trim);
}

/// Reclaim retired pages and cross-thread frees on the calling thread's allocator heap.
#[inline]
pub fn collect_current_thread() {
    if let Some(&f) = THREAD_COLLECT.get() {
        f();
    }
}

/// Adopt abandoned segments and purge empty arena chunks via the host's trim hook.
#[inline]
pub fn trim_abandoned_and_purge() {
    if let Some(&trim) = FULL_TRIM.get() {
        trim();
    }
}

/// Current worker-collection epoch. Idle worker threads compare their local epoch against this
/// counter on wake and call [`collect_current_thread`] whenever it advances.
#[inline]
pub fn collect_epoch() -> u64 {
    COLLECT_EPOCH.load(Ordering::Acquire)
}

/// Register a persistent worker pool's wake `Condvar` (held weakly so closed pools drop cleanly).
pub fn register_idle_condvar(cv: &Arc<Condvar>) {
    let mut g = IDLE_WAKERS.lock().unwrap_or_else(|e| e.into_inner());
    g.retain(|w| w.strong_count() > 0);
    g.push(Arc::downgrade(cv));
}

/// Advance the collection epoch and wake every registered idle worker pool so each thread can
/// drain its cross-thread free lists and retire empty pages.
pub fn request_worker_collect() -> u64 {
    let epoch = COLLECT_EPOCH.fetch_add(1, Ordering::AcqRel) + 1;
    let live: Vec<Arc<Condvar>> = {
        let mut g = IDLE_WAKERS.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::with_capacity(g.len());
        g.retain(|w| match w.upgrade() {
            Some(cv) => {
                out.push(cv);
                true
            }
            None => false,
        });
        out
    };
    for cv in live {
        cv.notify_all();
    }
    epoch
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_worker_collect_advances_epoch_and_prunes_dead_wakers() {
        let before = collect_epoch();
        let cv = Arc::new(Condvar::new());
        register_idle_condvar(&cv);
        let after = request_worker_collect();
        assert!(after > before);
        assert_eq!(collect_epoch(), after);
        drop(cv);
        let next = request_worker_collect();
        assert!(next > after);
        let g = IDLE_WAKERS.lock().unwrap_or_else(|e| e.into_inner());
        assert!(g.iter().all(|w| w.strong_count() > 0));
    }
}
