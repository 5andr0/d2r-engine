//! The VR layer on a sampled pose: arm IK, then finger retargeting, applied to the local matrices
//! after clip sampling and before `build_pose` (skinning), the place where the run + cast upper-body layer
//! (d2r-render-actor runcast) mixes its locals.
//!
//! - Retargeting: per driven finger joint, local rotation = reference x (C D C^-1), where D is the canonical
//!   rotation of the articulation (OpenXR joint axes), C the joint's canonical frame in its local axes (rig.rs:
//!   the per-class axis correction) and the reference the bind local rotation with the bind flexion removed (the
//!   open, straight hand of the OpenXR convention). The articulation is clamped to the joint limits first.
//! - Weapon grip: with an item in that hand the clip's grip pose holds it. The thumb always keeps the clip pose;
//!   the other fingers follow the input only with [`LayerOptions::free_fingers`] (user decision, VR plan).
//! - Mixing: per joint the rotation slerps from the clip local toward the layer local by the layer weight (the fade
//!   of [`Fade`]: 150 ms smoothstep, the runcast fade); translation and scale stay the clip's.
//! - Only the arm chains (upper arm, forearm, wrist) and the driven finger joints are written; everything else
//!   (body, legs, twist helpers, weapon attachments) keeps its local and follows through the hierarchy.

use crate::census::mat;
use crate::hand::{Finger, HandArticulation, Limits, Side, yxz};
use crate::ik::{ArmChain, ArmLimits, ArmTarget, align};
use crate::rig::{HandRig, HeroRig, bind_local_rotation};
use d2r_animation::{Matrix, Skeleton};
use glam::{Mat3, Mat4, Quat, Vec3};

/// The approved fade length of the run + cast layer (runcast `FADE`, 150 ms).
pub const FADE: f32 = 0.15;
pub fn smooth(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}
/// A layer weight that fades in and out over [`FADE`] seconds with a smoothstep; a new start during a fade-out
/// continues from the weight reached (the runcast rule).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fade {
    /// Linear progress 0..1.
    pub x: f32,
}
impl Fade {
    pub fn step(&mut self, on: bool, dt: f32) -> f32 {
        let d = if FADE > 0. { dt.max(0.) / FADE } else { 1. };
        self.x = if on { (self.x + d).min(1.) } else { (self.x - d).max(0.) };
        self.weight()
    }
    pub fn weight(&self) -> f32 {
        smooth(self.x)
    }
}

