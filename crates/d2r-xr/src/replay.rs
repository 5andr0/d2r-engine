//! Recorded and AUTHORED input streams as JSON, the [`Recorder`] and the headless [`ReplayRuntime`].
//!
//! A stream is a list of [`XrInputFrame`]s at a fixed rate. Two sources:
//! - `recorded`: written by [`Recorder`] from a live session (`D2R_VR_RECORD=<file.json>`), replayed offline;
//! - `authored-synthetic`: [`synthetic`], a generated first-person motion (head looking around and down at the hands,
//!   both hands reaching in front of the chest, the Touch trigger and grip cycling). Every number in it is AUTHORED
//!   test input (constants in [`authored`]), not a measurement of a headset.

use crate::input::{Controller, View, XrInputFrame, button};
use crate::math::{Fov, Pose};
use crate::pacing::FrameClock;
use crate::runtime::{FrameStart, XrRuntime};
use crate::{Error, Result};
use d2r_xr_rig::hand::TouchInput;
use glam::{EulerRot, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The format tag of a stream file.
pub const FORMAT: &str = "d2r-xr-replay";
/// The environment variable naming the file a live session records to.
pub const RECORD_ENV: &str = "D2R_VR_RECORD";

/// AUTHORED constants of the synthetic stream.
pub mod authored {
    use crate::math::Fov;
    /// Standing eye height of the user in metres (STAGE space).
    pub const EYE_HEIGHT: f32 = 1.65;
    /// Distance between the eyes in metres.
    pub const IPD: f32 = 0.064;
    /// Left-eye field of view: a Quest-like outward-wider frustum fitted to a 960 x 1080 eye image (tangent aspect
    /// 0.887 against 0.889). The right eye mirrors it.
    pub const FOV_LEFT: Fov = Fov { left: -0.873, right: 0.698, up: 0.80, down: -0.90 };
    /// The eye image of the headless harness (two eyes side by side fill 1920 x 1080).
    pub const EYE_EXTENT: [u32; 2] = [960, 1080];
}

/// A recorded or AUTHORED input stream.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReplayStream {
    /// [`FORMAT`].
    pub format: String,
    /// `recorded` or `authored-synthetic`.
    pub source: String,
    /// Free text (runtime, headset, what the motion shows).
    pub note: String,
    /// The display rate the frames were taken at.
    pub rate_hz: f32,
    /// The eye image size of the session.
    pub eye_extent: [u32; 2],
    pub frames: Vec<XrInputFrame>,
}
impl ReplayStream {
    pub fn new(source: &str, note: &str, rate_hz: f32, eye_extent: [u32; 2]) -> Self {
        ReplayStream { format: FORMAT.into(), source: source.into(), note: note.into(), rate_hz, eye_extent, frames: Vec::new() }
    }
    pub fn to_json(&self) -> Result<String> {
        Ok(serde_json::to_string(self)?)
    }
    pub fn from_json(text: &str) -> Result<Self> {
        let s: ReplayStream = serde_json::from_str(text)?;
        if s.format != FORMAT {
            return Err(Error::Invalid(format!("replay format {:?}, want {FORMAT:?}", s.format)));
        }
        if s.frames.is_empty() || !s.frames.windows(2).all(|w| w[0].time < w[1].time) {
            return Err(Error::Invalid("replay frames empty or not in time order".into()));
        }
        Ok(s)
    }
    pub fn load(path: &Path) -> Result<Self> {
        Self::from_json(&std::fs::read_to_string(path).map_err(|e| Error::Io(path.display().to_string(), e))?)
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        std::fs::write(path, self.to_json()?).map_err(|e| Error::Io(path.display().to_string(), e))
    }
    /// Seconds from the first to the last frame.
    pub fn duration(&self) -> f64 {
        match (self.frames.first(), self.frames.last()) {
            (Some(a), Some(b)) => b.time - a.time,
            _ => 0.,
        }
    }
    /// The input at stream time `t` (seconds from the first frame), interpolated between the two frames around it and
    /// clamped to the ends.
    pub fn sample(&self, t: f64) -> XrInputFrame {
        let t0 = self.frames[0].time;
        let t = t0 + t.clamp(0., self.duration());
        let i = self.frames.partition_point(|f| f.time <= t).clamp(1, self.frames.len()) - 1;
        let a = &self.frames[i];
        match self.frames.get(i + 1) {
            Some(b) => a.lerp(b, ((t - a.time) / (b.time - a.time)) as f32),
            None => *a,
        }
    }
}

fn smooth01(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}
fn wave(t: f32, period: f32) -> f32 {
    (std::f32::consts::TAU * t / period).sin()
}
fn cycle(t: f32, period: f32) -> f32 {
    0.5 - 0.5 * (std::f32::consts::TAU * t / period).cos()
}

