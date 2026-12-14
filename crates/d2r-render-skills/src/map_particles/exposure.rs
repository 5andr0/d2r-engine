//! sorclight (user bug zip -20, 22:43: "this weird light above the character is not like ingame when
//! casting energy shield. It's the same for thunder storm"): the frame exposure of the particle draws.
//!
//! - SOURCE (wiki Technical/Particle frame exposure): the
//!   original particle VS reads the frame exposure from vertex b10 (first float, bank offset 1024); the
//!   material word 3 (`Exposure` & `Exposure.PhysicalExposure`) gates the branch
//!   `intensity * 1/pi * frameExposure`. The original converts the selected profile EV with the same
//!   function that fills the environment CB10[0].x (map_environment: `.18 / ((2^EV * 10) / 65)`):
//!   Act I outdoor EV 4 -> 0.073125.
//! - PORT: the accepted shared caster (Telekinesis/129, user "Close enough for beta" 2026-11-05) was
//!   rendered with that value. The live map bank kept the beta constant 1 (`export_frame_at`), so every
//!   physical record drew 13.7x too bright: the light_cast_2 "gritty glow" card (part 2, intensity 100)
//!   became the large ball above the Sorceress.
//! - Now: the viewer hands the frame's profile exposure (`atmosphere_exposure`, the same value the atmosphere and
//!   the environment bank take) to the particle renderer, which writes it to VS b10[0].x of every draw
//!   (one frame constant in the original; non-physical materials do not read it).
//! - Off switch: `D2R_PARTICLE_EXPOSURE=0` keeps the former constant 1.
//! - UNRESOLVED: dynamic luminance adaptation and the active-profile choice (the value follows the
//!   viewer's profile blend, not an adapted exposure).

/// Off switch (unset or anything but "0" = ON).
pub const ENV: &str = "D2R_PARTICLE_EXPOSURE";
/// Bank byte offset of VS b10 (particle_gpu `cb_offset(0, 10)`), first float = frame exposure.
pub const VS_B10_AT: usize = 1024;

/// Read once per process (the viewer asks every frame).
pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var(ENV).map_or(true, |v| v.trim() != "0"))
}

/// The frame exposure a draw takes: the profile exposure when ON and set, else the former constant 1.
pub fn frame_value(profile: Option<f32>, on: bool) -> f32 {
    match profile {
        Some(e) if on && e.is_finite() && e > 0. => e,
        _ => 1.,
    }
}

/// Writes the frame exposure into a draw's bank (VS b10[0].x).
pub fn patch(bank: &mut [u8], exposure: f32) {
    bank[VS_B10_AT..VS_B10_AT + 4].copy_from_slice(&exposure.to_le_bytes());
}

/// Console policy line.
pub fn policy(on: bool) -> String {
    format!(
        "sorclight particle frame exposure {}: VS b10[0].x = profile exposure .18/((2^EV*10)/65) (Act I EV 4 -> 0.073125, SOURCE: \
         the original frame constant; physical-exposure materials read it, intensity*1/pi*exposure), was the beta constant 1; \
         affects light_cast_2 / teleport / freezingarrowexp1 / thunderstorm1 physical records; adaptation UNRESOLVED ({ENV}=0 off)",
        if on { "ON" } else { "OFF (constant 1)" }
    )
}

/// Prints the policy line once per process (called by the viewer every frame).
pub fn announce() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| println!("906 {}", policy(on())));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn act1_ev4_frame_exposure_matches_the_original_upload() {
        // Selected EV 4 -> frame float 0.07312499731779099 (hex 8fc2953d little-endian)
        let e = d2r_map::environment::exposure_scalar(4.0);
        assert_eq!(e.to_le_bytes(), [0x8f, 0xc2, 0x95, 0x3d]);
        assert_eq!(frame_value(Some(e), true), e);
        assert_eq!(frame_value(Some(e), false), 1.);
        assert_eq!(frame_value(None, true), 1.);
        assert_eq!(frame_value(Some(f32::NAN), true), 1.);
    }

    #[test]
    fn patch_writes_vs_b10_first_float() {
        let mut bank = vec![0u8; 3072];
        patch(&mut bank, 0.073125);
        assert_eq!(f32::from_le_bytes(bank[1024..1028].try_into().unwrap()), 0.073125);
        assert!(bank[..1024].iter().chain(&bank[1028..]).all(|b| *b == 0));
    }
}
