//! Hand input in its three forms and the canonical articulation.
//!
//! - [`XrHandJoints`]: the 26 joint poses of `XR_EXT_hand_tracking` (public OpenXR 1.1 specification,
//!   "Conventions of hand joints": +Z backward along the bone, away from the finger tip; +Y out of the back of the
//!   hand / the finger nail at the fully opened hand pose facing down; X by the right-hand rule; one convention for
//!   both hands, not mirrored).
//! - [`TouchInput`]: the Quest Touch controller's analog and capacitive inputs (OpenXR interaction profile
//!   `/interaction_profiles/oculus/touch_controller`: `trigger/value`, `trigger/touch`, `squeeze/value`, `a|x/touch`,
//!   `b|y/touch`, `thumbstick/touch`, `thumbrest/touch`; OpenXR 1.1 adds `trigger/proximity` and
//!   `thumb_resting_surfaces/proximity`).
//! - [`HandArticulation`]: the canonical form the retargeting consumes: per finger the splay and three flexion
//!   angles, per thumb the base (CMC) abduction, flexion and roll plus MCP and IP flexion.
//!
//! Both input forms are converted to the articulation; joint poses through [`HandArticulation::from_joints`]
//! (relative to the open-hand reference of the canonical hand), Touch through [`HandArticulation::from_touch`]
//! (AUTHORED curl presets: Touch has no per-finger sensing for middle, ring and little).

use glam::{Mat3, Quat, Vec3};
use serde::{Deserialize, Serialize};

/// `XR_HAND_JOINT_COUNT_EXT`.
pub const JOINT_COUNT: usize = 26;
/// `XrHandJointEXT` names in enum order (values 0..25).
pub const XR_JOINTS: [&str; JOINT_COUNT] = [
    "palm", "wrist",
    "thumb_metacarpal", "thumb_proximal", "thumb_distal", "thumb_tip",
    "index_metacarpal", "index_proximal", "index_intermediate", "index_distal", "index_tip",
    "middle_metacarpal", "middle_proximal", "middle_intermediate", "middle_distal", "middle_tip",
    "ring_metacarpal", "ring_proximal", "ring_intermediate", "ring_distal", "ring_tip",
    "little_metacarpal", "little_proximal", "little_intermediate", "little_distal", "little_tip",
];
pub const PALM: usize = 0;
pub const WRIST: usize = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
}
impl Side {
    pub const BOTH: [Side; 2] = [Side::Left, Side::Right];
    pub fn index(self) -> usize {
        match self {
            Side::Left => 0,
            Side::Right => 1,
        }
    }
    /// +1 for the right hand, -1 for the left (mirrors the thumb-side sign of splay and abduction).
    pub fn sign(self) -> f32 {
        match self {
            Side::Left => -1.,
            Side::Right => 1.,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Finger {
    Thumb,
    Index,
    Middle,
    Ring,
    Little,
}
impl Finger {
    pub const ALL: [Finger; 5] = [Finger::Thumb, Finger::Index, Finger::Middle, Finger::Ring, Finger::Little];
    pub fn index(self) -> usize {
        self as usize
    }
    pub fn name(self) -> &'static str {
        ["thumb", "index", "middle", "ring", "little"][self as usize]
    }
    /// The `XrHandJointEXT` values of this finger, base to tip (thumb: metacarpal, proximal, distal, tip; the others:
    /// metacarpal, proximal, intermediate, distal, tip).
    pub fn xr_joints(self) -> &'static [usize] {
        match self {
            Finger::Thumb => &[2, 3, 4, 5],
            Finger::Index => &[6, 7, 8, 9, 10],
            Finger::Middle => &[11, 12, 13, 14, 15],
            Finger::Ring => &[16, 17, 18, 19, 20],
            Finger::Little => &[21, 22, 23, 24, 25],
        }
    }
}

/// One `XrPosef` of a hand joint (any base space: only relations between joints are used).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct JointPose {
    pub position: [f32; 3],
    /// x, y, z, w
    pub orientation: [f32; 4],
}
impl JointPose {
    pub fn new(p: Vec3, q: Quat) -> Self {
        let q = q.normalize();
        Self { position: p.to_array(), orientation: [q.x, q.y, q.z, q.w] }
    }
    pub fn p(&self) -> Vec3 {
        Vec3::from_array(self.position)
    }
    pub fn q(&self) -> Quat {
        let [x, y, z, w] = self.orientation;
        Quat::from_xyzw(x, y, z, w).normalize()
    }
}