/// The AUTHORED synthetic frame at time `t` (STAGE space, the user standing at the origin facing `-Z`).
pub fn synthetic_frame(t: f32) -> XrInputFrame {
    use authored::*;
    // Head: a slow look around (yaw +-20 deg) while looking down at the hands (pitch -24 deg +- 10), a little sway.
    let head_p = Vec3::new(0.02 * wave(t, 5.), EYE_HEIGHT + 0.01 * wave(t, 3.), -0.03 * wave(t, 7.));
    let head_q = Quat::from_euler(EulerRot::YXZ, 20f32.to_radians() * wave(t, 8.), (-24. + 10. * wave(t, 5.5)).to_radians(), 0.);
    let eye = |side: f32, fov: Fov| View { pose: Pose::new(head_p + head_q * Vec3::new(0.5 * IPD * side, 0., 0.), head_q), fov };
    // Hands: from in front of the hips to a reach in front of the chest and back; the left hand half a cycle later
    // and closer. Fingers tilt up while reaching; the palms turn from facing each other toward facing down.
    let hand = |side: f32, phase: f32| {
        let s = smooth01(cycle(t + phase, 4.));
        let rest = Vec3::new(0.22 * side, 1.12, -0.28);
        let reach = Vec3::new(0.14 * side, 1.42, -0.52);
        let p = rest.lerp(reach, s);
        let pitch = (-20. + 50. * s).to_radians();
        let roll = (40. - 30. * s).to_radians() * side; // right: +Z turns the palm normal (grip -X) down; left mirrors
        let yaw = (8. * side).to_radians(); // fingers a little toward the midline
        Pose::new(p, Quat::from_euler(EulerRot::YXZ, yaw, pitch, roll))
    };
    let right_touch = TouchInput {
        trigger_touch: (1.0..7.0).contains(&t),
        trigger: if (1.0..7.0).contains(&t) { cycle(t, 3.) } else { 0. },
        squeeze: cycle(t, 3.7),
        thumbrest_touch: (t as u32 / 2) % 2 == 0,
        ..Default::default()
    };
    let left_touch = TouchInput {
        trigger_touch: false,
        squeeze: if (2.0..5.0).contains(&t) { 0.85 } else { 0.1 },
        thumbrest_touch: true,
        ..Default::default()
    };
    let right = Controller { grip: Some(hand(1., 0.)), aim: None, touch: right_touch, thumbstick: [0.; 2], buttons: 0 };
    let left = Controller { grip: Some(hand(-1., 2.)), aim: None, touch: left_touch, thumbstick: [0.; 2], buttons: if (6.0..6.5).contains(&t) { button::MENU } else { 0 } };
    XrInputFrame { time: t as f64, views: [eye(-1., FOV_LEFT), eye(1., FOV_LEFT.mirrored())], hands: [left, right], floor_level: true }
}

/// The AUTHORED synthetic stream: `seconds` of [`synthetic_frame`] at `rate_hz`.
pub fn synthetic(rate_hz: f32, seconds: f32) -> ReplayStream {
    let mut s = ReplayStream::new(
        "authored-synthetic",
        "AUTHORED first-person test motion: head looks around and down, both hands reach in front of the chest, Touch trigger and grip cycle",
        rate_hz,
        authored::EYE_EXTENT,
    );
    let n = (seconds * rate_hz).round() as usize;
    s.frames = (0..=n).map(|i| synthetic_frame(i as f32 / rate_hz)).collect();
    s
}

/// Records a live session's input to a stream file.
pub struct Recorder {
    pub stream: ReplayStream,
    path: PathBuf,
}
impl Recorder {
    pub fn new(path: PathBuf, note: &str, rate_hz: f32, eye_extent: [u32; 2]) -> Self {
        Recorder { stream: ReplayStream::new("recorded", note, rate_hz, eye_extent), path }
    }
    /// A recorder to the file named by [`RECORD_ENV`], if set.
    pub fn from_env(note: &str, rate_hz: f32, eye_extent: [u32; 2]) -> Option<Self> {
        std::env::var_os(RECORD_ENV).map(|p| Self::new(PathBuf::from(p), note, rate_hz, eye_extent))
    }
    /// Appends a frame (frames out of time order are dropped).
    pub fn push(&mut self, f: &XrInputFrame) {
        if self.stream.frames.last().is_none_or(|l| l.time < f.time) {
            self.stream.frames.push(*f);
        }
    }
    pub fn finish(&self) -> Result<()> {
        self.stream.save(&self.path)
    }
}

/// The headless runtime: a stream replayed on the simulated runtime clock ([`FrameClock`]). Each frame's input is
/// the stream sampled at the frame's display time, so a frame that misses display slots skips input as the live
/// runtime would.
pub struct ReplayRuntime {
    pub stream: ReplayStream,
    clock: FrameClock,
    last_cost: Option<i64>,
    /// Frames begun.
    pub frames: u64,
    /// Display slots missed in total.
    pub missed: u64,
}
impl ReplayRuntime {
    pub fn new(stream: ReplayStream, rate_hz: f32) -> Self {
        ReplayRuntime { stream, clock: FrameClock::new(rate_hz), last_cost: None, frames: 0, missed: 0 }
    }
}
impl XrRuntime for ReplayRuntime {
    fn name(&self) -> String {
        format!("replay ({}, {} frames)", self.stream.source, self.stream.frames.len())
    }
    fn rate_hz(&self) -> f32 {
        1e9 / self.clock.period_ns as f32
    }
    fn eye_extent(&self) -> [u32; 2] {
        self.stream.eye_extent
    }
    fn begin_frame(&mut self) -> Result<Option<FrameStart>> {
        let timing = self.clock.next(self.last_cost.take());
        // Display times start one period in; stream time 0 is the first display.
        let t = (timing.display_time_ns - timing.period_ns) as f64 * 1e-9;
        if t > self.stream.duration() + 1e-9 {
            return Ok(None);
        }
        self.frames += 1;
        self.missed += timing.missed as u64;
        let mut input = self.stream.sample(t);
        input.time = t;
        Ok(Some(FrameStart { timing, input }))
    }
    fn end_frame(&mut self, cost_ns: i64) -> Result<()> {
        self.last_cost = Some(cost_ns);
        Ok(())
    }
}
