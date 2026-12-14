//! Shared pause gate for fixed-step simulation that advances independently of the viewer's
//! frame delta and scene clock.
//!
//! The viewer's pause menu already holds every step that reads the frame dt (orb flight, skull flights,
//! monsters, cast clock, avatars) or the scene clock (map particles, the day clock). The EXP orb particle
//! programs (experience_orbs) step a fixed 1/60 s per drawn frame instead; they read [`held`] and keep their last
//! frame while it is set. Rendering continues: the scene stays visible behind the menu, only time stops.
//!
//! HYPOTHESIS: the original single-player pause menu stops the whole game simulation (the world freezes,
//! music goes on); not traced. Off switch: `D2R_PAUSE_GATE=0` (orbs animate as before).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

static HELD: AtomicBool = AtomicBool::new(false);

/// The gate is on unless `D2R_PAUSE_GATE` is 0 / off / false / no (read once).
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        !std::env::var("D2R_PAUSE_GATE").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
    })
}

/// The pause menu holds the game this frame.
pub fn set_held(held: bool) {
    HELD.store(held, Ordering::Relaxed);
}

/// Simulation steps outside the dt / scene clock skip their step while this is true (gate on and paused).
pub fn held() -> bool {
    HELD.load(Ordering::Relaxed) && enabled()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_gate_follows_the_menu() {
        set_held(true);
        assert_eq!(held(), enabled());
        set_held(false);
        assert!(!held());
    }
}
