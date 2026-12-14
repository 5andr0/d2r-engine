//! Producer runtime helpers (928 throughput lane).
//!
//! * [`take_arc`] / [`give_arc`]: an optional pool of exact-size shared byte buffers for the
//!   terrain compute outputs (four buffers of fixed size per window). Off by default
//!   (`D2R_ARC_POOL_MIB`, default 0 = disabled; measured +0.6 GiB idle commit for ~5%
//!   throughput). Buffers are fully overwritten before use, so no byte depends on pooling.
//! * [`Priority`]: the calling thread's scheduling priority, for helper threads it spawns.
use std::sync::{Arc, Mutex, OnceLock};

struct ArcPool {
    idle: Mutex<(Vec<Arc<[u8]>>, u64)>,
    budget: u64,
}
fn arc_pool() -> &'static ArcPool {
    static P: OnceLock<ArcPool> = OnceLock::new();
    P.get_or_init(|| ArcPool {
        idle: Mutex::new((Vec::new(), 0)),
        budget: std::env::var("D2R_ARC_POOL_MIB").ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) << 20,
    })
}

/// A uniquely owned `Arc<[u8]>` of exactly `len` bytes; contents are unspecified
/// (a pooled buffer's previous bytes, or zeros) and must be overwritten entirely.
pub fn take_arc(len: usize) -> Arc<[u8]> {
    let p = arc_pool();
    let mut g = p.idle.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = g.0.iter().position(|a| a.len() == len) {
        let a = g.0.swap_remove(i);
        g.1 -= len as u64;
        return a;
    }
    drop(g);
    // SAFETY: an all-zero byte slice is initialised `[u8]`.
    unsafe { Arc::<[u8]>::new_zeroed_slice(len).assume_init() }
}

/// Offers an `Arc` back for reuse; kept only when this is its last reference and the
/// idle budget allows (dropped otherwise, e.g. always with the default budget 0).
pub fn give_arc(a: Arc<[u8]>) {
    let mut a = a;
    if a.len() < (1 << 20) || Arc::get_mut(&mut a).is_none() {
        return;
    }
    let p = arc_pool();
    let mut g = p.idle.lock().unwrap_or_else(|e| e.into_inner());
    if g.1 + a.len() as u64 <= p.budget {
        g.1 += a.len() as u64;
        g.0.push(a);
    }
}

/// Idle pooled bytes, for receipts.
pub fn idle_bytes() -> u64 {
    arc_pool().idle.lock().map(|g| g.1).unwrap_or(0)
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThread() -> isize;
    fn GetThreadPriority(thread: isize) -> i32;
    fn SetThreadPriority(thread: isize, priority: i32) -> i32;
}

/// The calling thread's scheduling priority, to apply to helper threads it spawns
/// (Windows threads start at normal priority; the viewer runs producers below normal
/// so they never preempt its frame thread). Scheduling only.
#[derive(Clone, Copy)]
pub struct Priority(#[allow(dead_code)] i32);
impl Priority {
    pub fn current() -> Self {
        #[cfg(windows)]
        // SAFETY: documented Win32 call on the current thread's pseudo handle.
        return Self(unsafe { GetThreadPriority(GetCurrentThread()) });
        #[cfg(not(windows))]
        Self(0)
    }
    /// Applies this priority to the calling thread.
    pub fn apply(self) {
        #[cfg(windows)]
        // SAFETY: documented Win32 call on the current thread's pseudo handle.
        unsafe {
            if self.0 != 0x7fff_ffff {
                SetThreadPriority(GetCurrentThread(), self.0);
            }
        }
    }
}
