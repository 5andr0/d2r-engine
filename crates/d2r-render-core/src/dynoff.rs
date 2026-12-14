use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_FOLIAGE_DYNOFF").map_or(true, |v| v.trim() != "0"))
}

pub static PIPELINES: AtomicU64 = AtomicU64::new(0);
pub static KEPT: AtomicU64 = AtomicU64::new(0);

/// One-line state for the 906 reports.
pub fn line() -> String {
    format!(
        "906 DYNOFF {} foliage pipelines with dynamic constant buffers, {} kept per-draw groups ({})",
        PIPELINES.load(Relaxed),
        KEPT.load(Relaxed),
        if on() { "dynoff on, D2R_FOLIAGE_DYNOFF=0 off" } else { "dynoff OFF" }
    )
}