/// The 26 joints of one hand (`xrLocateHandJointsEXT`), indexed by `XrHandJointEXT`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct XrHandJoints {
    pub side: Side,
    pub joints: Vec<JointPose>,
}

/// One frame of the Touch controller of a hand. Booleans are the capacitive `touch` components; the optional
/// proximity values come from OpenXR 1.1 (`trigger/proximity`, `thumb_resting_surfaces/proximity`) or
/// `XR_FB_touch_controller_proximity` and are None when the runtime does not offer them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TouchInput {
    /// `trigger/value` 0..1
    pub trigger: f32,
    /// `trigger/touch`
    pub trigger_touch: bool,
    /// `squeeze/value` 0..1 (the grip button: middle, ring and little together)
    pub squeeze: f32,
    /// `a/touch` (right) or `x/touch` (left): the lower face button
    pub primary_touch: bool,
    /// `b/touch` (right) or `y/touch` (left): the upper face button
    pub secondary_touch: bool,
    /// `thumbstick/touch`
    pub thumbstick_touch: bool,
    /// `thumbrest/touch`
    pub thumbrest_touch: bool,
    /// `trigger/proximity`
    pub trigger_proximity: Option<bool>,
    /// `thumb_resting_surfaces/proximity`
    pub thumb_proximity: Option<bool>,
}
impl TouchInput {
    /// Whether the thumb rests on any capacitive surface on top of the controller.
    pub fn thumb_down(&self) -> bool {
        self.primary_touch || self.secondary_touch || self.thumbstick_touch || self.thumbrest_touch
    }
}

/// One hand input, in either of the two input forms or already articulated.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HandInput {
    Joints(XrHandJoints),
    Touch(TouchInput),
    Articulation(HandArticulation),
}
impl HandInput {
    pub fn articulation(&self, side: Side) -> crate::Result<HandArticulation> {
        match self {
            HandInput::Joints(j) => HandArticulation::from_joints(j),
            HandInput::Touch(t) => Ok(HandArticulation::from_touch(t, side)),
            HandInput::Articulation(a) => Ok(*a),
        }
    }
}

/// A long finger (index, middle, ring, little): radians. `splay` is the MCP abduction, positive toward the thumb;
/// `flex` the MCP, PIP and DIP flexion, positive toward the palm (0 = the open-hand reference, straight).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FingerArt {
    pub splay: f32,
    pub flex: [f32; 3],
}
/// The thumb: radians. CMC (thumb base, `thumb_metacarpal`) abduction (away from the palm plane, positive toward
/// the thumb side), flexion (toward the palm) and roll (opposition, positive turns the pad toward the fingers);
/// MCP (`thumb_proximal`) and IP (`thumb_distal`) flexion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ThumbArt {
    pub abduction: f32,
    pub flex: f32,
    pub roll: f32,
    pub mcp: f32,
    pub ip: f32,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HandArticulation {
    pub thumb: ThumbArt,
    /// index, middle, ring, little
    pub fingers: [FingerArt; 4],
}

pub fn deg(v: f32) -> f32 {
    v.to_radians()
}