/// What drives one hand this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SideDrive {
    /// Finger articulation and its layer weight.
    pub hand: Option<(HandArticulation, f32)>,
    /// Arm target (skeleton space) and its layer weight.
    pub arm: Option<(ArmTarget, f32)>,
    /// A weapon or shield is in this hand.
    pub held: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LayerFrame {
    /// Indexed by `Side::index` (left, right).
    pub sides: [Option<SideDrive>; 2],
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerOptions {
    pub limits: Limits,
    pub arm_limits: ArmLimits,
    /// With an item held, the fingers other than the thumb still follow the input.
    pub free_fingers: bool,
}
impl Default for LayerOptions {
    fn default() -> Self {
        Self { limits: Limits::default(), arm_limits: ArmLimits::default(), free_fingers: false }
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SideReport {
    pub reached: Option<bool>,
    pub miss: f32,
    pub elbow_flex: f32,
    /// Angle between the solved and the requested hand rotation (radians, the wrist limit).
    pub wrist_miss: f32,
    /// The articulation after the limits.
    pub applied: Option<HandArticulation>,
    /// Weights used: thumb, other fingers.
    pub weights: [f32; 2],
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayerReport {
    pub sides: [SideReport; 2],
}

/// The canonical rotation of driven joint `k` of a finger for an articulation (OpenXR joint axes).
pub fn canonical(f: Finger, k: usize, a: &HandArticulation, side: Side) -> Quat {
    let s = side.sign();
    if f == Finger::Thumb {
        let t = &a.thumb;
        match k {
            0 => yxz(t.abduction * s, -t.flex, t.roll * s),
            1 => Quat::from_rotation_x(-t.mcp),
            _ => Quat::from_rotation_x(-t.ip),
        }
    } else {
        let fa = &a.fingers[f.index() - 1];
        match k {
            0 => yxz(fa.splay * s, -fa.flex[0], 0.),
            1 => Quat::from_rotation_x(-fa.flex[1]),
            _ => Quat::from_rotation_x(-fa.flex[2]),
        }
    }
}
fn conj(c: &Mat3, d: Quat) -> Quat {
    let cq = Quat::from_mat3(c).normalize();
    (cq * d * cq.inverse()).normalize()
}
/// The retargeted local rotation of driven joint `k` of finger rig `f`.
pub fn finger_local(s: &Skeleton, hand: &HandRig, fi: usize, k: usize, a: &HandArticulation) -> Quat {
    let f = &hand.fingers[fi];
    let j = f.joints[k];
    let c = &f.frames[k];
    // The open-hand reference relative to the bind (rig.rs `FingerRig::reference`), then the articulation.
    let d = conj(c, f.reference[k] * canonical(f.finger, k, a, hand.side));
    (bind_local_rotation(s, j) * d).normalize()
}

fn set_rotation(m: &Matrix, r: Quat, w: f32) -> Matrix {
    let (sc, r0, t) = mat(m).to_scale_rotation_translation();
    let r = if w >= 1. { r } else { r0.normalize().slerp(r, w.max(0.)) };
    Mat4::from_scale_rotation_translation(sc, r.normalize(), t).to_cols_array()
}
fn mix_matrix(a: &Matrix, b: &Mat4, w: f32) -> Matrix {
    if w <= 0. {
        return *a;
    }
    let (sa, ra, ta) = mat(a).to_scale_rotation_translation();
    let (_, rb, _) = b.to_scale_rotation_translation();
    let r = if w >= 1. { rb } else { ra.slerp(rb, w) };
    Mat4::from_scale_rotation_translation(sa, r.normalize(), ta).to_cols_array()
}

/// World matrices (column form) of row-form locals.
pub fn world_of(s: &Skeleton, local: &[Matrix]) -> Vec<Mat4> {
    let parents: Vec<i32> = s.bones.iter().map(|b| b.parent).collect();
    let l: Vec<Mat4> = local.iter().map(mat).collect();
    crate::census::compose_world(&parents, &l)
}

/// The arm chain of a hand rig for the IK solver.
pub fn arm_chain(s: &Skeleton, h: &HandRig) -> ArmChain {
    let bw = |i: usize| crate::rig::bind_world_of(s, i);
    let rot = |m: Mat4| m.to_scale_rotation_translation().1.normalize();
    let (pu, pf, pw) = (bw(h.arm.upper).w_axis.truncate(), bw(h.arm.fore).w_axis.truncate(), bw(h.arm.wrist).w_axis.truncate());
    let rest_dir_in_clavicle = match h.arm.clavicle {
        Some(c) => (rot(bw(c)).inverse() * (pf - pu)).normalize(),
        None => Vec3::X,
    };
    // Hinge fallback: perpendicular to the forearm and the back of the hand (the elbow bends toward the palm side
    // of a T-posed arm with the palm down); the solver prefers the pose's own bend.
    let fore_dir = (pw - pf).normalize();
    let dorsal_world = rot(bw(h.arm.wrist)) * h.dorsal_local;
    let hinge = fore_dir.cross(dorsal_world);
    let hinge = if hinge.length_squared() > 1e-8 { hinge.normalize() } else { fore_dir.any_orthonormal_vector() };
    ArmChain {
        upper: h.arm.upper,
        fore: h.arm.fore,
        wrist: h.arm.wrist,
        clavicle: h.arm.clavicle,
        rest_dir_in_clavicle,
        hand_forward: h.forward_local,
        hinge_in_fore: (rot(bw(h.arm.fore)).inverse() * hinge).normalize(),
        neutral_wrist: (rot(bw(h.arm.fore)).inverse() * rot(bw(h.arm.wrist))).normalize(),
        hand_dorsal: h.dorsal_local,
        // Pronation turns the palm toward the little finger: about the forearm axis that is a negative rotation for
        // the right hand (the OpenXR right hand has the little finger at +X) and a positive one for the left.
        pronation_sense: -h.side.sign(),
    }
}

/// Apply the layer to sampled locals (row form) in place.
pub fn apply(s: &Skeleton, rig: &HeroRig, local: &mut [Matrix], frame: &LayerFrame, opts: &LayerOptions) -> crate::Result<LayerReport> {
    crate::need(local.len() == s.bones.len(), || format!("xr layer: {} locals for {} bones", local.len(), s.bones.len()))?;
    let parents: Vec<i32> = s.bones.iter().map(|b| b.parent).collect();
    let mut report = LayerReport::default();
    // Arms first (they move the hands the fingers hang on).
    for side in Side::BOTH {
        let (Some(drive), Some(h)) = (frame.sides[side.index()], rig.hand(side)) else { continue };
        let Some((target, w)) = drive.arm else { continue };
        if w <= 0. {
            continue;
        }
        let world = world_of(s, local);
        let chain = arm_chain(s, h);
        let r = crate::ik::solve(&world, &parents, &chain, &target, &opts.arm_limits, -rig.up)?;
        let rep = &mut report.sides[side.index()];
        rep.reached = Some(r.reached);
        rep.miss = r.miss;
        rep.elbow_flex = r.elbow_flex;
        rep.wrist_miss = r.wrist_miss;
        for (j, m) in [(h.arm.upper, r.upper), (h.arm.fore, r.fore), (h.arm.wrist, r.wrist)] {
            local[j] = if w >= 1. { mix_full(&local[j], &m) } else { mix_matrix(&local[j], &m, w) };
        }
    }
    // Fingers.
    for side in Side::BOTH {
        let (Some(drive), Some(h)) = (frame.sides[side.index()], rig.hand(side)) else { continue };
        let Some((art, w)) = drive.hand else { continue };
        let a = art.clamped(&opts.limits);
        let (wt, wf) = if drive.held { (0., if opts.free_fingers { w } else { 0. }) } else { (w, w) };
        let rep = &mut report.sides[side.index()];
        rep.applied = Some(a);
        rep.weights = [wt, wf];
        for (fi, f) in h.fingers.iter().enumerate() {
            let wk = if f.finger == Finger::Thumb { wt } else { wf };
            if wk <= 0. {
                continue;
            }
            for k in 0..f.joints.len().min(3) {
                let j = f.joints[k];
                local[j] = set_rotation(&local[j], finger_local(s, h, fi, k, &a), wk);
            }
        }
    }
    Ok(report)
}
/// Rotation from the solved local, translation and scale from the clip (the solver keeps both; this drops the
/// rounding of the matrix products).
fn mix_full(a: &Matrix, b: &Mat4) -> Matrix {
    mix_matrix(a, b, 1.)
}

/// The hero body frame of a pose (skeleton space): right (from the left to the right upper arm), forward
/// (up x right... chosen so that (right, forward, up) is right-handed) and up; plus the shoulder (upper-arm joint)
/// positions and the bind arm lengths (upper arm + forearm) per side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyFrame {
    pub right: Vec3,
    pub forward: Vec3,
    pub up: Vec3,
    pub shoulder: [Vec3; 2],
    pub arm_len: [f32; 2],
}
pub fn body_frame(s: &Skeleton, rig: &HeroRig, world: &[Mat4]) -> crate::Result<BodyFrame> {
    let (Some(l), Some(r)) = (rig.hand(Side::Left), rig.hand(Side::Right)) else {
        return Err(crate::Error::Invalid("body frame: both arms needed".into()));
    };
    let p = |i: usize| world[i].w_axis.truncate();
    let up = rig.up;
    let right = p(r.arm.upper) - p(l.arm.upper);
    let right = (right - up * right.dot(up)).normalize();
    let forward = up.cross(right).normalize() * rig.forward_sign;
    let bp = |i: usize| crate::rig::bind_world_of(s, i).w_axis.truncate();
    let len = |h: &HandRig| (bp(h.arm.fore) - bp(h.arm.upper)).length() + (bp(h.arm.wrist) - bp(h.arm.fore)).length();
    Ok(BodyFrame { right, forward, up, shoulder: [p(l.arm.upper), p(r.arm.upper)], arm_len: [len(l), len(r)] })
}
impl BodyFrame {
    /// A body-frame vector (x right, y forward, z up) of the right arm in skeleton space; the left arm mirrors x.
    pub fn dir(&self, side: Side, v: Vec3) -> Vec3 {
        self.right * (v.x * side.sign()) + self.forward * v.y + self.up * v.z
    }
    /// An arm-path key to a skeleton-space target for `side`: wrist position and the wrist world rotation that turns
    /// the hand's forward axis to `fingers` and its back to `-palm`.
    pub fn target(&self, h: &HandRig, at: Vec3, fingers: Vec3, palm: Vec3) -> ArmTarget {
        let i = h.side.index();
        let position = self.shoulder[i] + self.dir(h.side, at) * self.arm_len[i];
        let f = self.dir(h.side, fingers).normalize();
        let back = -self.dir(h.side, palm).normalize();
        let rotation = align(h.forward_local, h.dorsal_local, f, back);
        ArmTarget { position, rotation: Some(rotation), pole: None }
    }
}
