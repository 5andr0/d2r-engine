//! 900e: queue submission log (traversal diagnostics, cheap enough to keep on).
//!
//! Every tagged `queue.submit` records its CPU submit time, the staging bytes it
//! carries and (via `on_submitted_work_done`) when its completion callback ran.
//! Submissions execute in order on the one queue, so the completion-time
//! difference between consecutive submissions bounds each one's GPU time: a
//! background submission that keeps the queue busy for many milliseconds (the
//! frame after it then waits inside the driver at submit) shows up directly.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

const CAP: usize = 400_000;

pub struct Entry {
    pub tag: &'static str,
    pub bytes: u64,
    pub submit_ns: u64,
    done_ns: Arc<AtomicU64>,
}
impl Entry {
    /// Completion callback time (ns since the epoch), 0 if never observed.
    pub fn done_ns(&self) -> u64 {
        self.done_ns.load(Ordering::Acquire)
    }
}

static EPOCH: OnceLock<Instant> = OnceLock::new();
static LOG: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

/// Sets the time origin (the host's loop start); entries before it are not recorded.
pub fn start(epoch: Instant) {
    let _ = EPOCH.set(epoch);
}

/// Call right after `queue.submit(..)` of the tagged work.
pub fn submitted(queue: &wgpu::Queue, tag: &'static str, bytes: u64) {
    let Some(epoch) = EPOCH.get().copied() else { return };
    let done = Arc::new(AtomicU64::new(0));
    {
        let Ok(mut log) = LOG.lock() else { return };
        if log.len() >= CAP {
            return;
        }
        log.push(Entry { tag, bytes, submit_ns: epoch.elapsed().as_nanos() as u64, done_ns: done.clone() });
    }
    queue.on_submitted_work_done(move || {
        done.store(epoch.elapsed().as_nanos() as u64, Ordering::Release);
    });
}

/// The log so far (moved out).
pub fn take() -> Vec<Entry> {
    LOG.lock().map(|mut l| std::mem::take(&mut *l)).unwrap_or_default()
}

/// CSV: tag,bytes,submit_ms,done_ms.
pub fn csv(entries: &[Entry]) -> String {
    let mut s = String::from("tag,bytes,submit_ms,done_ms\n");
    for e in entries {
        s.push_str(&format!("{},{},{:.3},{:.3}\n", e.tag, e.bytes, e.submit_ns as f64 / 1e6, e.done_ns() as f64 / 1e6));
    }
    s
}
