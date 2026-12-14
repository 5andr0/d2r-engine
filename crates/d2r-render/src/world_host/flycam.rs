//! world step 5e (monster): the free-fly camera feel (flycam), moved unchanged with its tests from the
//! d2r-es viewer's orbfly.rs (edit: `d2r_render::` -> `crate::`). Every number is AUTHORED camera feel.

// ---------------------------------------------------------------------------------------------
// flycam: free-fly camera feel:
// "single fast key presses shouldn't jump the camera so fast in one direction near ground level.
// We need smaller steps"; "near the ground everything moves more slowly than far away"; the wheel
// zooms in free fly, the speed steps move to keys; right mouse held + wheel moves up / down; one
// key gives the original game perspective in every mode.
// D2R has no free-fly camera and native/src (the C++ baseline) has none either, so every number
// below is AUTHORED camera feel (not original), kept in this one place.
// ---------------------------------------------------------------------------------------------
use crate::map_viewer::{self as viewer, FlyCamera, FlyInput, FlyParams};

/// AUTHORED: free-fly speed = FLY_SPEED_PER_CLEARANCE x clearance (eye height above the probed floor
/// under it) per second, at least FLY_SPEED_MIN, at most the current speed (the +/- keys) as ceiling.
/// At the default 60 HD/s the rule stops binding at 20 HD clearance. Shift still multiplies.
pub const FLY_SPEED_PER_CLEARANCE: f32 = 3.0;
pub const FLY_SPEED_MIN: f32 = 2.0;
/// AUTHORED ramp while a movement key is held: FLY_RAMP_START of the speed on the press frame,
/// linear to full speed after FLY_RAMP_S of holding.
pub const FLY_RAMP_START: f32 = 0.15;
pub const FLY_RAMP_S: f32 = 0.25;
/// AUTHORED: the press frame of a movement key steps FLY_TAP_DT whatever the frame time, so a one-frame
/// tap moves the same distance at 30, 60 and 144 fps (and after a slow frame).
pub const FLY_TAP_DT: f32 = 1.0 / 60.0;
/// AUTHORED: one frame never moves the free-fly camera more than this (after the original 0.04 s dt
/// clamp; 300 HD/s x 0.04 s = Shift at the default speed keeps its old step).
pub const FLY_MAX_STEP_HD: f32 = 12.0;
/// AUTHORED wheel in free fly: one notch dollies along the view axis (wheel away = forward) by
/// FLY_WHEEL_FRACTION of the clearance, clamped to FLY_WHEEL_STEP_HD; with the right mouse button
/// held the same step moves the camera up (wheel away) / down along the clearance axis.
pub const FLY_WHEEL_FRACTION: f32 = 0.2;
pub const FLY_WHEEL_STEP_HD: [f32; 2] = [0.25, 120.0];
/// AUTHORED speed keys (moved from the wheel): x FLY_SPEED_KEY_STEP per press within FLY_SPEED_KEY_RANGE.
pub const FLY_SPEED_KEY_STEP: f32 = 1.5;
pub const FLY_SPEED_KEY_RANGE: [f32; 2] = [0.25, 600.0];
/// AUTHORED camera keys (Win32 virtual-key codes): `=`/`+` and numpad `+` faster, `-` and numpad `-`
/// slower (free fly); Home = original game perspective in every mode (on foot: zoom reset to the
/// original framing; free fly: what Tab does); PageUp / PageDown = on-foot zoom in / out by one wheel
/// notch (the on-foot wheel selects skills, bar).
pub const VK_FLY_FASTER: [usize; 2] = [0xBB, 0x6B];
pub const VK_FLY_SLOWER: [usize; 2] = [0xBD, 0x6D];
pub const VK_ORIGINAL_VIEW: usize = 0x24;
pub const VK_ZOOM_IN: usize = 0x21;
pub const VK_ZOOM_OUT: usize = 0x22;
/// Letter aliases, the originals keep working.
/// O = original view (Home), Z = zoom in (PageUp), X = zoom out (PageDown).
pub const VK_ORIGINAL_VIEW_ALT: usize = 0x4F;
pub const VK_ZOOM_IN_ALT: usize = 0x5A;
pub const VK_ZOOM_OUT_ALT: usize = 0x58;
/// Key list for the HUD help / README (pack) and the skill bar (bar: no camera key there).
pub const CAMERA_KEYS_HELP: &str = "O original game view (on foot: zoom reset; free fly: as Tab) | Z/X zoom on foot | free fly: wheel zoom (dolly), right mouse + wheel up/down, +/- fly speed (x1.5), Shift x5";

