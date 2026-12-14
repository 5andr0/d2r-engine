//! perfb prodgate (Part O item 2, root 02:52): bounds the Rust heap burst of window production.
//!
//! GPU result (hold e1, 2026-11-22, user recipe, 906 HEAPBIG): each producer thread holds one whole
//! window at a time: the bank packet (`window_packets::packet::build_shared`, single blocks up to
//! 518 MiB), the foliage packet (up to 192 MiB), the conversion into the content store
//! (`stream_source::convert::convert_packet_with`, 25 MiB blocks, up to 0.4 GiB live) and the
//! environment JSON (`AsmTransformWire`, blocks up to 114 MiB). With the 2 default producers a mode
//! switch adds about 2 GiB of transient heap within seconds (c2: 3.2 -> 5.2 GiB in 4 s).
//!
//! Policy (AUTHORED host limit, not an original value): while the live Rust heap is at or above
//! [`HEAP_LIMIT`] (below the 3.5 GB RAM target of the real game), a producer starts a window only
//! when no other producer is producing; below it the producers run as before. The produced windows
//! and their bytes are unchanged; only their timing changes. `D2R_PRODGATE=0` turns it off,
//! `D2R_PRODGATE=<GiB>` sets another limit (test holds).
//!
//! GPU result (recipe2 holds, 2026-11-22): live heap peak 4.65 GiB with `D2R_PRODGATE=0` (g1off),
//! 3.99 GiB (g1on, same binary) and 4.07 GiB (g2on, with dynoff; 13 window starts waited 8.1 s in
//! total). The limit bounds a second window start, not a running window, so the peak stays above it.
//! g1on stopped on the frame watchdog after its first frame (no frame for 121 s) while no producer was
//! waiting at the gate and the log names no wait of the frame thread: not attributable (UNRESOLVED).
//! Root 07:42 runs: g3on / g4on ON and g3off OFF all ran to the end; longest frame gap 614 / 341 ms ON,
//! 457 ms OFF; heap peak 4.52 / 4.12 GiB ON, 4.91 GiB OFF. With g2on, three clean ON runs: ON by default.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// AUTHORED host limit: live Rust heap above which window production runs one window at a time.
pub const HEAP_LIMIT: u64 = 3 << 30;

/// The heap limit in bytes, or None when off.
pub fn limit() -> Option<u64> {
    static L: OnceLock<Option<u64>> = OnceLock::new();
    *L.get_or_init(|| match std::env::var("D2R_PRODGATE") {
        Ok(v) if v.trim() == "0" => None,
        Ok(v) => Some(v.trim().parse::<f64>().ok().filter(|g| *g > 0.0).map_or(HEAP_LIMIT, |g| (g * (1u64 << 30) as f64) as u64)),
        Err(_) => Some(HEAP_LIMIT),
    })
}

static HEAP: OnceLock<fn() -> usize> = OnceLock::new();
/// main.rs HOOK: the counting allocator's live heap bytes.
pub fn set_heap(f: fn() -> usize) {
    let _ = HEAP.set(f);
}

static ACTIVE: Mutex<usize> = Mutex::new(0);
static WAKE: Condvar = Condvar::new();
static WAITS: AtomicU64 = AtomicU64::new(0);
static WAIT_MS: AtomicU64 = AtomicU64::new(0);

/// May a producer start with `active` producers running at `heap` live bytes?
pub fn may_start(active: usize, heap: u64, limit: u64) -> bool {
    active == 0 || heap < limit
}

/// Held while one window is produced; dropping it lets a waiting producer start.
pub struct Gate(bool);
impl Drop for Gate {
    fn drop(&mut self) {
        if self.0 {
            if let Ok(mut a) = ACTIVE.lock() {
                *a = a.saturating_sub(1);
            }
            WAKE.notify_all();
        }
    }
}

/// generated.rs HOOK: called before a window is produced.
pub fn enter() -> Gate {
    let (Some(limit), Some(heap)) = (limit(), HEAP.get().copied()) else { return Gate(false) };
    let Ok(mut a) = ACTIVE.lock() else { return Gate(false) };
    let t0 = Instant::now();
    let mut waited = false;
    while !may_start(*a, heap() as u64, limit) {
        if !waited {
            waited = true;
            WAITS.fetch_add(1, Relaxed);
        }
        // The heap also falls while the other producer runs: look again every 50 ms.
        a = match WAKE.wait_timeout(a, Duration::from_millis(50)) {
            Ok((g, _)) => g,
            Err(_) => return Gate(false),
        };
    }
    *a += 1;
    if waited {
        WAIT_MS.fetch_add(t0.elapsed().as_millis() as u64, Relaxed);
    }
    Gate(true)
}

/// Every 10 s with the 906 HEAPBIG lines.
pub fn report(t: f64) {
    let Some(limit) = limit() else { return };
    if HEAP.get().is_none() {
        return;
    }
    println!(
        "906 PRODGATE t {t:.0} s: {} window starts waited {:.1} s in total for heap below {:.2} GiB (AUTHORED HEAP_LIMIT; D2R_PRODGATE=0 off)",
        WAITS.load(Relaxed),
        WAIT_MS.load(Relaxed) as f64 / 1e3,
        limit as f64 / (1u64 << 30) as f64
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_producer_above_the_limit() {
        assert!(may_start(0, 9 << 30, HEAP_LIMIT));
        assert!(may_start(1, 2 << 30, HEAP_LIMIT));
        assert!(!may_start(1, 3 << 30, HEAP_LIMIT));
        assert!(!may_start(2, 4 << 30, HEAP_LIMIT));
    }
}
