//! witness ITEM B (root 15:43): the player light's input radius path, ported.
//!
//! SOURCE (frozen build):
//! - The legacy light radius setter stores `min(r, 18) * 8` into both the current and the target
//!   radius; `r <= 0` leaves the light unchanged (STATIC, read).
//! - The unit stat-change callback, case stat 89 (`item_lightradius`), player branch:
//!   `r = max(0, charstats[class].LightRadius + value)` and calls the setter (STATIC, read). The
//!   value is the callback's new stat value (HYPOTHESIS-strong: argument order not executed).
//! - State modifiers: no separate path. A state changes the radius only through its stat list
//!   reaching stat 89 (the callback is keyed by stat id). No Act I start state carries stat 89
//!   (UNRESOLVED for states the viewer does not apply).
//! - Clock: none. The only writers of the target radius are the constructor, the setter (callers:
//!   the stat-89 callback and the missile growth path) and the light release; the per-frame update
//!   only steps the current radius toward the target by 8 (STATIC, read). The legacy radius does not
//!   depend on the clock.
//! - HD range = legacy radius / 4 * distanceScaler 1.333 (moon35 EMULATED: 13 -> 104 -> 26 -> 34.657997).
//!
//! Host input: `D2R_PLAYER_LIGHT_STAT89=<n>` = the character's stat 89 total (items, states).
//! Default 0 = a character without light-radius items (base class radius 13, the range used so
//! far). `D2R_PLAYER_LIGHT_RANGE=0` = off (the fixed 34.657997, pre).

/// charstats LightRadius of every installed class row (signed short +0x4E, all rows 13; BYTES).
pub const CHARSTATS_LIGHT_RADIUS: i32 = 13;
/// The legacy setter's cap.
pub const LEGACY_RADIUS_CAP: i32 = 18;
/// Act I outdoor profile `playerUnitLightDistanceScaler` (all six profiles; BYTES).
pub const DISTANCE_SCALER: f32 = 1.333;
/// The pre fixed range (base class, no bonus).
pub const BASE_RANGE: f32 = 34.657_997;

/// The legacy target radius (units of 1/8) for a stat-89 total; `None` = the setter is not called
/// or ignores the value (`r <= 0`: the light keeps its radius).
pub fn legacy_radius(stat89: i32) -> Option<i32> {
    let r = CHARSTATS_LIGHT_RADIUS.saturating_add(stat89).max(0);
    (r > 0).then(|| r.min(LEGACY_RADIUS_CAP) * 8)
}

/// The HD unit-light range for a stat-89 total (base range when the setter ignores the value).
pub fn range_for(stat89: i32) -> f32 {
    match legacy_radius(stat89) {
        Some(l) => (l / 4) as f32 * DISTANCE_SCALER,
        None => BASE_RANGE,
    }
}

/// The range this process uses (env read once, one console line).
pub fn range() -> f32 {
    static R: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *R.get_or_init(|| {
        if std::env::var("D2R_PLAYER_LIGHT_RANGE").is_ok_and(|v| v == "0") {
            println!("906 player light range {BASE_RANGE} fixed (D2R_PLAYER_LIGHT_RANGE=0)");
            return BASE_RANGE;
        }
        let stat89 = std::env::var("D2R_PLAYER_LIGHT_STAT89").ok().and_then(|v| v.trim().parse::<i32>().ok()).unwrap_or(0);
        let r = range_for(stat89);
        println!("906 player light range {r} (charstats 13 + stat 89 {stat89}, cap 18, x8 /4 x1.333; D2R_PLAYER_LIGHT_STAT89=<n>, D2R_PLAYER_LIGHT_RANGE=0 off)");
        r
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_item_is_bit_equal_to_the_base_range() {
        assert_eq!(legacy_radius(0), Some(104));
        assert_eq!(range_for(0).to_bits(), BASE_RANGE.to_bits());
    }
    #[test]
    fn stat89_adds_up_to_the_cap_and_never_switches_the_light_off() {
        assert_eq!(legacy_radius(5), Some(144));
        assert_eq!(legacy_radius(40), Some(144));
        assert_eq!(range_for(5), 36. * DISTANCE_SCALER);
        assert_eq!(legacy_radius(-3), Some(80));
        assert_eq!(legacy_radius(-13), None);
        assert_eq!(range_for(-20).to_bits(), BASE_RANGE.to_bits());
    }
}
