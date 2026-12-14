//! The gameplay camera's
//! linear-depth range follows the host on-foot zoom.
//!
//! The original gameplay camera writes the constant range (550, 1060)
//! ([`crate::map_terrain::GAMEPLAY_LINEAR_DEPTH_RANGE`], STATIC, research 910 item 2) and has one
//! eye distance ([`crate::map_viewer::ORIGINAL_MODE1_DISTANCE`]); D2R mode 1 has no zoom. The
//! viewer's on-foot zoom steps (flyfix, AUTHORED) move the eye along the original view
//! direction, so the visible view depth leaves that range: zoom out 1 (1062.1) straddles 1060 and
//! the 896 atmosphere apply draws its depth fog on the near half and the "sky" branch (d >= 1) on
//! the far half (user, zip -19: grey lower half).
//!
//! HOST rule: range = (550, 1060) + (d - 885.10846), d = the on-foot eye distance. Every consumer
//! of the range reads [`range`] instead of the constant (atmosphere 896 via
//! `map_terrain::transport_near_far`, ASSAO 925, reflections 893, particles 887 soft-depth
//! background, water 1134 row 53), so each pass sees the original's depth relation to the focus at
//! every step. At the original distance the offset is exactly 0.0 and the range is bit-equal to the
//! constants. Free fly and the chase camera set no offset (the fixed range, as before).
//! `D2R_ZOOM_DEPTH_RANGE=0`: the fixed range always (the pre behaviour). The 896 depth fog
//! follows the same rule ([`depth_fog`]); `D2R_ZOOM_FOG=0` keeps only that part at the profile plane.
use std::sync::atomic::{AtomicU32, Ordering};

/// The offset in HD units (f32 bits), 0.0 = the original range.
static OFFSET: AtomicU32 = AtomicU32::new(0);

/// `D2R_ZOOM_DEPTH_RANGE=0` turns the rule off (fixed range).
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_ZOOM_DEPTH_RANGE").map_or(true, |v| v != "0"))
}

/// The offset for an on-foot eye distance `d` along the original view direction
/// (`None` = free fly / chase: no offset).
pub fn offset_for(d: Option<f32>) -> f32 {
    match d {
        Some(d) if d.is_finite() => d - crate::map_viewer::ORIGINAL_MODE1_DISTANCE,
        _ => 0.0,
    }
}

/// Sets this frame's on-foot eye distance (call once per frame before the passes update).
/// Returns the range the passes will read.
pub fn set_eye_distance(d: Option<f32>) -> (f32, f32) {
    let o = if enabled() { offset_for(d) } else { 0.0 };
    OFFSET.store(o.to_bits(), Ordering::Relaxed);
    range()
}

/// The range of `offset` (pure; `range()` applies the current frame's offset).
pub fn range_with(offset: f32) -> (f32, f32) {
    let (min, max) = crate::map_terrain::GAMEPLAY_LINEAR_DEPTH_RANGE;
    (min + offset, max + offset)
}

/// This frame's gameplay linear-depth range (min, max).
pub fn range() -> (f32, f32) {
    range_with(f32::from_bits(OFFSET.load(Ordering::Relaxed)))
}

/// `D2R_ZOOM_FOG=0` keeps the profile's depth-fog plane at every zoom step (only the range follows).
pub fn fog_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_ZOOM_FOG").map_or(true, |v| v != "0"))
}

/// Depth fog of the 896 apply (CB13[9] = plane, density) for an offset (pure).
///
/// The original apply's exponent is `density * (dist / plane - 1)` (ps_atmosphere_apply, STATIC read;
/// Act I outdoor planes 870..880 = about the original eye distance, so the original view has almost
/// no depth fog). Same HOST rule as the range: the fog sees `dist - offset`, which the original
/// shader computes exactly with plane' = plane + o and density' = density * (plane + o) / plane.
/// Offset 0 returns the profile values unchanged (bit-equal).
pub fn depth_fog_with(offset: f32, plane: f32, density: f32) -> (f32, f32) {
    let p = plane + offset;
    if offset == 0.0 || !(plane > 0.0) || !(p > 0.0) {
        return (plane, density);
    }
    (p, density * p / plane)
}

/// This frame's depth fog (plane, density); `D2R_ZOOM_FOG=0` = profile values.
pub fn depth_fog(plane: f32, density: f32) -> (f32, f32) {
    if !fog_enabled() {
        return (plane, density);
    }
    depth_fog_with(f32::from_bits(OFFSET.load(Ordering::Relaxed)), plane, density)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_terrain::GAMEPLAY_LINEAR_DEPTH_RANGE as GAME;
    use crate::map_viewer::ORIGINAL_MODE1_DISTANCE as D0;

    #[test]
    fn original_distance_is_bit_equal_to_the_constants() {
        let r = range_with(offset_for(Some(D0)));
        assert_eq!((r.0.to_bits(), r.1.to_bits()), (GAME.0.to_bits(), GAME.1.to_bits()));
        let r = range_with(offset_for(None));
        assert_eq!((r.0.to_bits(), r.1.to_bits()), (GAME.0.to_bits(), GAME.1.to_bits()));
        assert_eq!(crate::map_terrain::cb10_53(range_with(0.0)), crate::map_terrain::cb10_53(GAME));
    }

    #[test]
    fn zoom_steps_keep_the_focus_depth_inside_the_range() {
        // flyfix steps: 885.1 x 1.2^n, clamped at 400.. 885.1 x 1.44.
        for n in -2..=5 {
            let d = (D0 * 1.2f32.powi(-n)).max(400.);
            let (min, max) = range_with(offset_for(Some(d)));
            // The focus keeps the original margins to both ends (335.1 in front, 174.9 behind).
            assert!(((d - min) - (D0 - GAME.0)).abs() < 1e-2 && ((max - d) - (GAME.1 - D0)).abs() < 1e-2, "step {n}: d {d} range ({min}, {max})");
            assert!((max - min - (GAME.1 - GAME.0)).abs() < 1e-3, "width stays 510");
            assert!(min < d && d < max, "focus inside: step {n} d {d} ({min}, {max})");
        }
        // The user's step (zoom out 1): fixed range puts the focus beyond 1060, the rule does not.
        let out1 = D0 * 1.2;
        assert!(out1 > GAME.1);
        let (min, max) = range_with(offset_for(Some(out1)));
        assert!((min - (550. + out1 - D0)).abs() < 1e-3 && max > out1 + 100.);
    }

    #[test]
    fn depth_fog_sees_the_original_distance_relation() {
        // Bit-equal at the original distance.
        let (p, d) = depth_fog_with(offset_for(Some(D0)), 870., 0.15);
        assert_eq!((p.to_bits(), d.to_bits()), (870f32.to_bits(), 0.15f32.to_bits()));
        // exponent(dist) with the shifted constants == original exponent(dist - offset).
        let e = |plane: f32, density: f32, dist: f32| density * (dist / plane - 1.);
        for n in [-2, -1, 1, 2] {
            let o = offset_for(Some(D0 * 1.2f32.powi(n)));
            let (p, d) = depth_fog_with(o, 870., 0.15);
            for dist in [800f32, 885.1, 950., 1000.] {
                assert!((e(p, d, dist + o) - e(870., 0.15, dist)).abs() < 1e-5, "step {n} dist {dist}");
            }
        }
    }
}