/// Joint limits of the articulation (radians). AUTHORED values inside the published normal active ranges of motion
/// of the hand (MCP about 0..90 degrees, PIP 0..100+, DIP 0..80, thumb MCP 0..50-60, IP 0..80; for example the
/// AAOS "Joint Motion: Method of Measuring and Recording" tables and Hume et al. 1990, J Hand Surg 15A:240):
/// they keep the drawn hand plausible, they are no measured D2R data.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    pub splay: [f32; 2],
    pub mcp: [f32; 2],
    pub pip: [f32; 2],
    pub dip: [f32; 2],
    pub thumb_abduction: [f32; 2],
    pub thumb_flex: [f32; 2],
    pub thumb_roll: [f32; 2],
    /// The thumb cone: the CMC swing (abduction and flexion together) stays within this angle.
    pub thumb_cone: f32,
    pub thumb_mcp: [f32; 2],
    pub thumb_ip: [f32; 2],
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            splay: [deg(-20.), deg(20.)],
            mcp: [deg(-20.), deg(85.)],
            pip: [deg(0.), deg(110.)],
            dip: [deg(-5.), deg(80.)],
            thumb_abduction: [deg(-15.), deg(60.)],
            thumb_flex: [deg(-20.), deg(55.)],
            thumb_roll: [deg(-30.), deg(50.)],
            thumb_cone: deg(65.),
            thumb_mcp: [deg(-10.), deg(60.)],
            thumb_ip: [deg(-15.), deg(80.)],
        }
    }
}
fn clamp2(v: f32, r: [f32; 2]) -> f32 {
    if v.is_finite() { v.clamp(r[0], r[1]) } else { 0. }
}
impl HandArticulation {
    /// The articulation inside `limits` (non-finite angles become 0).
    pub fn clamped(&self, limits: &Limits) -> Self {
        let mut out = *self;
        for f in &mut out.fingers {
            f.splay = clamp2(f.splay, limits.splay);
            f.flex = [clamp2(f.flex[0], limits.mcp), clamp2(f.flex[1], limits.pip), clamp2(f.flex[2], limits.dip)];
        }
        let t = &mut out.thumb;
        t.abduction = clamp2(t.abduction, limits.thumb_abduction);
        t.flex = clamp2(t.flex, limits.thumb_flex);
        let swing = t.abduction.hypot(t.flex);
        if swing > limits.thumb_cone {
            let k = limits.thumb_cone / swing;
            t.abduction *= k;
            t.flex *= k;
        }
        t.roll = clamp2(t.roll, limits.thumb_roll);
        t.mcp = clamp2(t.mcp, limits.thumb_mcp);
        t.ip = clamp2(t.ip, limits.thumb_ip);
        out
    }
    /// Whether every angle is inside `limits` (with `eps` radians of slack).
    pub fn within(&self, limits: &Limits, eps: f32) -> bool {
        let inside = |v: f32, r: [f32; 2]| v >= r[0] - eps && v <= r[1] + eps;
        self.fingers.iter().all(|f| inside(f.splay, limits.splay) && inside(f.flex[0], limits.mcp) && inside(f.flex[1], limits.pip) && inside(f.flex[2], limits.dip))
            && inside(self.thumb.abduction, limits.thumb_abduction)
            && inside(self.thumb.flex, limits.thumb_flex)
            && self.thumb.abduction.hypot(self.thumb.flex) <= limits.thumb_cone + eps
            && inside(self.thumb.roll, limits.thumb_roll)
            && inside(self.thumb.mcp, limits.thumb_mcp)
            && inside(self.thumb.ip, limits.thumb_ip)
    }
    /// Per-angle linear mix (`w` = 0: self, 1: other).
    pub fn mix(&self, other: &Self, w: f32) -> Self {
        let l = |a: f32, b: f32| a + (b - a) * w;
        let mut out = *self;
        for (o, b) in out.fingers.iter_mut().zip(&other.fingers) {
            o.splay = l(o.splay, b.splay);
            for k in 0..3 {
                o.flex[k] = l(o.flex[k], b.flex[k]);
            }
        }
        let (t, b) = (&mut out.thumb, &other.thumb);
        t.abduction = l(t.abduction, b.abduction);
        t.flex = l(t.flex, b.flex);
        t.roll = l(t.roll, b.roll);
        t.mcp = l(t.mcp, b.mcp);
        t.ip = l(t.ip, b.ip);
        out
    }
    /// All angles in a fixed order (thumb 5, then index..little 4 each).
    pub fn to_vec(&self) -> Vec<f32> {
        let t = &self.thumb;
        let mut v = vec![t.abduction, t.flex, t.roll, t.mcp, t.ip];
        for f in &self.fingers {
            v.extend([f.splay, f.flex[0], f.flex[1], f.flex[2]]);
        }
        v
    }
    pub fn max_abs_diff(&self, other: &Self) -> f32 {
        self.to_vec().iter().zip(other.to_vec()).map(|(a, b)| (a - b).abs()).fold(0., f32::max)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Named poses and the Touch mapping (AUTHORED presets).

/// Curl 0..1 of a long finger to its three flexion angles (MCP, PIP, DIP), AUTHORED: a full curl is a closed fist.
pub fn curl_angles(c: f32) -> [f32; 3] {
    let c = c.clamp(0., 1.);
    [deg(80.) * c, deg(100.) * c, deg(70.) * c]
}
/// Open-hand spread of index, middle, ring and little (splay toward the thumb), AUTHORED.
pub const OPEN_SPLAY_DEG: [f32; 4] = [8., 0., -6., -12.];

/// Thumb presets, AUTHORED (no source data; the drawn hero hand checks them in the approval videos).
pub mod thumb {
    use super::{ThumbArt, deg};
    /// Extended and spread (open hand, thumbs-up).
    pub fn up() -> ThumbArt {
        ThumbArt { abduction: deg(40.), flex: deg(-5.), roll: deg(0.), mcp: deg(0.), ip: deg(0.) }
    }
    /// Resting on the thumbrest (top surface, inner side).
    pub fn rest() -> ThumbArt {
        ThumbArt { abduction: deg(15.), flex: deg(30.), roll: deg(20.), mcp: deg(20.), ip: deg(15.) }
    }
    /// On the thumbstick.
    pub fn stick() -> ThumbArt {
        ThumbArt { abduction: deg(12.), flex: deg(38.), roll: deg(25.), mcp: deg(25.), ip: deg(25.) }
    }
    /// On the lower face button (A or X).
    pub fn primary() -> ThumbArt {
        ThumbArt { abduction: deg(8.), flex: deg(45.), roll: deg(30.), mcp: deg(30.), ip: deg(20.) }
    }
    /// On the upper face button (B or Y).
    pub fn secondary() -> ThumbArt {
        ThumbArt { abduction: deg(14.), flex: deg(40.), roll: deg(30.), mcp: deg(35.), ip: deg(30.) }
    }
    /// Closed over the curled fingers (fist).
    pub fn fist() -> ThumbArt {
        ThumbArt { abduction: deg(5.), flex: deg(50.), roll: deg(40.), mcp: deg(45.), ip: deg(40.) }
    }
}

/// Named whole-hand poses (the synthetic sequences use them by name).
pub fn named(name: &str) -> Option<HandArticulation> {
    let long = |c: [f32; 4], spread: f32| {
        let mut f = [FingerArt::default(); 4];
        for i in 0..4 {
            f[i] = FingerArt { splay: deg(OPEN_SPLAY_DEG[i]) * spread, flex: curl_angles(c[i]) };
        }
        f
    };
    Some(match name {
        "open" => HandArticulation { thumb: thumb::up(), fingers: long([0.; 4], 1.) },
        "relaxed" => HandArticulation { thumb: thumb::rest(), fingers: long([0.25, 0.3, 0.35, 0.4], 0.5) },
        "fist" => HandArticulation { thumb: thumb::fist(), fingers: long([1.; 4], 0.) },
        "point" => HandArticulation { thumb: thumb::fist(), fingers: long([0., 1., 1., 1.], 0.) },
        "thumbs_up" => HandArticulation { thumb: thumb::up(), fingers: long([1.; 4], 0.) },
        _ => return None,
    })
}

impl HandArticulation {
    /// Touch controller to articulation (AUTHORED mapping):
    /// - index: pointing when the trigger is untouched (slightly lifted with proximity but no touch), resting on the
    ///   trigger at 0.3 curl when touched, then curling with `trigger/value` to a full curl;
    /// - middle, ring and little: curl with `squeeze/value` (the one grip value), ring and little a little ahead;
    /// - thumb: on the surface it touches (face buttons, thumbstick, thumbrest), hovering with proximity, else up
    ///   (so squeeze + no thumb touch is a thumbs-up, squeeze + thumb down + no trigger touch is a point).
    pub fn from_touch(t: &TouchInput, _side: Side) -> Self {
        let trig = t.trigger.clamp(0., 1.);
        let index = if trig > 0.01 {
            0.3 + 0.7 * trig
        } else if t.trigger_touch {
            0.3
        } else if t.trigger_proximity == Some(true) {
            0.12
        } else {
            0.
        };
        let g = t.squeeze.clamp(0., 1.);
        let curls = [index, g, (g * 1.05).min(1.), (g * 1.1).min(1.)];
        let mut fingers = [FingerArt::default(); 4];
        for i in 0..4 {
            fingers[i] = FingerArt { splay: deg(OPEN_SPLAY_DEG[i]) * (1. - curls[i]), flex: curl_angles(curls[i]) };
        }
        let thumb = if t.primary_touch {
            thumb::primary()
        } else if t.secondary_touch {
            thumb::secondary()
        } else if t.thumbstick_touch {
            thumb::stick()
        } else if t.thumbrest_touch {
            thumb::rest()
        } else if t.thumb_proximity == Some(true) {
            HandArticulation { thumb: thumb::up(), fingers }.mix(&HandArticulation { thumb: thumb::rest(), fingers }, 0.5).thumb
        } else {
            thumb::up()
        };
        HandArticulation { thumb, fingers }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The canonical hand: the open-hand reference of the joint-pose form, and its forward kinematics.

/// Rotation Ry(y) * Rx(x) * Rz(z).
pub fn yxz(y: f32, x: f32, z: f32) -> Quat {
    Quat::from_rotation_y(y) * Quat::from_rotation_x(x) * Quat::from_rotation_z(z)
}
/// Inverse of [`yxz`]: (y, x, z) of a rotation (x in -90..90 degrees).
pub fn to_yxz(q: Quat) -> (f32, f32, f32) {
    let m = Mat3::from_quat(q.normalize());
    // R = Ry Rx Rz: m12 = -sin x, m02 = sin y cos x, m22 = cos y cos x, m10 = cos x sin z, m11 = cos x cos z.
    let m12 = m.z_axis.y;
    let x = (-m12).clamp(-1., 1.).asin();
    let y = m.z_axis.x.atan2(m.z_axis.z);
    let z = m.x_axis.y.atan2(m.y_axis.y);
    (y, x, z)
}
/// The angle of a rotation about X (its twist about X: exact for pure hinge rotations, any angle in -180..180).
pub fn hinge_x(q: Quat) -> f32 {
    let q = if q.w < 0. { -q } else { q };
    2. * q.x.atan2(q.w)
}
/// The orientation whose +Y is `up` (orthogonalised) and +Z is `back`.
pub fn frame(up: Vec3, back: Vec3) -> Quat {
    let z = back.normalize();
    let y = (up - z * up.dot(z)).normalize();
    let x = y.cross(z);
    Quat::from_mat3(&Mat3::from_cols(x, y, z)).normalize()
}

/// The canonical open hand (metres, wrist space of the OpenXR convention: fingers toward -Z, back of the hand +Y,
/// the right thumb at -X). AUTHORED proportions of an average adult hand; only the joint frames matter for the
/// articulation, the lengths only for the drawn test data.
#[derive(Clone, Debug)]
pub struct CanonicalHand {
    pub side: Side,
    /// Per finger (thumb..little): base (metacarpal joint) position, rest orientation of the metacarpal, bone lengths.
    pub base: [Vec3; 5],
    pub rest: [Quat; 5],
    pub lengths: [[f32; 4]; 5],
}
impl CanonicalHand {
    pub fn new(side: Side) -> Self {
        let s = side.sign();
        // Right hand values; the left hand mirrors X.
        let m = |x: f32, y: f32, z: f32| Vec3::new(x * s, y, z);
        let base = [m(-0.022, -0.012, -0.020), m(-0.012, 0., -0.015), m(0., 0., -0.015), m(0.012, 0., -0.015), m(0.022, -0.002, -0.015)];
        let dirs = [m(-0.62, -0.12, -0.78), m(-0.14, 0., -0.99), m(0., 0., -1.), m(0.12, 0., -0.99), m(0.25, -0.03, -0.97)];
        let lengths = [[0.045, 0.034, 0.028, 0.], [0.068, 0.040, 0.023, 0.020], [0.065, 0.044, 0.027, 0.021], [0.060, 0.041, 0.026, 0.020], [0.055, 0.032, 0.019, 0.018]];
        let palm_centre = base[2] + Vec3::new(0., 0., -0.5 * lengths[2][0]);
        let mut rest = [Quat::IDENTITY; 5];
        for f in 0..5 {
            let back = -dirs[f].normalize();
            let up = if f == 0 { thumb_up(Vec3::Y, -back, palm_centre - base[0]) } else { Vec3::Y };
            rest[f] = frame(up, back);
        }
        Self { side, base, rest, lengths }
    }
    /// The 26 joint poses of `a` in wrist space (wrist at the origin, identity orientation).
    pub fn joints(&self, a: &HandArticulation) -> XrHandJoints {
        self.joints_at(a, Vec3::ZERO, Quat::IDENTITY)
    }
    /// The 26 joint poses of `a` with the wrist at `wrist_p` / `wrist_q` (any base space).
    pub fn joints_at(&self, a: &HandArticulation, wrist_p: Vec3, wrist_q: Quat) -> XrHandJoints {
        let s = self.side.sign();
        let mut j = vec![JointPose::new(Vec3::ZERO, Quat::IDENTITY); JOINT_COUNT];
        let put = |j: &mut Vec<JointPose>, i: usize, p: Vec3, q: Quat| j[i] = JointPose::new(wrist_p + wrist_q * p, wrist_q * q);
        put(&mut j, WRIST, Vec3::ZERO, Quat::IDENTITY);
        // Thumb.
        let t = &a.thumb;
        let ids = Finger::Thumb.xr_joints();
        let l = self.lengths[0];
        let q0 = self.rest[0] * yxz(t.abduction * s, -t.flex, t.roll * s);
        let p0 = self.base[0];
        let p1 = p0 + q0 * Vec3::new(0., 0., -l[0]);
        let q1 = q0 * Quat::from_rotation_x(-t.mcp);
        let p2 = p1 + q1 * Vec3::new(0., 0., -l[1]);
        let q2 = q1 * Quat::from_rotation_x(-t.ip);
        let p3 = p2 + q2 * Vec3::new(0., 0., -l[2]);
        for (i, (p, q)) in ids.iter().zip([(p0, q0), (p1, q1), (p2, q2), (p3, q2)]) {
            put(&mut j, *i, p, q);
        }
        // Long fingers.
        for (k, finger) in Finger::ALL[1..].iter().enumerate() {
            let fa = &a.fingers[k];
            let ids = finger.xr_joints();
            let l = self.lengths[k + 1];
            let qm = self.rest[k + 1];
            let pm = self.base[k + 1];
            let p1 = pm + qm * Vec3::new(0., 0., -l[0]);
            let q1 = qm * yxz(fa.splay * s, -fa.flex[0], 0.);
            let p2 = p1 + q1 * Vec3::new(0., 0., -l[1]);
            let q2 = q1 * Quat::from_rotation_x(-fa.flex[1]);
            let p3 = p2 + q2 * Vec3::new(0., 0., -l[2]);
            let q3 = q2 * Quat::from_rotation_x(-fa.flex[2]);
            let p4 = p3 + q3 * Vec3::new(0., 0., -l[3]);
            for (i, (p, q)) in ids.iter().zip([(pm, qm), (p1, q1), (p2, q2), (p3, q3), (p4, q3)]) {
                put(&mut j, *i, p, q);
            }
        }
        // Palm: centre of the middle metacarpal, oriented as it.
        let mid = Finger::Middle.xr_joints();
        let pm = self.base[2] + self.rest[2] * Vec3::new(0., 0., -0.5 * self.lengths[2][0]);
        let _ = mid;
        put(&mut j, PALM, pm, self.rest[2]);
        XrHandJoints { side: self.side, joints: j }
    }
}

/// The thumb's +Y (its nail direction) at rest: between the back of the hand and the side away from the palm centre,
/// orthogonal to the thumb bone (`along` points toward the tip). The same rule frames the hero thumbs.
pub fn thumb_up(dorsal: Vec3, along: Vec3, to_palm: Vec3) -> Vec3 {
    let a = along.normalize();
    let rej = |v: Vec3| (v - a * v.dot(a)).normalize_or_zero();
    let up = rej(dorsal) + rej(-to_palm);
    let up = rej(up);
    if up.length_squared() > 0.5 { up } else { rej(dorsal) }
}

impl HandArticulation {
    /// Joint poses to articulation, relative to the open-hand reference of the canonical hand: per joint the local
    /// rotation (child relative to parent; the metacarpals relative to the wrist) is compared with the reference
    /// local rotation and decomposed into the articulation angles. Metacarpal motion other than the thumb's is not
    /// used (the hero rigs drive the fingers from the knuckles).
    pub fn from_joints(j: &XrHandJoints) -> crate::Result<Self> {
        crate::need(j.joints.len() == JOINT_COUNT, || format!("hand joints: {} poses, want {JOINT_COUNT}", j.joints.len()))?;
        crate::need(j.joints.iter().all(|p| p.position.iter().chain(&p.orientation).all(|v| v.is_finite())), || "hand joints: nonfinite pose".into())?;
        let s = j.side.sign();
        let c = CanonicalHand::new(j.side);
        let q = |i: usize| j.joints[i].q();
        let wrist = q(WRIST);
        let mut out = HandArticulation::default();
        // Thumb base relative to its rest orientation in wrist space.
        let ids = Finger::Thumb.xr_joints();
        let d0 = c.rest[0].inverse() * (wrist.inverse() * q(ids[0]));
        let (y, x, z) = to_yxz(d0);
        out.thumb.abduction = y * s;
        out.thumb.flex = -x;
        out.thumb.roll = z * s;
        out.thumb.mcp = -hinge_x(q(ids[0]).inverse() * q(ids[1]));
        out.thumb.ip = -hinge_x(q(ids[1]).inverse() * q(ids[2]));
        for (k, finger) in Finger::ALL[1..].iter().enumerate() {
            let ids = finger.xr_joints();
            let (y, x, _) = to_yxz(q(ids[0]).inverse() * q(ids[1]));
            let f = &mut out.fingers[k];
            f.splay = y * s;
            f.flex[0] = -x;
            f.flex[1] = -hinge_x(q(ids[1]).inverse() * q(ids[2]));
            f.flex[2] = -hinge_x(q(ids[2]).inverse() * q(ids[3]));
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Sequences (test data and, later, recordings).

/// A keyed hand sequence (`data/hand_sequences.json`): keys hold a named pose, explicit angles (degrees) or a
/// Touch state; frames between keys interpolate the articulation linearly.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HandSequence {
    pub name: String,
    pub label: String,
    /// "articulation", "touch" or "joints" (the joint-pose form, made from the articulation by the canonical hand).
    pub form: String,
    pub keys: Vec<HandKey>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HandKey {
    pub t: f32,
    #[serde(default)]
    pub pose: Option<String>,
    /// Degrees: thumb [abduction, flex, roll, mcp, ip].
    #[serde(default)]
    pub thumb: Option<[f32; 5]>,
    /// Degrees: per long finger [splay, mcp, pip, dip].
    #[serde(default)]
    pub fingers: Option<[[f32; 4]; 4]>,
    /// Curl 0..1 per long finger (overrides `fingers`).
    #[serde(default)]
    pub curl: Option<[f32; 4]>,
    #[serde(default)]
    pub touch: Option<TouchInput>,
}
impl HandKey {
    pub fn articulation(&self, side: Side) -> crate::Result<HandArticulation> {
        if let Some(t) = &self.touch {
            return Ok(HandArticulation::from_touch(t, side));
        }
        let mut a = match &self.pose {
            Some(p) => named(p).ok_or_else(|| crate::Error::Invalid(format!("unknown hand pose {p}")))?,
            None => named("open").unwrap(),
        };
        if let Some([ab, fl, ro, mcp, ip]) = self.thumb {
            a.thumb = ThumbArt { abduction: deg(ab), flex: deg(fl), roll: deg(ro), mcp: deg(mcp), ip: deg(ip) };
        }
        if let Some(f) = self.fingers {
            for k in 0..4 {
                a.fingers[k] = FingerArt { splay: deg(f[k][0]), flex: [deg(f[k][1]), deg(f[k][2]), deg(f[k][3])] };
            }
        }
        if let Some(c) = self.curl {
            for k in 0..4 {
                a.fingers[k].flex = curl_angles(c[k]);
            }
        }
        Ok(a)
    }
}
impl HandSequence {
    pub fn duration(&self) -> f32 {
        self.keys.last().map_or(0., |k| k.t)
    }
    /// The input of this sequence at `t` seconds (clamped to the keys) for `side`, in its own form.
    pub fn input(&self, side: Side, t: f32) -> crate::Result<HandInput> {
        let a = self.articulation(side, t)?;
        Ok(match self.form.as_str() {
            "joints" => HandInput::Joints(CanonicalHand::new(side).joints(&a)),
            _ => HandInput::Articulation(a),
        })
    }
    /// The articulation at `t` (keys interpolated; a Touch key is articulated first, then interpolated).
    pub fn articulation(&self, side: Side, t: f32) -> crate::Result<HandArticulation> {
        crate::need(!self.keys.is_empty(), || format!("sequence {}: no keys", self.name))?;
        let k = self.keys.partition_point(|k| k.t <= t);
        if k == 0 {
            return self.keys[0].articulation(side);
        }
        if k >= self.keys.len() {
            return self.keys[self.keys.len() - 1].articulation(side);
        }
        let (a, b) = (&self.keys[k - 1], &self.keys[k]);
        let w = if b.t > a.t { (t - a.t) / (b.t - a.t) } else { 1. };
        let w = w * w * (3. - 2. * w);
        Ok(a.articulation(side)?.mix(&b.articulation(side)?, w))
    }
}
