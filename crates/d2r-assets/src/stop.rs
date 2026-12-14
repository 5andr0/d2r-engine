//! start (root 02:43): a process-wide stop request that library loops can see.
//!
//! The viewer's stop watcher (`--stop-file`, map-viewer `stop.rs`) calls [`request`] when the
//! file appears. Long start-up loops in the libraries (particle catalogue bundle loads, pair
//! translation, texture decodes, seed window production) check [`requested`] between items and
//! stop taking new work, so a capped runner's stop ends the process within seconds instead of
//! after the start-up finished. Nothing reads it unless a stop was requested; no behaviour change
//! otherwise.

use std::sync::atomic::{AtomicBool, Ordering};

static REQUESTED: AtomicBool = AtomicBool::new(false);

/// A stop was requested (set once, never cleared).
pub fn requested() -> bool {
    REQUESTED.load(Ordering::Relaxed)
}

/// Marks the stop request (the viewer's stop watcher).
pub fn request() {
    REQUESTED.store(true, Ordering::SeqCst);
}

/// The error text of a loop that stopped on the request.
pub const STOPPED: &str = "stop requested (start)";