/// Clearance (HD) of `eye` above the floor probed like the free-fly clamp (max over the probe disc).
pub fn clearance(eye: [f32; 3], probe_radius: f32, floor: &dyn Fn(f32, f32) -> Option<f32>) -> f32 {
    eye[1] - viewer::probe_floor(eye[0], eye[2], probe_radius, floor).0
}
/// Free-fly speed (HD/s, before Shift and ramp) at `clearance` under the `ceiling` speed.
pub fn fly_speed(ceiling: f32, clearance: f32) -> f32 {
    (FLY_SPEED_PER_CLEARANCE * clearance.max(0.0)).max(FLY_SPEED_MIN).min(ceiling)
}
/// Ramp factor after `held_s` seconds of holding a movement key.
pub fn fly_ramp(held_s: f32) -> f32 {
    FLY_RAMP_START + (1.0 - FLY_RAMP_START) * (held_s.max(0.0) / FLY_RAMP_S).min(1.0)
}
/// One wheel notch's step (HD) at `clearance`.
pub fn wheel_step(clearance: f32) -> f32 {
    (FLY_WHEEL_FRACTION * clearance.max(0.0)).clamp(FLY_WHEEL_STEP_HD[0], FLY_WHEEL_STEP_HD[1])
}

/// The ramp clock of the free-fly rig.
#[derive(Clone, Copy, Debug, Default)]
pub struct FlyFeel {
    /// Seconds the movement keys have been held before this frame (None = no key held last frame).
    held_s: Option<f32>,
}
impl FlyFeel {
    /// Parameters and dt for `FlyCamera::step` this frame: speed by clearance and ramp, the press frame
    /// at FLY_TAP_DT, the step capped at FLY_MAX_STEP_HD. `FlyCamera::step` moves
    /// `speed x (Shift) x min(dt, 0.04)`.
    pub fn frame(&mut self, input: &FlyInput, dt: f32, params: &FlyParams, cam: &FlyCamera, floor: &dyn Fn(f32, f32) -> Option<f32>) -> (FlyParams, f32) {
        let moving = input.forward || input.back || input.left || input.right || input.up || input.down;
        if !moving {
            self.held_s = None;
            return (*params, dt);
        }
        let held = self.held_s.unwrap_or(0.0);
        let dt_used = if self.held_s.is_none() { FLY_TAP_DT } else { dt.clamp(0.0, viewer::ORIGINAL_DT_CLAMP_S) };
        self.held_s = Some(held + dt_used);
        let fast = if input.fast { params.fast_multiplier } else { 1.0 };
        let mut speed = fly_speed(params.speed, clearance(cam.eye, params.probe_radius, floor)) * fly_ramp(held);
        if speed * fast * dt_used > FLY_MAX_STEP_HD {
            speed = FLY_MAX_STEP_HD / (fast * dt_used);
        }
        (FlyParams { speed, ..*params }, dt_used)
    }
}

