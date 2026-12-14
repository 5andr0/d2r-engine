//! The drawn facing of a moving unit on the 64-step path heading (`NET.client-movement`, facing).
//!
//! **Source.**
//! - D2R's unit heading is 64 steps. The unit-heading branch turns the path heading into
//!   `angle = pi/4 - heading x pi/32` about +Y, with the model's local +Z along travel
//!   ([`crate::map_actor::heading_direction`]; 16 controls).
//! - The heading comes from the original direction helper. It takes the
//!   16.16 start / target delta, scales it by 1/65536 and normalises it; the Q12 direction is the truncated x 4096
//!   copy. The heading is `round((wrap(-atan2(x, y) - 3 pi/4) + pi) x 64 / 2 pi) & 63` on the float unit vector,
//!   clamped to 0..64 before rounding. For the synthetic direction (-1, 10), the step is
//!   `8 + atan(1/10) * 32/pi`, approximately 9.015, which rounds to 9.
//! - It rounds to the nearest step, so every step is centred on its `heading_direction`. The classic D2Common
//!   `PATH_ComputeDirection` table (public legacy-code reconstruction,
//!   [`crate::map_monster_missile::path_direction`]) truncates instead: it lands up to one step below. It is
//!   not used here.
//!
//! **HYPOTHESES.**
//! - The two callees are taken to be `atan2f(x, y)` and a wrap into [-pi, pi). The second is called with -pi and pi as
//!   its bounds. The wrap only matters at the 0 / 64 seam, where the `& 63` gives the same step anyway.
//! - Player and monster units are taken to use the float-heading branch the controls executed (those were TYPE3
//!   paths), with this helper's heading.
//! - The x / y of the helper are taken as world x / z, like `heading_direction`.
//!
//! **Turn: the classic law ([`Turn`], default ON, `D2R_TURN=0` snaps as before).**
//! - SOURCE (D2MOO master `D2Common/src/Path/Path.cpp`, public legacy-code reconstruction): a new direction of a
//!   player or monster stores the target and a fixed step per frame from the 64-entry turn table
//!   indexed by `(new - current) & 63` ([`turn_step`]). Objects, items and missiles snap.
//! - SOURCE (D2MOO `D2COMMON_10193_PATH_AdjustDirection`; redivivus `PLAYER_ProcessPlayerModeSimulation` calls
//!   `PATH_InterpolateDirection` every client frame, the name link is a HYPOTHESIS): each frame adds the step and
//!   snaps to the target once it has passed it ([`turn_frame`]).
//! - The client frame is 25 Hz (classic). An 8-step turn takes 8 frames (0.32 s), 16 steps 4 frames, a reversal
//!   (32 steps, step -8) 4 frames.
//! - D2R parity is a HYPOTHESIS. It is consistent with the user capture (a run start from standing turns over about
//!   0.33 s). The same capture shows a reversal after a run stop flipping within one 60 fps frame: UNRESOLVED.
//! - The TraversalAnimationComponent turn rates (walk / run 30-1080 degrees per s) are not applied.
//!
//! Off switch: `D2R_HEADING64=0` (the exact travel direction, as before; the turn law needs the 64 steps).

#[cfg(feature = "map-shadow")] // Map_actor needs map-shadow; locomotion / world_frame use the rest always
use crate::map_actor::heading_direction;

/// Default ON; `D2R_HEADING64=0` turns it off.
pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_HEADING64").map_or(true, |v| v.trim() != "0"))
}

/// The 64-step path heading of a plan travel delta (world x, z; any scale), as the D2R direction helper derives it.
pub fn heading64(dx: f32, dz: f32) -> u8 {
    use std::f32::consts::PI;
    let (mut x, mut y) = (dx, dz);
    let q = x * x + y * y;
    if q > 1.175_494_4e-35 {
        let r = 1. / q.sqrt();
        (x, y) = (x * r, y * r);
    }
    let w = (-x.atan2(y) - 2.356_194_5 + PI).rem_euclid(2. * PI) - PI;
    let f = (w + PI) * 10.185_916;
    let f = if f >= 0. { f.min(64.) } else { 0. };
    (f.round() as i32 & 0x3F) as u8
}

/// The travel delta turned onto its 64-step heading (unit length, world x / z), the input of `facing_yaw`.
#[cfg(feature = "map-shadow")]
pub fn quantize(dx: f32, dz: f32) -> [f32; 3] {
    heading_direction(heading64(dx, dz) as f32)
}

/// The classic turn law (module note). Default ON; `D2R_TURN=0` snaps the facing at once.
pub fn turn_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_TURN").map_or(true, |v| v.trim() != "0"))
}

/// The classic client frame rate of the turn law (frames per second).
pub const TURN_HZ: f32 = 25.;

