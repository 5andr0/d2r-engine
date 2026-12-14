//! The visit order of the terrain stamp selector.
//!
//! The original selector fills each terrain cache tile with at most two stamps, first come first
//! served. Its caller walks the packed entity array of the stamp/transform pool join **from the
//! last entry to the first** (STATIC): the newest registered stamp is visited first.
//!
//! Ours keeps the AUTHORED from_window_sources list (preset entities, then cluster entities, piece order) as
//! the registration order (the live registration order is UNRESOLVED) and walks it backwards, as
//! the original loop does. ON by default; `D2R_STAMP_ORDER=forward` walks the list forwards
//! (the previous behaviour, which the from_window_sources golden files were made with).
use super::stamps::Stamp;

/// Environment switch: `forward` = previous visit order (first listed stamp first).
pub const STAMP_ORDER_ENV: &str = "D2R_STAMP_ORDER";

static PIN_FORWARD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Pins the previous (forward) order for the rest of the process: for golden tests whose
/// references were made with it (from_window_sources stamp windows).
pub fn pin_forward() {
    PIN_FORWARD.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// True when the selector walks the list backwards (the default).
pub fn reverse() -> bool {
    use std::sync::OnceLock;
    if PIN_FORWARD.load(std::sync::atomic::Ordering::SeqCst) {
        return false;
    }
    static REV: OnceLock<bool> = OnceLock::new();
    *REV.get_or_init(|| {
        let fwd = std::env::var(STAMP_ORDER_ENV).is_ok_and(|v| v == "forward" || v == "0");
        if fwd {
            eprintln!("[grassref] {STAMP_ORDER_ENV}=forward: stamp selector walks the list forwards (previous order)");
        }
        !fwd
    })
}

/// The stamps in the order the selector visits them.
pub fn order(stamps: &[Stamp]) -> Box<dyn Iterator<Item = &Stamp> + '_> {
    if reverse() { Box::new(stamps.iter().rev()) } else { Box::new(stamps.iter()) }
}

/// Environment switch for the stamp query origin; `0` = previous fixed window
/// query (the ring of the window key for every tile of the window).
pub const TILE_QUERY_ENV: &str = "D2R_STAMP_TILE_QUERY";

/// True (default) when each tile's stamps pass the query of the ring the game holds while the
/// player stands on that tile (origin = tile - [`super::game_ring::CENTRE_TO_ORIGIN`]),
/// instead of the query of the fixed 16-tile window grid. The game's ring follows the player and
/// the query's squared-radius rejection (`kernel::overlap`) drops stamps beyond a ring corner, so
/// our fixed window rings dropped stamps on their corner tiles that the game shows around the
/// player (int Camp bonfire wedge). HYPOTHESIS: cells the game fills while the player is far
/// from them (ring edges) can still take the stricter query; the player path is not modelled.
/// [`pin_forward`] pins the previous selector (window query too) for the golden references.
pub fn tile_query() -> bool {
    use std::sync::OnceLock;
    if PIN_FORWARD.load(std::sync::atomic::Ordering::SeqCst) {
        return false;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let off = std::env::var(TILE_QUERY_ENV).is_ok_and(|v| v == "0" || v == "off");
        if off {
            eprintln!("[clientgrass] {TILE_QUERY_ENV}=0: stamps pass the fixed window query (previous)");
        }
        !off
    })
}