/// Wheel in free fly: `notches` (+ = away from the user) dolly along the view axis, or with the right
/// button held (`vertical`) move up/down; each notch steps `wheel_step(clearance)` and the result keeps
/// the free-fly floor clearance (`margin`). Returns the distance moved.
pub fn wheel_move(cam: &mut FlyCamera, notches: i32, vertical: bool, params: &FlyParams, floor: &dyn Fn(f32, f32) -> Option<f32>) -> f32 {
    let start = cam.eye;
    let dir = if vertical { [0.0, 1.0, 0.0] } else { cam.forward() };
    for _ in 0..notches.unsigned_abs().min(64) {
        let s = wheel_step(clearance(cam.eye, params.probe_radius, floor)) * notches.signum() as f32;
        for i in 0..3 {
            cam.eye[i] += dir[i] * s;
        }
        let min_y = viewer::probe_floor(cam.eye[0], cam.eye[2], params.probe_radius, floor).0 + params.margin;
        cam.eye[1] = cam.eye[1].max(min_y);
    }
    let d = [cam.eye[0] - start[0], cam.eye[1] - start[1], cam.eye[2] - start[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}
/// The +/- speed keys: the new free-fly ceiling speed.
pub fn speed_key(speed: f32, faster: bool) -> f32 {
    (speed * if faster { FLY_SPEED_KEY_STEP } else { 1.0 / FLY_SPEED_KEY_STEP }).clamp(FLY_SPEED_KEY_RANGE[0], FLY_SPEED_KEY_RANGE[1])
}

#[cfg(test)]
mod flycam_tests {
    use super::*;
    fn flat(_: f32, _: f32) -> Option<f32> {
        Some(0.0)
    }
    /// Play-mode free fly (clearance margin 1 HD) on flat ground.
    fn play_params() -> FlyParams {
        FlyParams { margin: 1.0, ..Default::default() }
    }
    /// The stated small step: a one-frame tap at ground level (1 HD clearance) moves at most this.
    const TAP_MAX_HD: f32 = 0.01;

    #[test]
    fn flycam_speed_by_clearance_floor_and_ceiling() {
        assert_eq!(fly_speed(60.0, 0.0), FLY_SPEED_MIN);
        assert_eq!(fly_speed(60.0, 0.5), FLY_SPEED_MIN);
        assert_eq!(fly_speed(60.0, 1.0), 3.0);
        assert_eq!(fly_speed(60.0, 10.0), 30.0);
        assert_eq!(fly_speed(60.0, 20.0), 60.0);
        assert_eq!(fly_speed(60.0, 1e6), 60.0);
        assert_eq!(fly_speed(600.0, 1e6), 600.0);
        assert_eq!(wheel_step(0.0), FLY_WHEEL_STEP_HD[0]);
        assert_eq!(wheel_step(10.0), 2.0);
        assert_eq!(wheel_step(1e6), FLY_WHEEL_STEP_HD[1]);
        assert_eq!(fly_ramp(0.0), FLY_RAMP_START);
        assert_eq!(fly_ramp(FLY_RAMP_S), 1.0);
    }

    fn tap(fps: f32, eye_y: f32, fast: bool, params: &FlyParams) -> f32 {
        let mut feel = FlyFeel::default();
        let mut cam = FlyCamera { eye: [100.0, eye_y, 100.0], yaw_deg: 30.0, pitch_deg: 0.0 };
        let i = FlyInput { forward: true, fast, ..Default::default() };
        let (p, d) = feel.frame(&i, 1.0 / fps, params, &cam, &flat);
        let r = cam.step(&i, d, &p, &flat);
        // the key is released: the next frames do not move
        let (p2, d2) = feel.frame(&FlyInput::default(), 1.0 / fps, params, &cam, &flat);
        assert_eq!(cam.step(&FlyInput::default(), d2, &p2, &flat).moved, 0.0);
        r.moved
    }

    #[test]
    fn flycam_one_frame_tap_is_small_at_ground_level_and_equal_at_30_60_144_fps() {
        let params = play_params();
        for fast in [false, true] {
            let at = [30.0f32, 60.0, 144.0, 10.0].map(|fps| tap(fps, 1.0, fast, &params));
            let bound = TAP_MAX_HD * if fast { params.fast_multiplier } else { 1.0 };
            for m in at {
                assert!(m > 0.0 && m <= bound, "fast {fast}: {at:?} > {bound}");
                assert!((m - at[0]).abs() < 1e-6, "same distance at every frame rate: {at:?}");
            }
        }
        // the old step of the same tap: 60 HD/s x 1/60 s = 1 HD at 60 fps, 2.4 HD at 10 fps
        assert!(TAP_MAX_HD * 100.0 <= 1.0);
    }

    #[test]
    fn flycam_high_altitude_keeps_the_old_speed_once_ramped() {
        let params = FlyParams::default();
        let mut feel = FlyFeel::default();
        let mut cam = FlyCamera { eye: [0.0, 500.0, 0.0], yaw_deg: 90.0, pitch_deg: 0.0 };
        let i = FlyInput { forward: true, ..Default::default() };
        let mut last = 0.0;
        for _ in 0..60 {
            let (p, d) = feel.frame(&i, 1.0 / 60.0, &params, &cam, &flat);
            last = cam.step(&i, d, &p, &flat).moved;
        }
        assert!((last - params.speed / 60.0).abs() < 1e-3, "{last}");
        // fast, ramped, at 0.04 s frames: 300 HD/s x 0.04 = 12 HD = the cap, unchanged
        let i = FlyInput { forward: true, fast: true, ..Default::default() };
        for _ in 0..20 {
            let (p, d) = feel.frame(&i, 0.04, &params, &cam, &flat);
            last = cam.step(&i, d, &p, &flat).moved;
        }
        assert!((last - 12.0).abs() < 1e-3, "{last}");
    }

    #[test]
    fn flycam_step_clamp_at_slow_frames_and_raised_speed() {
        // the +/- keys at the top speed, Shift, a 0.5 s frame: one frame moves FLY_MAX_STEP_HD at most
        let params = FlyParams { speed: FLY_SPEED_KEY_RANGE[1], ..Default::default() };
        let mut feel = FlyFeel::default();
        let mut cam = FlyCamera { eye: [0.0, 5000.0, 0.0], yaw_deg: 0.0, pitch_deg: 0.0 };
        let i = FlyInput { forward: true, fast: true, ..Default::default() };
        let mut max: f32 = 0.0;
        for _ in 0..30 {
            let (p, d) = feel.frame(&i, 0.5, &params, &cam, &flat);
            max = max.max(cam.step(&i, d, &p, &flat).moved);
        }
        assert!((max - FLY_MAX_STEP_HD).abs() < 1e-3, "{max}");
        assert_eq!(speed_key(60.0, true), 90.0);
        assert_eq!(speed_key(600.0, true), 600.0);
        assert_eq!(speed_key(0.25, false), 0.25);
    }

    #[test]
    fn flycam_wheel_dolly_and_vertical_scale_with_clearance() {
        let params = play_params();
        // near the ground one notch is a small step, high up a large one (capped)
        let mut low = FlyCamera { eye: [0.0, 2.0, 0.0], yaw_deg: 0.0, pitch_deg: 0.0 };
        assert!((wheel_move(&mut low, 1, false, &params, &flat) - 0.4).abs() < 1e-4);
        let mut high = FlyCamera { eye: [0.0, 300.0, 0.0], yaw_deg: 0.0, pitch_deg: -30.0 };
        assert!((wheel_move(&mut high, 1, false, &params, &flat) - 60.0).abs() < 1e-3);
        let mut top = FlyCamera { eye: [0.0, 5000.0, 0.0], yaw_deg: 0.0, pitch_deg: 0.0 };
        assert!((wheel_move(&mut top, -1, false, &params, &flat) - FLY_WHEEL_STEP_HD[1]).abs() < 1e-3);
        // right button + wheel: up and back down
        let mut c = FlyCamera { eye: [0.0, 10.0, 0.0], yaw_deg: 0.0, pitch_deg: 0.0 };
        wheel_move(&mut c, 1, true, &params, &flat);
        assert!((c.eye[1] - 12.0).abs() < 1e-4 && c.eye[0] == 0.0 && c.eye[2] == 0.0);
        wheel_move(&mut c, -1, true, &params, &flat);
        assert!(c.eye[1] < 12.0 && c.eye[1] > 9.0);
        // never below the free-fly clearance: dolly straight down into the ground
        let mut d = FlyCamera { eye: [0.0, 1.5, 0.0], yaw_deg: 0.0, pitch_deg: -89.0 };
        wheel_move(&mut d, 20, false, &params, &flat);
        assert!(d.eye[1] >= params.margin - 1e-5);
        let mut d = FlyCamera { eye: [0.0, 1.5, 0.0], yaw_deg: 0.0, pitch_deg: 0.0 };
        wheel_move(&mut d, -20, true, &params, &flat);
        assert!((d.eye[1] - params.margin).abs() < 1e-5);
    }
}
