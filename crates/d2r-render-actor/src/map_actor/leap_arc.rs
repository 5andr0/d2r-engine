//! The vertical lift of a leaping unit (Leap 132 / Leap Attack 143).
//!
//! SOURCE: the original client do function of Leap gives the
//! unit's legacy 3D payload a ballistic vertical arc when the flight starts. The flight frames are
//! `T = max(1, d * 4096 / v - 0.5)` (d: subtiles from the unit to the target subtile centre, v: path velocity), the
//! gravity `g = 2 H / (T^2 / 4)` with H = 300000 (a player) clamped to [800, 10000], the start velocity
//! `vz = trunc(g T / 2)` and the acceleration `-trunc(g)`. The fixed update adds the velocity to the position, then
//! the acceleration to the velocity; a position below the floor (0) stops the arc. The drawn height is the raw height
//! `>> 11` times sqrt(6) / 24 HD (the projection and the entity Y rule of the same evidence).
//!
//! HYPOTHESIS: one fixed update per 25 Hz frame from the take-off (the end of the windup step); the time inside a
//! frame adds velocity x fraction (HOST POLICY for the sub-frame draw). `D2R_LEAP_LIFT=0` draws no lift.

/// Raw peak height of a player's leap (a monster of one special class uses 100000, not drawn here).
const PEAK_RAW: f32 = 300000.;
/// Raw height units per projected unit (`z >> 11`) and HD per projected unit (sqrt(6) / 24).
const HD_PER_PROJECTED: f32 = 0.102_062_07;
/// The fixed updates per second (classic frames).
const FRAMES_PER_SECOND: f32 = 25.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LeapArc {
    vz: i32,
    az: i32,
    frames: f32,
}

impl LeapArc {
    /// The arc of a flight of `distance` subtiles at path velocity `velocity` (None: zero velocity, no arc).
    pub fn new(distance: f32, velocity: f32) -> Option<Self> {
        if velocity.abs() <= 1e-30 {
            return None;
        }
        let frames = (distance * 4096. / velocity - 0.5).max(1.);
        let g = 2. * PEAK_RAW / (frames * frames * 0.25);
        let g = if g < 800. { 800. } else if g <= 10000. { g } else { 10000. };
        Some(Self { vz: (g * frames * 0.5) as i32, az: -(g as i32), frames })
    }

    /// Flight frames (25 Hz) the arc was planned for.
    pub fn frames(&self) -> f32 {
        self.frames
    }

    /// The raw height `seconds` after the take-off (0 before it and after the arc reached the floor).
    pub fn raw_at(&self, seconds: f32) -> i32 {
        if !(seconds > 0.) {
            return 0;
        }
        let f = seconds * FRAMES_PER_SECOND;
        let whole = f.floor() as u32;
        let (mut z, mut v) = (0i64, i64::from(self.vz));
        for _ in 0..whole {
            z += v;
            v += i64::from(self.az);
            if z < 0 {
                return 0;
            }
        }
        let drawn = z + (v as f32 * (f - whole as f32)) as i64;
        drawn.clamp(0, i64::from(i32::MAX)) as i32
    }

    /// The drawn lift (HD) `seconds` after the take-off.
    pub fn height_hd(&self, seconds: f32) -> f32 {
        (self.raw_at(seconds) >> 11) as f32 * HD_PER_PROJECTED
    }
}

/// Whether the lift is drawn (`D2R_LEAP_LIFT=0|off` turns it off).
pub fn on() -> bool {
    !matches!(std::env::var("D2R_LEAP_LIFT").map(|v| v.trim().to_ascii_lowercase()).as_deref(), Ok("0" | "off"))
}

impl super::PlayerActor {
    /// Raises this frame's drawn position by `lift` HD (straight up: the original keeps X/Z on the ground
    /// ray and adds the height to Y). Call after the frame's `set_player*`; the next one starts from the ground again.
    pub fn lift(&mut self, lift: f32) {
        self.at[1] += lift;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_leap_arc_rises_to_the_original_peak_and_lands() {
        // Leap path velocity 2304 (charstats RunSpeed 9 << 8) over 10 subtiles: 17.28 frames.
        let arc = LeapArc::new(10., 2304.).unwrap();
        assert!((arc.frames() - 17.277_779).abs() < 1e-3, "{}", arc.frames());
        let samples: Vec<f32> = (0..=30).map(|k| arc.height_hd(k as f32 / 25.)).collect();
        let peak = samples.iter().cloned().fold(0., f32::max);
        // Continuous peak gT^2/8 = H = 300000 raw = 14.9 HD; the whole-frame steps overshoot it (frame 9: 335673 raw
        // -> 163 projected -> 16.6 HD).
        assert!(peak > 14. && peak < 17.5, "peak {peak} {samples:?}");
        let top = samples.iter().position(|&h| h == peak).unwrap();
        assert!((7..=11).contains(&top), "peak frame {top} {samples:?}");
        assert_eq!(samples[0], 0.);
        assert!(samples[19..].iter().all(|&h| h == 0.), "lands after T + 1 frames {samples:?}");
        assert!(samples[1..17].iter().all(|&h| h > 0.), "airborne for the flight {samples:?}");
    }

    #[test]
    fn short_and_long_leaps_clamp_the_gravity() {
        // 1 subtile: T = 1.28 frames -> g clamps to 10000, the arc is a small hop.
        let short = LeapArc::new(1., 2304.).unwrap();
        assert_eq!(short.az, -10000);
        assert!(short.height_hd(0.02) < 1.);
        // 60 subtiles: T = 106 frames -> g = 213.6 clamps to 800, a higher arc than H.
        let long = LeapArc::new(60., 2304.).unwrap();
        assert_eq!(long.az, -800);
        assert!(LeapArc::new(5., 0.).is_none());
    }
}
