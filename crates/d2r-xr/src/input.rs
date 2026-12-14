//! One frame of headset input in tracking space: the two eye views, both Touch controllers.

use crate::math::{Fov, Pose, centre};
use d2r_xr_rig::hand::{HandArticulation, Side, TouchInput};
use serde::{Deserialize, Serialize};

/// One eye view: its pose in tracking space and its field of view (OpenXR `XrView`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub pose: Pose,
    pub fov: Fov,
}

/// Button bits of [`Controller::buttons`] (Touch: A/X lower, B/Y upper face button).
pub mod button {
    pub const PRIMARY: u32 = 1;
    pub const SECONDARY: u32 = 2;
    pub const THUMBSTICK: u32 = 4;
    /// Left controller only (the right one's system button is reserved by the runtime).
    pub const MENU: u32 = 8;
}

/// One Touch controller.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Controller {
    /// `grip/pose` (None: not tracked).
    pub grip: Option<Pose>,
    /// `aim/pose` (None: not tracked).
    pub aim: Option<Pose>,
    /// Trigger, grip and the capacitive surfaces (the finger articulation input).
    pub touch: TouchInput,
    /// `thumbstick` x, y in -1..1.
    pub thumbstick: [f32; 2],
    /// [`button`] bits.
    pub buttons: u32,
}
impl Controller {
    /// The finger articulation of the Touch form (`d2r_xr_rig` rules).
    pub fn articulation(&self, side: Side) -> HandArticulation {
        HandArticulation::from_touch(&self.touch, side)
    }
}

/// One frame of input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct XrInputFrame {
    /// Seconds from the start of the stream (the predicted display time).
    pub time: f64,
    /// The left and the right eye.
    pub views: [View; 2],
    /// The left and the right controller.
    pub hands: [Controller; 2],
    /// `y = 0` is the floor (OpenXR `STAGE` space); false: `LOCAL` space, `y = 0` at the initial head height.
    pub floor_level: bool,
}
impl XrInputFrame {
    /// The head (the centre of the two eyes).
    pub fn head(&self) -> Pose {
        centre(&self.views[0].pose, &self.views[1].pose)
    }
    /// The distance between the eyes in metres.
    pub fn ipd(&self) -> f32 {
        (self.views[1].pose.pos() - self.views[0].pose.pos()).length()
    }
    /// Interpolation for a time between two frames: poses blend, the buttons and the Touch surfaces are the nearer
    /// frame's (they are steps), the analog values blend.
    pub fn lerp(&self, o: &XrInputFrame, t: f32) -> XrInputFrame {
        let near = if t < 0.5 { self } else { o };
        let mut f = *near;
        f.time = self.time + (o.time - self.time) * t as f64;
        for i in 0..2 {
            f.views[i].pose = self.views[i].pose.lerp(&o.views[i].pose, t);
            let (a, b) = (&self.hands[i], &o.hands[i]);
            let h = &mut f.hands[i];
            h.grip = match (a.grip, b.grip) {
                (Some(x), Some(y)) => Some(x.lerp(&y, t)),
                _ => near.hands[i].grip,
            };
            h.aim = match (a.aim, b.aim) {
                (Some(x), Some(y)) => Some(x.lerp(&y, t)),
                _ => near.hands[i].aim,
            };
            h.touch.trigger = a.touch.trigger + (b.touch.trigger - a.touch.trigger) * t;
            h.touch.squeeze = a.touch.squeeze + (b.touch.squeeze - a.touch.squeeze) * t;
            h.thumbstick = std::array::from_fn(|k| a.thumbstick[k] + (b.thumbstick[k] - a.thumbstick[k]) * t);
        }
        f
    }
}