/// True unless `D2R_TURN_SMOOTH=0` (then the facing steps on the 25 Hz frames, as before).
pub fn turn_smooth_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("D2R_TURN_SMOOTH").is_none_or(|v| v != "0"))
}
/// One heading step in degrees (64 steps per turn).
pub const STEP_DEG: f32 = 360. / 64.;

/// SOURCE (Path.cpp turn table, module note): the step per frame of a turn of `delta = (new - current) & 63` steps.
pub fn turn_step(delta: u8) -> i8 {
    match delta & 63 {
        0 => 0,
        1..=8 => 1,
        9..=16 => 4,
        17..=31 => 8,
        32..=47 => -8,
        48..=55 => -4,
        _ => -1,
    }
}

/// SOURCE (`D2COMMON_10193_PATH_AdjustDirection`, module note): one frame of a turn from `dir` toward `new` by `step`.
/// The direction snaps to `new` once it has passed it; a difference of exactly 31 does not snap.
pub fn turn_frame(dir: u8, new: u8, step: i8) -> u8 {
    if dir == new {
        return dir;
    }
    let d = ((dir as i32 + step as i32) & 63) as u8;
    let diff = (d as i32 - new as i32) & 63;
    if (diff > 31 && step < 0) || (diff < 31 && step > 0) { new } else { d }
}

/// The turn state of one drawn unit: the drawn direction, the target, the step and the 25 Hz frame phase.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Turn {
    /// The drawn direction (None until the first facing is known).
    pub dir: Option<u8>,
    pub new: u8,
    pub step: i8,
    /// Classic frames owed (fraction of the 25 Hz clock).
    pub acc: f32,
}

impl Turn {
    /// A unit drawn at `dir`, not turning.
    pub fn at(dir: u8) -> Self {
        Self { dir: Some(dir & 63), new: dir & 63, step: 0, acc: 0. }
    }
    /// The signed steps of the turn the law takes from the drawn direction to `new` (the sign of the law's step;
    /// a reversal of 32 steps is negative). 0 when `new` is the current target or nothing is drawn yet.
    pub fn turn_to(&self, new: u8) -> i32 {
        let Some(dir) = self.dir else { return 0 };
        let new = new & 63;
        if new == self.new {
            return 0;
        }
        let delta = (new as i32 - dir as i32) & 63;
        if turn_step(delta as u8) < 0 { delta - 64 } else { delta }
    }
    /// A new target fixes the step from the turn size at this moment. The first facing snaps.
    pub fn target(&mut self, new: u8) {
        let new = new & 63;
        match self.dir {
            None => *self = Self::at(new),
            Some(dir) if new != self.new => {
                self.new = new;
                self.step = turn_step(((new as i32 - dir as i32) & 63) as u8);
            }
            Some(_) => {}
        }
    }
    /// The turn ends at once (the target becomes the drawn direction).
    pub fn snap(&mut self) {
        if self.dir.is_some() {
            self.dir = Some(self.new);
        }
    }
    /// The drawn direction between two 25 Hz frames (fractional steps of 64): the classic frame's direction
    /// moved toward the next frame's by the clock phase, so the facing turns at the render rate along the law's
    /// frames (HYPOTHESIS: D2R draws the 25 Hz law interpolated; the classic client drew at 25 Hz). The law's
    /// directions at the frame instants are unchanged. None until the first facing is known.
    pub fn drawn(&self) -> Option<f32> {
        let dir = self.dir?;
        if dir == self.new || self.step == 0 {
            return Some(f32::from(dir));
        }
        let next = turn_frame(dir, self.new, self.step);
        let span = ((next as i32 - dir as i32 + 32).rem_euclid(64) - 32) as f32;
        Some((f32::from(dir) + span * self.acc.clamp(0., 1.)).rem_euclid(64.))
    }
    /// Advance by `dt` seconds of the 25 Hz clock; returns the drawn direction.
    pub fn advance(&mut self, dt: f32) -> Option<u8> {
        let mut dir = self.dir?;
        self.acc += dt.max(0.) * TURN_HZ;
        while self.acc >= 1. {
            self.acc -= 1.;
            dir = turn_frame(dir, self.new, self.step);
        }
        self.dir = Some(dir);
        Some(dir)
    }
}

#[cfg(all(test, feature = "map-shadow"))] // The tests use heading_direction
mod tests {
    use super::*;

    /// Between two 25 Hz frames the drawn facing moves from one law frame toward the next by the clock
    /// phase (a +4 turn frame at half phase draws +2), wraps through 0, holds when the turn is done, and lands on
    /// the law's own directions at the frame instants.
    #[test]
    fn move_the_drawn_facing_turns_between_the_law_frames() {
        let mut t = Turn::at(10);
        t.target(22); // 12 steps: +4 per frame
        t.advance(0.5 / TURN_HZ);
        assert!((t.drawn().unwrap() - 12.).abs() < 1e-4, "{:?}", t.drawn());
        t.advance(0.5 / TURN_HZ + 1e-6);
        assert!((t.drawn().unwrap() - 14.).abs() < 1e-3, "frame instant: the law's 14, {:?}", t.drawn());
        let mut w = Turn::at(62);
        w.target(3); // 5 steps: +1 per frame, through 0
        w.advance(0.5 / TURN_HZ);
        assert!((w.drawn().unwrap() - 62.5).abs() < 1e-4);
        w.advance(1. / TURN_HZ + 1e-6);
        assert!((w.drawn().unwrap() - 63.5).abs() < 1e-3, "{:?}", w.drawn());
        w.advance(1. / TURN_HZ);
        assert!((w.drawn().unwrap() - 0.5).abs() < 1e-3, "wraps: {:?}", w.drawn());
        let mut r = Turn::at(0);
        r.target(32); // reversal: -8 per frame
        r.advance(0.25 / TURN_HZ);
        assert!((r.drawn().unwrap() - 62.).abs() < 1e-4, "the law's sense: {:?}", r.drawn());
        let mut d = Turn::at(5);
        d.target(6);
        d.advance(3. / TURN_HZ);
        assert_eq!(d.drawn(), Some(6.), "done: holds the target");
    }


    /// SOURCE (D2MOO `Path.cpp`, module note): the step table, the snap rule and the turn times at 25 Hz.
    /// - 8 steps take 8 frames (0.32 s), 16 steps 4 frames, 17 steps 3 frames, a reversal (32 steps) 4 frames at -8.
    /// - Both senses snap on the target; a retarget mid-turn takes its step from the drawn direction then.
    /// - The signed turn (`turn_to`) has the sign of the law's step: the clip choice of the stop table.
    #[test]
    fn the_classic_turn_law_steps_toward_the_new_heading() {
        let expect: [(std::ops::RangeInclusive<u8>, i8); 7] = [(0..=0, 0), (1..=8, 1), (9..=16, 4), (17..=31, 8), (32..=47, -8), (48..=55, -4), (56..=63, -1)];
        for (r, step) in expect {
            for d in r {
                assert_eq!(turn_step(d), step, "delta {d}");
            }
        }
        // frames of a turn of `n` steps from 10 (25 Hz, phase 0), and the path it takes
        let frames = |n: i32| {
            let mut t = Turn::at(10);
            t.target(((10 + n) & 63) as u8);
            let mut path = Vec::new();
            for f in 1..=64 {
                let d = t.advance(1. / TURN_HZ + 1e-6).unwrap();
                path.push(d);
                if d == t.new {
                    return (f, path);
                }
            }
            panic!("turn {n} never ends: {path:?}");
        };
        assert_eq!(frames(8), (8, (11..=18).collect()));
        assert_eq!(frames(16).0, 4);
        assert_eq!(frames(17), (3, vec![18, 26, 27]));
        assert_eq!(frames(32), (4, vec![2, 58, 50, 42]));
        assert_eq!(frames(-8).0, 8);
        assert_eq!(frames(-1), (1, vec![9]));
        assert_eq!(frames(31).0, 4);
        for n in 1..64 {
            let (f, path) = frames(n);
            assert!(f <= 8, "turn {n}: {f} frames");
            assert_eq!(*path.last().unwrap() as i32, (10 + n) & 63);
        }
        // 8 steps at 60 fps draw frames: 0.32 s
        let mut t = Turn::at(0);
        t.target(8);
        let mut s = 0.;
        while t.dir != Some(8) {
            t.advance(1. / 60.);
            s += 1. / 60.;
        }
        assert!((s - 0.32f32).abs() <= 1. / 60. + 1e-4, "{s}");
        // a retarget mid-turn takes its step from the drawn direction
        let mut t = Turn::at(0);
        t.target(32);
        t.advance(0.04 + 1e-6);
        assert_eq!((t.dir, t.step), (Some(56), -8));
        assert_eq!(t.turn_to(60), 4);
        t.target(60);
        assert_eq!(t.step, 1);
        t.advance(4. * 0.04 + 1e-5);
        assert_eq!(t.dir, Some(60));
        // the signed turn of the clip choice
        let t = Turn::at(0);
        assert_eq!((t.turn_to(32), t.turn_to(20), t.turn_to(44), t.turn_to(0)), (-32, 20, -20, 0));
        assert_eq!(Turn::default().turn_to(5), 0, "nothing drawn yet: the first facing snaps");
        let mut t = Turn::default();
        t.target(40);
        assert_eq!(t, Turn::at(40));
    }
}
