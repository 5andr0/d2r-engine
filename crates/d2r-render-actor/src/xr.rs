//! The VR hand, finger and arm layer (`d2r_xr_rig`) on the player actors.
//!
//! The layer runs in `map_actor::pose_key_parts` after the base pose (plain, crossfade or run + cast) and the
//! equipment layer, on the local matrices before the world build and skinning ([`apply_pose`]). The pose key
//! carries it as [`XrKey`] (exact bits, so the skin cache and the skin worker see every change). No OpenXR here:
//! phase 2 drives it from the offline harness; the OpenXR session (phase 3) will fill the same key.
//!
//! vrphase3 1212 (phase 3): the key also carries the controller grip poses (skeleton space; the arm target follows
//! the controller through `d2r_xr_rig::first_person::grip_target_axes`) and the hidden head of the first-person
//! camera ([`XrKey::hide_head`]). [`key_from_input`] turns one OpenXR input frame into the key;
//! [`first_person_view`] gives the eye point the camera anchors on.
//!
//! The CPU tests of phases 1 to 3 live here so the `t-render` test build (d2r-render-actor lib tests) runs them
//! with the installed game files.

pub use d2r_xr_rig as rig;
/// vrphase3 1212: the VR session layer (stereo math, input frames, replay; the live OpenXR session behind its feature).
pub use d2r_xr as session;
use crate::{Error, Result};
use d2r_xr_rig::hand::{FingerArt, HandArticulation, Side, ThumbArt};
use d2r_xr_rig::layer::{self, LayerFrame, LayerOptions, SideDrive};
use d2r_xr_rig::first_person;
use d2r_xr_rig::rig::HeroRig;
use glam::{Mat4, Vec3};
use std::sync::{Arc, Mutex};

/// One hand of the VR layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct XrSide {
    /// Finger articulation and its layer weight.
    pub hand: Option<(HandArticulation, f32)>,
    /// Arm target in the hero body frame (`d2r_xr_rig::ik::ArmPath` convention: wrist position from the shoulder
    /// in arm lengths, finger direction, palm normal; x right, y forward, z up; the left arm mirrors x) and weight.
    pub arm: Option<([f32; 3], [f32; 3], [f32; 3], f32)>,
    /// A weapon or shield is in this hand (weapon-grip rule).
    pub held: bool,
    /// vrphase3 1212: the controller grip in skeleton space (grip position, finger direction, palm normal) and its
    /// weight; it replaces `arm` when both are set.
    pub grip: Option<([f32; 3], [f32; 3], [f32; 3], f32)>,
}
/// The VR layer of a pose ([`crate::map_actor::PoseKey::xr`]); sides indexed left, right.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct XrKey {
    pub sides: [Option<XrSide>; 2],
    /// With an item held, the fingers other than the thumb follow the input.
    pub free_fingers: bool,
    /// vrphase3 1212: the first-person camera hides the hero's head ([`first_person::collapse_head`]).
    pub hide_head: bool,
}
const SIDE_WORDS: usize = 47;
impl XrKey {
    /// Exact bits (fixed layout: flags (free fingers 1, hidden head 2), then per side 47 words).
    pub fn bits(&self) -> Vec<u32> {
        let mut b = vec![self.free_fingers as u32 | (self.hide_head as u32) << 1];
        for s in &self.sides {
            let mut w = vec![0u32; SIDE_WORDS];
            if let Some(s) = s {
                w[0] = 1;
                if let Some((a, wt)) = &s.hand {
                    w[1] = 1;
                    for (k, v) in a.to_vec().into_iter().enumerate() {
                        w[2 + k] = v.to_bits();
                    }
                    w[23] = wt.to_bits();
                }
                if let Some((at, fi, pa, wt)) = &s.arm {
                    w[24] = 1;
                    for (k, v) in at.iter().chain(fi).chain(pa).enumerate() {
                        w[25 + k] = v.to_bits();
                    }
                    w[34] = wt.to_bits();
                }
                w[35] = s.held as u32;
                if let Some((at, fi, pa, wt)) = &s.grip {
                    w[36] = 1;
                    for (k, v) in at.iter().chain(fi).chain(pa).enumerate() {
                        w[37 + k] = v.to_bits();
                    }
                    w[46] = wt.to_bits();
                }
            }
            b.extend(w);
        }
        b
    }
    pub fn from_bits(b: &[u32]) -> Self {
        let f = |x: u32| f32::from_bits(x);
        let flags = b.first().copied().unwrap_or(0);
        let mut k = XrKey { free_fingers: flags & 1 != 0, hide_head: flags & 2 != 0, ..Default::default() };
        for side in 0..2 {
            let Some(w) = b.get(1 + side * SIDE_WORDS..1 + (side + 1) * SIDE_WORDS) else { continue };
            if w[0] == 0 {
                continue;
            }
            let hand = (w[1] != 0).then(|| {
                let v: Vec<f32> = w[2..23].iter().map(|&x| f(x)).collect();
                let mut a = HandArticulation { thumb: ThumbArt { abduction: v[0], flex: v[1], roll: v[2], mcp: v[3], ip: v[4] }, ..Default::default() };
                for i in 0..4 {
                    a.fingers[i] = FingerArt { splay: v[5 + 4 * i], flex: [v[6 + 4 * i], v[7 + 4 * i], v[8 + 4 * i]] };
                }
                (a, f(w[23]))
            });
            let arm = (w[24] != 0).then(|| {
                let v: Vec<f32> = w[25..34].iter().map(|&x| f(x)).collect();
                ([v[0], v[1], v[2]], [v[3], v[4], v[5]], [v[6], v[7], v[8]], f(w[34]))
            });
            let grip = (w[36] != 0).then(|| {
                let v: Vec<f32> = w[37..46].iter().map(|&x| f(x)).collect();
                ([v[0], v[1], v[2]], [v[3], v[4], v[5]], [v[6], v[7], v[8]], f(w[46]))
            });
            k.sides[side] = Some(XrSide { hand, arm, held: w[35] != 0, grip });
        }
        k
    }
}

/// Classified rigs by skeleton name and bone count (classification reads names and the bind geometry once).
static RIGS: Mutex<Vec<(String, usize, Arc<HeroRig>)>> = Mutex::new(Vec::new());
pub fn rig(s: &d2r_animation::Skeleton) -> Result<Arc<HeroRig>> {
    let mut rigs = RIGS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, _, r)) = rigs.iter().find(|(n, c, _)| *n == s.name && *c == s.bones.len()) {
        return Ok(r.clone());
    }
    let r = Arc::new(HeroRig::classify(s).map_err(|e| Error::Invalid(format!("xr rig {}: {e}", s.name)))?);
    rigs.push((s.name.clone(), s.bones.len(), r.clone()));
    Ok(r)
}

/// The layer frame of a key on a pose's locals (arm targets resolved in the pose's own body frame).
pub fn frame(s: &d2r_animation::Skeleton, rig: &HeroRig, local: &[d2r_animation::Matrix], key: &XrKey) -> Result<LayerFrame> {
    let body = if key.sides.iter().flatten().any(|x| x.arm.is_some()) {
        Some(layer::body_frame(s, rig, &layer::world_of(s, local)).map_err(|e| Error::Invalid(format!("xr: {e}")))?)
    } else {
        None
    };
    let mut f = LayerFrame::default();
    for side in Side::BOTH {
        let (Some(x), Some(h)) = (key.sides[side.index()], rig.hand(side)) else { continue };
        let arm = match (x.grip, x.arm, &body) {
            (Some((at, fi, pa, w)), _, _) => Some((first_person::grip_target_axes(s, h, Vec3::from_array(at), Vec3::from_array(fi), Vec3::from_array(pa)), w)),
            (None, Some((at, fi, pa, w)), Some(b)) => Some((b.target(h, Vec3::from_array(at), Vec3::from_array(fi), Vec3::from_array(pa)), w)),
            _ => None,
        };
        f.sides[side.index()] = Some(SideDrive { hand: x.hand, arm, held: x.held });
    }
    Ok(f)
}

/// The VR layer on a built pose: its locals changed by the layer, then the world and skin rebuilt.
pub fn apply_pose(s: &d2r_animation::Skeleton, pose: d2r_animation::Pose, key: &XrKey) -> Result<d2r_animation::Pose> {
    let rig = rig(s)?;
    let mut local = pose.local;
    let frame = frame(s, &rig, &local, key)?;
    let opts = LayerOptions { free_fingers: key.free_fingers, ..Default::default() };
    layer::apply(s, &rig, &mut local, &frame, &opts).map_err(|e| Error::Invalid(format!("xr: {e}")))?;
    if key.hide_head {
        let head = first_person::head_joint(s, &rig).ok_or_else(|| Error::Invalid(format!("xr: no head joint in {}", s.name)))?;
        first_person::collapse_head(&mut local, head);
    }
    let parents: Vec<i32> = s.bones.iter().map(|b| b.parent).collect();
    let inverse: Vec<d2r_animation::Matrix> = s.bones.iter().map(|b| b.inverse).collect();
    Ok(d2r_animation::build_pose(&parents, &inverse, &local)?)
}

/// The first-person facts of a posed hero (skeleton space): the head joint, the eye point and the body frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FirstPerson {
    pub head: usize,
    pub eye: Vec3,
    pub right: Vec3,
    pub forward: Vec3,
    pub up: Vec3,
    /// Mean arm length (upper arm + forearm) of the two arms.
    pub arm_len: f32,
}
/// [`FirstPerson`] of a pose given by its skeleton-space world matrices (the head joint keeps its position when
/// the head is hidden, so a pose with the layer gives the same eye).
pub fn first_person_view(s: &d2r_animation::Skeleton, rig: &HeroRig, world: &[Mat4]) -> Result<FirstPerson> {
    let head = first_person::head_joint(s, rig).ok_or_else(|| Error::Invalid(format!("xr: no head joint in {}", s.name)))?;
    let b = layer::body_frame(s, rig, world).map_err(|e| Error::Invalid(format!("xr: {e}")))?;
    let arm_len = 0.5 * (b.arm_len[0] + b.arm_len[1]);
    Ok(FirstPerson { head, eye: first_person::eye_point(world, head, b.up, b.forward, arm_len), right: b.right, forward: b.forward, up: b.up, arm_len })
}

/// How [`key_from_input`] drives the layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputDrive {
    /// Items in the hero's left and right hand (weapon-grip rule: the thumb keeps the grip).
    pub held: [bool; 2],
    /// With an item held, the fingers other than the thumb follow the Touch input.
    pub free_fingers: bool,
    /// Layer weights of the fingers and of the arm (controller grip).
    pub hand_weight: f32,
    pub arm_weight: f32,
    pub hide_head: bool,
}
impl Default for InputDrive {
    fn default() -> Self {
        InputDrive { held: [false; 2], free_fingers: true, hand_weight: 1., arm_weight: 1., hide_head: true }
    }
}
/// The layer key of one input frame. `anchor` maps tracking space to the world, `skeleton_from_world` is the inverse
/// of the hero's actor world matrix. The grips go to skeleton space as directions (a mirroring actor matrix keeps
/// them valid); each controller drives the hero hand on the same side of the world (`mirrored`: the actor matrix
/// mirrors, so the hero's left hand appears on the world's right).
pub fn key_from_input(input: &d2r_xr::input::XrInputFrame, anchor: &d2r_xr::math::Anchor, skeleton_from_world: Mat4, drive: &InputDrive) -> XrKey {
    let mirrored = skeleton_from_world.determinant() < 0.;
    let mut key = XrKey { free_fingers: drive.free_fingers, hide_head: drive.hide_head, ..Default::default() };
    for hero in Side::BOTH {
        let user = if mirrored { if hero == Side::Left { Side::Right } else { Side::Left } } else { hero };
        let c = &input.hands[user.index()];
        let grip = c.grip.map(|g| {
            let (p, q) = anchor.pose(&g);
            let (fingers, palm) = first_person::grip_axes(user, q);
            let p = skeleton_from_world.transform_point3(p);
            let fi = skeleton_from_world.transform_vector3(fingers).normalize_or_zero();
            let pa = skeleton_from_world.transform_vector3(palm).normalize_or_zero();
            (p.to_array(), fi.to_array(), pa.to_array(), drive.arm_weight)
        });
        key.sides[hero.index()] = Some(XrSide { hand: Some((c.articulation(hero), drive.hand_weight)), arm: None, held: drive.held[hero.index()], grip });
    }
    key
}

#[cfg(test)]
mod tests {
    use d2r_xr_rig::data;
    use d2r_xr_rig::hand::{CanonicalHand, FingerArt, HandArticulation, HandInput, Limits, Side, ThumbArt, TouchInput, deg, named};

    fn lcg(seed: &mut u64) -> f32 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((*seed >> 40) as f32) / ((1u64 << 24) as f32)
    }
    fn random_art(seed: &mut u64, l: &Limits) -> HandArticulation {
        let mut r = |a: [f32; 2]| a[0] + (a[1] - a[0]) * lcg(seed);
        let mut a = HandArticulation::default();
        for f in &mut a.fingers {
            *f = FingerArt { splay: r(l.splay), flex: [r(l.mcp), r(l.pip), r(l.dip)] };
        }
        a.thumb = ThumbArt { abduction: r(l.thumb_abduction), flex: r(l.thumb_flex), roll: r(l.thumb_roll), mcp: r(l.thumb_mcp), ip: r(l.thumb_ip) };
        a.clamped(l)
    }

    /// Mapping round trip of the joint-pose form: articulation -> 26 OpenXR joint poses (canonical hand, arbitrary
    /// wrist placement) -> articulation, both hands, the named poses, every sequence key and 500 random poses inside
    /// the limits (the Euler decomposition is exact inside them).
    #[test]
    fn xr_joint_pose_round_trip() {
        let l = Limits::default();
        let mut seed = 1212u64;
        let mut arts: Vec<HandArticulation> = ["open", "relaxed", "fist", "point", "thumbs_up"].iter().map(|n| named(n).unwrap()).collect();
        for s in data::hand_sequences().unwrap() {
            for k in &s.keys {
                arts.push(k.articulation(Side::Right).unwrap());
            }
        }
        for _ in 0..500 {
            arts.push(random_art(&mut seed, &l));
        }
        let mut worst = 0f32;
        for side in Side::BOTH {
            let c = CanonicalHand::new(side);
            for (i, a) in arts.iter().enumerate() {
                let a = a.clamped(&l);
                let wq = glam::Quat::from_euler(glam::EulerRot::XYZ, 0.3 * i as f32, -0.7, 1.1 + 0.01 * i as f32);
                let j = c.joints_at(&a, glam::Vec3::new(0.2, 1.4, -0.3), wq);
                let back = HandInput::Joints(j).articulation(side).unwrap();
                let e = a.max_abs_diff(&back);
                worst = worst.max(e);
                assert!(e < deg(0.05), "{side:?} pose {i}: round trip error {:.4} deg\n{a:?}\n{back:?}", e.to_degrees());
            }
        }
        println!("xr round trip: {} poses x 2 hands, worst {:.5} deg", arts.len(), worst.to_degrees());
    }

    /// Limits: clamping puts any articulation inside the limits (thumb cone included), leaves one already inside
    /// unchanged and turns non-finite angles into 0.
    #[test]
    fn xr_limits() {
        let l = Limits::default();
        let mut seed = 7u64;
        for _ in 0..500 {
            let mut a = HandArticulation::default();
            let mut vals = [0f32; 21];
            for v in &mut vals {
                *v = (lcg(&mut seed) - 0.5) * 8.;
            }
            for (k, f) in a.fingers.iter_mut().enumerate() {
                *f = FingerArt { splay: vals[4 * k], flex: [vals[4 * k + 1], vals[4 * k + 2], vals[4 * k + 3]] };
            }
            a.thumb = ThumbArt { abduction: vals[16], flex: vals[17], roll: vals[18], mcp: vals[19], ip: vals[20] };
            let c = a.clamped(&l);
            assert!(c.within(&l, 1e-5), "{c:?}");
            assert!(c.clamped(&l).max_abs_diff(&c) < 1e-6);
            let inside = random_art(&mut seed, &l);
            assert!(inside.clamped(&l).max_abs_diff(&inside) < 1e-6);
        }
        let mut nan = HandArticulation::default();
        nan.fingers[2].flex[1] = f32::NAN;
        nan.thumb.roll = f32::INFINITY;
        let c = nan.clamped(&l);
        assert_eq!((c.fingers[2].flex[1], c.thumb.roll), (0., 0.));
        println!("xr limits: 1000 random poses clamped inside, idempotent; non-finite -> 0");
    }

    /// Touch form: the documented curl rules (index from trigger touch/value, the others from the one grip value,
    /// thumb from the capacitive surfaces) and every Touch key of the sequences inside the limits.
    #[test]
    fn xr_touch_mapping() {
        let l = Limits::default();
        let idle = HandArticulation::from_touch(&TouchInput { thumbrest_touch: true, ..Default::default() }, Side::Right);
        assert_eq!(idle.fingers[0].flex, [0.; 3], "index points when the trigger is not touched");
        let rest = HandArticulation::from_touch(&TouchInput { thumbrest_touch: true, trigger_touch: true, ..Default::default() }, Side::Right);
        assert!(rest.fingers[0].flex[0] > 0. && rest.fingers[0].flex[0] < deg(40.), "index rests on the trigger");
        let pull = HandArticulation::from_touch(&TouchInput { trigger_touch: true, trigger: 1., squeeze: 1., ..Default::default() }, Side::Right);
        assert!(pull.fingers.iter().all(|f| f.flex[0] >= deg(79.)), "full trigger + grip curls all four fingers");
        assert!(pull.thumb.abduction > idle.thumb.abduction, "no thumb touch: thumb up (thumbs-up)");
        let grip_only = HandArticulation::from_touch(&TouchInput { thumbrest_touch: true, squeeze: 0.5, ..Default::default() }, Side::Right);
        assert!(grip_only.fingers[1].flex[0] > 0. && grip_only.fingers[0].flex[0] == 0., "grip drives middle/ring/little only");
        for s in data::hand_sequences().unwrap().iter().filter(|s| s.form == "touch") {
            for k in &s.keys {
                assert!(k.articulation(Side::Left).unwrap().within(&l, 1e-5), "{} key {}", s.name, k.t);
            }
        }
        println!("xr touch: index/grip/thumb rules hold; touch keys inside the limits");
    }

    /// The test data parses and every arm path and hand sequence has keys in time order.
    #[test]
    fn xr_test_data() {
        let seqs = data::hand_sequences().unwrap();
        let paths = data::arm_paths().unwrap();
        for s in &seqs {
            assert!(s.keys.windows(2).all(|w| w[0].t < w[1].t), "{}", s.name);
            assert!(s.duration() >= 2., "{} too short for a video", s.name);
        }
        for p in &paths {
            assert!(p.keys.windows(2).all(|w| w[0].t < w[1].t), "{}", p.name);
        }
        for want in ["open_fist", "point", "thumbs_up", "finger_sweep", "touch"] {
            assert!(seqs.iter().any(|s| s.name == want), "{want}");
        }
        for want in ["reach_forward", "reach_up", "cross_body", "unreachable"] {
            assert!(paths.iter().any(|p| p.name == want), "{want}");
        }
        println!("xr data: {} hand sequences, {} arm paths", seqs.len(), paths.len());
    }
}

/// vrphase3 1212: CPU tests of the session layer (no game files).
#[cfg(test)]
mod xr_session_tests {
    use super::{InputDrive, SIDE_WORDS, XrKey, XrSide, key_from_input};
    use d2r_xr::math::{Anchor, Fov, Pose, fit_aspect, horizontal, projection};
    use d2r_xr::pacing::{FrameClock, PacingStats, period_ns};
    use d2r_xr::replay::{self, ReplayRuntime, ReplayStream, authored};
    use d2r_xr::runtime::XrRuntime;
    use d2r_xr_rig::first_person::grip_axes;
    use d2r_xr_rig::hand::{Side, named};
    use glam::{Mat4, Quat, Vec3, Vec4};

    fn close(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    /// The key bits carry the grip and the hidden head exactly; every field changes the bits.
    #[test]
    fn xr_phase3_key_bits() {
        let k = XrKey {
            sides: [
                Some(XrSide { hand: Some((named("fist").unwrap(), 0.5)), arm: None, held: true, grip: Some(([0.1, 1.2, -0.3], [0., 0., -1.], [1., 0., 0.], 0.75)) }),
                Some(XrSide { hand: None, arm: Some(([0., 0.5, 0.], [0., 1., 0.], [-1., 0., 0.], 1.)), held: false, grip: None }),
            ],
            free_fingers: true,
            hide_head: true,
        };
        let b = k.bits();
        assert_eq!(b.len(), 1 + 2 * SIDE_WORDS);
        assert_eq!(XrKey::from_bits(&b), k);
        let mut k2 = k;
        k2.hide_head = false;
        assert_ne!(k2.bits(), b);
        assert_eq!(XrKey::from_bits(&k2.bits()), k2);
        let mut k3 = k;
        k3.sides[0].as_mut().unwrap().grip.as_mut().unwrap().1[2] = -0.999;
        assert_ne!(k3.bits(), b);
        let mut k4 = k;
        k4.sides[0].as_mut().unwrap().grip = None;
        assert_eq!(XrKey::from_bits(&k4.bits()), k4);
        println!("xr phase3 key: {} words, grip and hidden head round trip exactly", b.len());
    }

    /// The OpenXR grip convention: -Z along the fingers, the palm normal +X on the left hand and -X on the right.
    #[test]
    fn xr_phase3_grip_axes() {
        let (f, p) = grip_axes(Side::Right, Quat::IDENTITY);
        assert_eq!((f, p), (Vec3::NEG_Z, Vec3::NEG_X));
        let (f, p) = grip_axes(Side::Left, Quat::IDENTITY);
        assert_eq!((f, p), (Vec3::NEG_Z, Vec3::X));
        let q = Quat::from_euler(glam::EulerRot::YXZ, 0.4, -0.3, 0.7);
        let (f, p) = grip_axes(Side::Right, q);
        assert!(f.dot(p).abs() < 1e-6 && close(f.length(), 1., 1e-6));
    }

    /// The asymmetric projection: equals glam's infinite reversed-Z perspective for a symmetric field of view; the
    /// frustum edges of an asymmetric one land on NDC +-1; depth 1 at the near plane, toward 0 far away.
    #[test]
    #[allow(deprecated)] // the same glam function `Camera::frame` uses
    fn xr_phase3_projection() {
        let (fy, aspect, near) = (1.1f32, 16. / 9., 0.05);
        let p = projection(&Fov::symmetric(fy, aspect), near);
        let g = Mat4::perspective_infinite_reverse_rh(fy, aspect, near);
        assert!(p.abs_diff_eq(g, 1e-5), "{p:?}\n{g:?}");
        for f in [authored::FOV_LEFT, authored::FOV_LEFT.mirrored()] {
            let p = projection(&f, near);
            let ndc = |x: f32, y: f32| {
                let c = p * Vec4::new(2. * x, 2. * y, -2., 1.);
                (c.x / c.w, c.y / c.w)
            };
            let (x0, y0) = ndc(f.left.tan(), f.up.tan());
            let (x1, y1) = ndc(f.right.tan(), f.down.tan());
            assert!(close(x0, -1., 1e-5) && close(y0, 1., 1e-5) && close(x1, 1., 1e-5) && close(y1, -1., 1e-5), "{x0} {y0} {x1} {y1}");
            let c = p * Vec4::new(0., 0., -near, 1.);
            assert!(close(c.z / c.w, 1., 1e-5));
            let c = p * Vec4::new(0., 0., -1e6, 1.);
            assert!(c.z / c.w < 1e-6 && c.z / c.w > 0.);
        }
    }

    /// The 16:9 fit: the render field of view has the image aspect, the eye's rectangle lies inside the image, the
    /// submitted field of view is exactly that rectangle's and within one pixel of the eye's own.
    #[test]
    fn xr_phase3_fit_aspect() {
        let cases = [
            (authored::FOV_LEFT, [1920u32, 1080u32]),
            (authored::FOV_LEFT.mirrored(), [1920, 1080]),
            (authored::FOV_LEFT, [2560, 1440]),
            (Fov { left: -1.2, right: 1.2, up: 0.3, down: -0.3 }, [1920, 1080]),
            (Fov::symmetric(1.0, 16. / 9.), [3200, 1800]),
        ];
        for (fov, ext) in cases {
            let e = fit_aspect(&fov, ext);
            let aspect = ext[0] as f32 / ext[1] as f32;
            assert!(close(e.render.aspect(), aspect, 1e-3), "{fov:?}: render aspect {}", e.render.aspect());
            let [x, y, w, h] = e.rect;
            assert!(w > 0 && h > 0 && x + w <= ext[0] && y + h <= ext[1], "{fov:?}: rect {:?}", e.rect);
            let (l, r, u, d) = (e.render.left.tan(), e.render.right.tan(), e.render.up.tan(), e.render.down.tan());
            let tx = |px: u32| l + (r - l) * px as f32 / ext[0] as f32;
            let ty = |py: u32| u - (u - d) * py as f32 / ext[1] as f32;
            for (got, want) in [(e.submit.left, tx(x)), (e.submit.right, tx(x + w)), (e.submit.up, ty(y)), (e.submit.down, ty(y + h))] {
                assert!(close(got.tan(), want, 1e-4), "{fov:?}: submit {got} vs rect tangent {want}");
            }
            let (px, py) = ((r - l) / ext[0] as f32, (u - d) / ext[1] as f32);
            for (got, own, pix) in [(e.submit.left, fov.left, px), (e.submit.right, fov.right, px), (e.submit.up, fov.up, py), (e.submit.down, fov.down, py)] {
                assert!((got.tan() - own.tan()).abs() <= 0.51 * pix + 1e-5, "{fov:?}: submit {got} vs eye {own}");
            }
            println!("xr phase3 fit {fov:?} in {ext:?}: rect {:?}, render {:?}", e.rect, e.render);
        }
    }

    /// The anchor: the head lands on the hero eye, the head's horizontal look on the hero's forward, distances scale,
    /// the matrix agrees with the point map, and the eye view puts the eye at the origin.
    #[test]
    fn xr_phase3_anchor() {
        let head = Pose::new(Vec3::new(0.3, 1.6, -0.2), Quat::from_rotation_y(0.7) * Quat::from_rotation_x(-0.3));
        let (eye, fwd, s) = (Vec3::new(10., 3., -4.), Vec3::new(1., 0.2, 1.).normalize(), 1.8);
        let a = Anchor::recentre(&head, eye, fwd, s);
        assert!((a.point(head.pos()) - eye).length() < 1e-5);
        assert!(horizontal(a.direction(head.rot() * Vec3::NEG_Z)).dot(horizontal(fwd)) > 0.99999);
        let p = Vec3::new(-0.4, 1.1, 0.5);
        assert!((a.matrix().transform_point3(p) - a.point(p)).length() < 1e-4);
        assert!(close((a.point(p) - eye).length(), s * (p - head.pos()).length(), 1e-4));
        let e = a.eye(&head, &authored::FOV_LEFT, 0.05);
        assert!(e.view.transform_point3(eye).length() < 1e-4);
        assert!(e.view.transform_vector3(a.direction(head.rot() * Vec3::NEG_Z)).abs_diff_eq(Vec3::NEG_Z, 1e-5));
    }

    /// The simulated runtime clock and the pacing statistics.
    #[test]
    fn xr_phase3_pacing() {
        let p = period_ns(90.);
        assert!((p - 11_111_111).abs() <= 1);
        let mut c = FrameClock::new(90.);
        let t0 = c.next(None);
        let t1 = c.next(Some(p / 2));
        let t2 = c.next(Some(2 * p + 1));
        let t3 = c.next(None);
        assert_eq!((t0.display_time_ns, t1.display_time_ns - t0.display_time_ns, t1.missed), (p, p, 0));
        assert_eq!((t2.display_time_ns - t1.display_time_ns, t2.missed), (3 * p, 2));
        assert_eq!((t3.display_time_ns - t2.display_time_ns, t3.index), (p, 3));
        let s = PacingStats::of(&[5., 5., 5., 20., 30.], 90.);
        assert_eq!((s.frames, s.over_budget, s.missed_slots), (5, 2, 3));
        assert!(close(s.p50_ms, 5., 1e-6) && close(s.max_ms, 30., 1e-6) && close(s.effective_hz, 90. * 5. / 8., 1e-3));
        assert_eq!(PacingStats::of(&[], 72.).frames, 0);
    }

    /// The replay stream: JSON round trip, format check, interpolation; the replay runtime at 90 Hz, on time and slow.
    #[test]
    fn xr_phase3_replay() {
        let s = replay::synthetic(90., 2.);
        assert_eq!(s.frames.len(), 181);
        let back = ReplayStream::from_json(&s.to_json().unwrap()).unwrap();
        assert_eq!(back.frames, s.frames);
        assert!(ReplayStream::from_json(&s.to_json().unwrap().replace(replay::FORMAT, "other")).is_err());
        for t in [0.505f32, 1.2345, 1.99] {
            let (a, b) = (s.sample(t as f64), replay::synthetic_frame(t));
            assert!((a.head().pos() - b.head().pos()).length() < 1e-3, "t {t}");
            assert!((a.hands[1].grip.unwrap().pos() - b.hands[1].grip.unwrap().pos()).length() < 2e-3, "t {t}");
            assert!(close(a.ipd(), authored::IPD, 1e-4));
        }
        let run = |cost: i64| {
            let mut rt = ReplayRuntime::new(s.clone(), 90.);
            let mut last = 0.;
            while let Some(f) = rt.begin_frame().unwrap() {
                assert!(f.input.time >= last);
                last = f.input.time;
                rt.end_frame(cost).unwrap();
            }
            (rt.frames, rt.missed)
        };
        let p = period_ns(90.);
        assert_eq!(run(p), (181, 0));
        assert_eq!(run(p * 5 / 2), (61, 120));
        println!("xr phase3 replay: 181 frames on time at 90 Hz; at 2.5 periods per frame 61 frames, 120 slots missed");
    }

    /// The input key: each controller drives the hero hand on its side; a mirroring actor matrix swaps them.
    #[test]
    fn xr_phase3_key_from_input() {
        let f = replay::synthetic_frame(1.0);
        let a = Anchor { origin_tracking: [0.; 3], origin_world: [0.; 3], yaw: 0., scale: 1. };
        let k = key_from_input(&f, &a, Mat4::IDENTITY, &InputDrive::default());
        assert!(k.hide_head && k.free_fingers);
        for side in Side::BOTH {
            let g = k.sides[side.index()].unwrap().grip.unwrap();
            let c = f.hands[side.index()].grip.unwrap();
            let (fi, pa) = grip_axes(side, c.rot());
            assert!(Vec3::from_array(g.0).abs_diff_eq(c.pos(), 1e-6));
            assert!(Vec3::from_array(g.1).abs_diff_eq(fi, 1e-5) && Vec3::from_array(g.2).abs_diff_eq(pa, 1e-5));
        }
        let m = Mat4::from_scale(Vec3::new(-1., 1., 1.));
        let k = key_from_input(&f, &a, m, &InputDrive::default());
        for hero in Side::BOTH {
            let user = if hero == Side::Left { Side::Right } else { Side::Left };
            let g = k.sides[hero.index()].unwrap().grip.unwrap();
            let c = f.hands[user.index()].grip.unwrap();
            let (fi, pa) = grip_axes(user, c.rot());
            assert!(Vec3::from_array(g.0).abs_diff_eq(m.transform_point3(c.pos()), 1e-6));
            assert!(Vec3::from_array(g.1).abs_diff_eq(m.transform_vector3(fi), 1e-5) && Vec3::from_array(g.2).abs_diff_eq(m.transform_vector3(pa), 1e-5));
        }
    }
}

#[cfg(test)]
mod installed_tests {
    use d2r_animation::Skeleton;
    use d2r_animation::decode::{animation_names, read_animation};
    use d2r_assets::gr2::Reader;
    use d2r_xr_rig::census;
    use d2r_xr_rig::data;
    use d2r_xr_rig::hand::{Finger, HandArticulation, Side, deg, hinge_x, named, to_yxz};
    use d2r_xr_rig::layer::{self, LayerFrame, LayerOptions, SideDrive};
    use d2r_xr_rig::rig::{HeroRig, is_descendant};
    use glam::{Mat4, Quat, Vec3};

    /// Clips whose t = 0 locals the census dump records (finger grip and rest poses).
    const DUMP_CLIPS: [&str; 8] = ["hth_neutral", "1hs_neutral", "2hs_neutral", "stf_neutral", "1ht_neutral", "bow_neutral", "hth_run", "1hs_run"];

    struct Hero {
        name: &'static str,
        s: Skeleton,
        anim: Vec<u8>,
        clips: Vec<String>,
    }
    fn heroes() -> Vec<Hero> {
        let files = d2r_assets::gamefiles::require();
        census::HEROES
            .iter()
            .map(|&hero| {
                let bytes = files.read(&census::skeleton_path(hero)).unwrap_or_else(|e| panic!("{hero} skeleton: {}", e.0));
                let s = d2r_assets::skeleton::read_skeleton(&mut Reader::new(&bytes).unwrap()).unwrap();
                let anim = files.read(&census::animations_path(hero)).unwrap_or_else(|e| panic!("{hero} animations: {}", e.0));
                let clips = animation_names(&mut Reader::new(&anim).unwrap()).unwrap();
                Hero { name: hero, s, anim, clips }
            })
            .collect()
    }
    fn locals(h: &Hero, clip: &str, t: f32) -> Vec<d2r_animation::Matrix> {
        let a = read_animation(&mut Reader::new(&h.anim).unwrap(), clip).unwrap();
        d2r_animation::sample_locals(&h.s, &a, t.min(a.duration)).unwrap()
    }
    fn rot(m: &d2r_animation::Matrix) -> Quat {
        census::mat(m).to_scale_rotation_translation().1.normalize()
    }
    fn neutral(h: &Hero) -> &'static str {
        if h.clips.iter().any(|c| c == "hth_neutral") { "hth_neutral" } else { "hth_run" }
    }

    /// Phase 1 raw census: every installed hero skeleton decodes; with `D2R_XR_DUMP=<dir>` the skeletons and the
    /// listed clips' t = 0 local rotations are written as `<hero>.json` (input of the wiki census tables), with the
    /// classified rig.
    #[test]
    fn xr_installed_skeleton_dump() {
        let out = std::env::var_os("D2R_XR_DUMP").map(std::path::PathBuf::from);
        for h in heroes() {
            let mut doc = census::dump(&h.s);
            let mut clips = serde_json::Map::new();
            for clip in DUMP_CLIPS {
                if h.clips.iter().any(|n| n == clip) {
                    clips.insert(clip.to_string(), census::local_rotations(&h.s, &locals(&h, clip, 0.), &[]));
                }
            }
            doc["clips"] = serde_json::Value::Object(clips);
            doc["clip_names"] = serde_json::json!(h.clips);
            doc["rig"] = match HeroRig::classify(&h.s) {
                Ok(r) => r.to_json(&h.s),
                Err(e) => serde_json::json!({"error": e.to_string()}),
            };
            println!("xr dump {}: {} bones, {} clips", h.name, h.s.bones.len(), h.clips.len());
            if let Some(dir) = &out {
                std::fs::create_dir_all(dir).unwrap();
                std::fs::write(dir.join(format!("{}.json", h.name)), serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
            }
        }
    }

    /// Census: every class has both arms (clavicle > upper arm > forearm > wrist) and five fingers with three driven
    /// joints each; the computed back-of-hand axis is confirmed by the class's own neutral clip, whose finger curl
    /// moves the finger tips toward the palm side (not our assumption: the installed animation decides).
    #[test]
    fn xr_installed_census() {
        for h in heroes() {
            let rig = HeroRig::classify(&h.s).unwrap_or_else(|e| panic!("{}: {e}", h.name));
            assert_eq!(rig.hands.len(), 2, "{}: hands {:?}", h.name, rig.notes);
            let clip = locals(&h, neutral(&h), 0.);
            let world = layer::world_of(&h.s, &clip);
            let bind: Vec<Mat4> = census::bind_world(&h.s);
            for hand in &rig.hands {
                let n = |i: usize| h.s.bones[i].name.as_str();
                assert_eq!(hand.fingers.len(), 5, "{} {:?}: {:?}", h.name, hand.side, rig.notes);
                let mut line = format!(
                    "xr census {} {:?}: clav {} > upper {} > fore {} > wrist {};",
                    h.name,
                    hand.side,
                    hand.arm.clavicle.map_or("-", n),
                    n(hand.arm.upper),
                    n(hand.arm.fore),
                    n(hand.arm.wrist)
                );
                let mut toward_palm = 0;
                let mut away = 0;
                for f in &hand.fingers {
                    assert_eq!(f.joints.len(), 3, "{} {:?} {:?}", h.name, hand.side, f.finger);
                    line += &format!(
                        " {}[{}|{}]",
                        f.finger.name(),
                        f.joints.iter().map(|&j| n(j)).collect::<Vec<_>>().join(","),
                        f.bind_flex.iter().map(|v| format!("{:.0}", v.to_degrees())).collect::<Vec<_>>().join(",")
                    );
                    if f.finger == Finger::Thumb {
                        // The bind thumb base against the canonical rest thumb of the OpenXR hand.
                        let deg = f.reference[0].angle_between(Quat::IDENTITY).to_degrees();
                        line += &format!(" thumb-reference {deg:.0}deg");
                        // A swing between two thumb directions, not a roll of the thumb about itself (the Amazon flip).
                        assert!(deg < 60., "{} {:?}: thumb reference {deg:.0} deg is not a small swing", h.name, hand.side);
                        continue;
                    }
                    // The tip side of the last driven joint relative to the wrist, in the wrist frame: clip vs bind.
                    let tip = *f.joints.last().unwrap();
                    let rel = |w: &[Mat4]| w[hand.arm.wrist].inverse().transform_point3(w[tip].w_axis.truncate());
                    let d = (rel(&world) - rel(&bind)).dot(hand.dorsal_local);
                    if d < 0. {
                        toward_palm += 1
                    } else {
                        away += 1
                    }
                }
                println!("{line} notes {:?}; neutral curl toward palm {toward_palm}/4", rig.notes);
                assert!(toward_palm >= 3, "{} {:?}: the neutral clip curls {away} fingers toward the computed back of the hand", h.name, hand.side);
            }
        }
    }

    /// Inverse of `layer::finger_local`: hero local rotations to the articulation.
    fn read_back(s: &Skeleton, hand: &d2r_xr_rig::rig::HandRig, l: &[d2r_animation::Matrix]) -> HandArticulation {
        let mut a = HandArticulation::default();
        for f in &hand.fingers {
            let ds: Vec<(f32, f32, f32)> = (0..3)
                .map(|k| {
                    let c = Quat::from_mat3(&f.frames[k]).normalize();
                    let bind = d2r_xr_rig::rig::bind_local_rotation(s, f.joints[k]);
                    let d = f.reference[k].inverse() * c.inverse() * bind.inverse() * rot(&l[f.joints[k]]) * c;
                    if k == 0 { to_yxz(d) } else { (0., hinge_x(d), 0.) }
                })
                .collect();
            let sg = hand.side.sign();
            if f.finger == Finger::Thumb {
                a.thumb.abduction = ds[0].0 * sg;
                a.thumb.flex = -ds[0].1;
                a.thumb.roll = ds[0].2 * sg;
                a.thumb.mcp = -ds[1].1;
                a.thumb.ip = -ds[2].1;
            } else {
                let fa = &mut a.fingers[f.finger.index() - 1];
                fa.splay = ds[0].0 * sg;
                fa.flex = [-ds[0].1, -ds[1].1, -ds[2].1];
            }
        }
        a
    }

    /// Retargeting round trip on every class: an articulation applied at full weight, read back from the hero joint
    /// local rotations through the inverse axis correction, gives the same articulation; a fist puts every long
    /// finger tip on the palm side of the open hand.
    #[test]
    fn xr_installed_retarget_round_trip() {
        let opts = LayerOptions::default();
        for h in heroes() {
            let rig = HeroRig::classify(&h.s).unwrap();
            let base = locals(&h, neutral(&h), 0.);
            let both = |a: HandArticulation| {
                let mut frame = LayerFrame::default();
                for side in Side::BOTH {
                    frame.sides[side.index()] = Some(SideDrive { hand: Some((a, 1.)), arm: None, held: false });
                }
                let mut l = base.clone();
                layer::apply(&h.s, &rig, &mut l, &frame, &opts).unwrap();
                l
            };
            for name in ["open", "relaxed", "fist", "point", "thumbs_up"] {
                let a = named(name).unwrap().clamped(&opts.limits);
                let l = both(a);
                for hand in &rig.hands {
                    let back = read_back(&h.s, hand, &l);
                    let e = a.max_abs_diff(&back);
                    assert!(e < deg(0.1), "{} {:?} {name}: read back differs by {:.3} deg\n{a:?}\n{back:?}", h.name, hand.side, e.to_degrees());
                }
            }
            let (open, fist) = (layer::world_of(&h.s, &both(named("open").unwrap())), layer::world_of(&h.s, &both(named("fist").unwrap())));
            for hand in &rig.hands {
                for f in hand.fingers.iter().filter(|f| f.finger != Finger::Thumb) {
                    let tip = *f.joints.last().unwrap();
                    let rel = |w: &[Mat4]| w[hand.arm.wrist].inverse().transform_point3(w[tip].w_axis.truncate());
                    let d = (rel(&fist) - rel(&open)).dot(hand.dorsal_local);
                    assert!(d < 0., "{} {:?} {:?}: the fist moves the finger toward the back of the hand", h.name, hand.side, f.finger);
                }
            }
            println!("xr retarget {}: 5 named poses x 2 hands read back exactly; fist curls to the palm", h.name);
        }
    }

    fn changed(a: &[d2r_animation::Matrix], b: &[d2r_animation::Matrix]) -> Vec<usize> {
        (0..a.len()).filter(|&i| a[i].iter().zip(&b[i]).any(|(x, y)| (x - y).abs() > 1e-6)).collect()
    }

    /// Mask and grip rule on every class: the layer writes only arm-chain and driven finger joints, all inside the
    /// arm subtrees; with an item held the thumb (and without free fingers every finger) keeps the clip pose exactly,
    /// with free fingers the other fingers still follow.
    #[test]
    fn xr_installed_mask_and_grip() {
        let mut opts = LayerOptions::default();
        for h in heroes() {
            let rig = HeroRig::classify(&h.s).unwrap();
            let clip = if h.clips.iter().any(|c| c == "1hs_neutral") { "1hs_neutral" } else { neutral(&h) };
            let base = locals(&h, clip, 0.);
            let world = layer::world_of(&h.s, &base);
            let body = layer::body_frame(&h.s, &rig, &world).unwrap();
            let fist = named("fist").unwrap();
            let drive = |held: bool| {
                let mut f = LayerFrame::default();
                for hand in &rig.hands {
                    let t = body.target(hand, Vec3::new(0.1, 0.6, -0.2), Vec3::new(0., 1., 0.), Vec3::new(-1., 0., 0.));
                    f.sides[hand.side.index()] = Some(SideDrive { hand: Some((fist, 1.)), arm: Some((t, 1.)), held });
                }
                f
            };
            let written = rig.written();
            for (held, free) in [(false, false), (true, false), (true, true)] {
                opts.free_fingers = free;
                let mut l = base.clone();
                layer::apply(&h.s, &rig, &mut l, &drive(held), &opts).unwrap();
                let ch = changed(&base, &l);
                for &i in &ch {
                    assert!(written.contains(&i), "{}: wrote {} outside the layer joints", h.name, h.s.bones[i].name);
                    assert!(rig.hands.iter().any(|hd| is_descendant(&h.s, i, hd.arm.upper)), "{}: {} outside the arm subtrees", h.name, h.s.bones[i].name);
                }
                for hand in &rig.hands {
                    for f in &hand.fingers {
                        let same = f.joints.iter().all(|&j| !ch.contains(&j));
                        let want_same = held && (f.finger == Finger::Thumb || !free);
                        assert_eq!(same, want_same, "{} {:?} {:?} held {held} free {free}", h.name, hand.side, f.finger);
                    }
                    assert!(ch.contains(&hand.arm.upper), "{} {:?}: arm not moved", h.name, hand.side);
                }
            }
            println!("xr mask {}: {} written joints, all in the arm subtrees; thumb locked when held", h.name, written.len());
        }
    }

    /// Arm IK on every class: reachable targets of the arm paths are reached (wrist within 0.5 % of the arm length)
    /// with the hand turned to the target orientation within the wrist limit; unreachable targets are clamped (not
    /// reached) with the elbow inside its range; half weight mixes halfway toward the solution.
    #[test]
    fn xr_installed_arm_ik() {
        let opts = LayerOptions::default();
        let paths = data::arm_paths().unwrap();
        for h in heroes() {
            let rig = HeroRig::classify(&h.s).unwrap();
            let base = locals(&h, neutral(&h), 0.);
            let world0 = layer::world_of(&h.s, &base);
            let body = layer::body_frame(&h.s, &rig, &world0).unwrap();
            let (mut reached, mut clamped) = (0, 0);
            let (mut wrist_sum, mut wrist_max, mut wrist_limited) = (0f32, 0f32, 0);
            for p in &paths {
                let steps = 24;
                for i in 0..=steps {
                    let t = p.duration() * i as f32 / steps as f32;
                    let (at, fingers, palm) = p.at(t);
                    for hand in &rig.hands {
                        let tg = body.target(hand, at, fingers, palm);
                        let mut f = LayerFrame::default();
                        f.sides[hand.side.index()] = Some(SideDrive { hand: None, arm: Some((tg, 1.)), held: false });
                        let mut l = base.clone();
                        let rep = layer::apply(&h.s, &rig, &mut l, &f, &opts).unwrap();
                        let r = &rep.sides[hand.side.index()];
                        let w = layer::world_of(&h.s, &l);
                        let wrist = w[hand.arm.wrist].w_axis.truncate();
                        let len = body.arm_len[hand.side.index()];
                        let ctx = format!("{} {:?} {} t={t:.2}", h.name, hand.side, p.name);
                        assert!(
                            r.elbow_flex >= opts.arm_limits.elbow_flex[0] - 1e-3 && r.elbow_flex <= opts.arm_limits.elbow_flex[1] + 1e-3,
                            "{ctx}: elbow {:.1}",
                            r.elbow_flex.to_degrees()
                        );
                        if r.reached == Some(true) {
                            reached += 1;
                            assert!((wrist - tg.position).length() < 0.005 * len, "{ctx}: miss {:.4} of {len:.3}", (wrist - tg.position).length());
                            let got = w[hand.arm.wrist].to_scale_rotation_translation().1;
                            let ang = got.angle_between(tg.rotation.unwrap()).to_degrees();
                            assert!((ang - r.wrist_miss.to_degrees()).abs() < 1., "{ctx}: wrist miss reported {:.1}, drawn {ang:.1}", r.wrist_miss.to_degrees());
                            wrist_sum += ang;
                            wrist_max = wrist_max.max(ang);
                            if ang > 0.5 {
                                wrist_limited += 1;
                            }
                        } else {
                            clamped += 1;
                            assert!((wrist - tg.position).length() > 0.001 * len, "{ctx}: clamped but on target");
                        }
                    }
                }
            }
            // Hands presented to a viewer in front: in front of the chest, fingers up, the palms to the front and turned
            // 20 to 50 degrees toward each other (the GPU video uses 35). From the idle clip (arms down, palms in)
            // this needs pronation as well as wrist extension; the forearm roll step must reach it. Straight to the
            // front (0) is at the end of the pronation range: printed, not asserted.
            let mut present_max = 0f32;
            for turn in [0f32, 20., 35., 50.] {
                let (s, c) = turn.to_radians().sin_cos();
                let s = -s; // toward the body midline (the left hand mirrors x)
                for hand in &rig.hands {
                    let tg = body.target(hand, Vec3::new(-0.1, 0.55, -0.3), Vec3::new(0., 0.25, 1.).normalize(), Vec3::new(s, c, 0.));
                    let mut f = LayerFrame::default();
                    f.sides[hand.side.index()] = Some(SideDrive { hand: None, arm: Some((tg, 1.)), held: false });
                    let mut l = base.clone();
                    let rep = layer::apply(&h.s, &rig, &mut l, &f, &opts).unwrap();
                    let w = layer::world_of(&h.s, &l);
                    let ang = w[hand.arm.wrist].to_scale_rotation_translation().1.angle_between(tg.rotation.unwrap()).to_degrees();
                    assert!((ang - rep.sides[hand.side.index()].wrist_miss.to_degrees()).abs() < 1., "{} {:?} present {turn}: miss reported", h.name, hand.side);
                    println!("xr ik {} {:?}: presented hand turned {turn} deg inward: orientation miss {ang:.1} deg", h.name, hand.side);
                    if turn > 0. {
                        present_max = present_max.max(ang);
                    }
                }
            }
            println!("xr ik {}: presented hands (fingers up, palms to the front turned 20..50 deg inward): max orientation miss {present_max:.1} deg", h.name);
            assert!(present_max < 15., "{}: presented hand orientation off by {present_max:.1} deg", h.name);
            // Unreachable path: the far and the too-close keys are both clamped.
            let un = paths.iter().find(|p| p.name == "unreachable").unwrap();
            for t in [2.0f32, 4.0] {
                let (at, fi, pa) = un.at(t);
                for hand in &rig.hands {
                    let mut f = LayerFrame::default();
                    f.sides[hand.side.index()] = Some(SideDrive { hand: None, arm: Some((body.target(hand, at, fi, pa), 1.)), held: false });
                    let mut l = base.clone();
                    let rep = layer::apply(&h.s, &rig, &mut l, &f, &opts).unwrap();
                    assert_eq!(rep.sides[hand.side.index()].reached, Some(false), "{} {:?} unreachable t={t}", h.name, hand.side);
                }
            }
            // Weight: half weight lies halfway between the clip and the solution.
            let hand = rig.hand(Side::Right).unwrap();
            let tg = body.target(hand, Vec3::new(0., 0.9, 0.), Vec3::Y, -Vec3::X);
            let mut f = LayerFrame::default();
            f.sides[1] = Some(SideDrive { hand: None, arm: Some((tg, 0.5)), held: false });
            let mut l = base.clone();
            layer::apply(&h.s, &rig, &mut l, &f, &opts).unwrap();
            let a0 = rot(&base[hand.arm.upper]);
            let a1 = rot(&l[hand.arm.upper]);
            f.sides[1] = Some(SideDrive { hand: None, arm: Some((tg, 1.)), held: false });
            let mut lf = base.clone();
            layer::apply(&h.s, &rig, &mut lf, &f, &opts).unwrap();
            let af = rot(&lf[hand.arm.upper]);
            assert!((a0.angle_between(a1) - 0.5 * a0.angle_between(af)).abs() < deg(0.5), "{}: half weight", h.name);
            assert!(reached > 0 && clamped > 0, "{}: reached {reached} clamped {clamped}", h.name);
            let wrist_mean = wrist_sum / reached.max(1) as f32;
            println!(
                "xr ik {}: {reached} reached, {clamped} clamped (4 paths x 25 steps x 2 arms); hand orientation on reached targets: mean miss {wrist_mean:.1} deg, max {wrist_max:.1}, {wrist_limited} limited by the wrist range",
                h.name
            );
            // The wrist limit is around the neutral (bind) wrist: the authored paths keep the hand near it.
            assert!(wrist_mean < 30., "{}: mean hand orientation miss {wrist_mean:.1} deg", h.name);
        }
    }

    /// vrphase3 1212, every class: the head joint (above the shoulders, no arm or layer joint below it); hiding the
    /// head collapses exactly its subtree; the first-person eye sits above and in front of the head, on the toes' side;
    /// controller grips are reached by the arm IK with the grip point ahead of the wrist along the fingers; the AUTHORED
    /// synthetic stream drives both arms with the hands inside the eyes' fields of view.
    #[test]
    fn xr_installed_first_person() {
        use d2r_xr::math::Anchor;
        use d2r_xr::replay::{self, authored};
        use d2r_xr_rig::first_person::{self, collapse_head, head_joint, head_subtree, knuckle_distance};
        use glam::Mat3;
        let opts = LayerOptions::default();
        for h in heroes() {
            let rig = HeroRig::classify(&h.s).unwrap();
            let n = |i: usize| h.s.bones[i].name.clone();
            let head = head_joint(&h.s, &rig).unwrap_or_else(|| panic!("{}: no head joint", h.name));
            let sub = head_subtree(&h.s, head);
            let written = rig.written();
            assert!(sub.iter().all(|i| !written.contains(i)), "{}: layer joints below the head", h.name);
            for hand in &rig.hands {
                assert!(!is_descendant(&h.s, hand.arm.upper, head), "{}: the {:?} arm hangs below the head", h.name, hand.side);
                assert!(knuckle_distance(&h.s, hand) > 0., "{}: no knuckle distance", h.name);
            }
            let base = locals(&h, neutral(&h), 0.);
            let w = layer::world_of(&h.s, &base);
            let body = layer::body_frame(&h.s, &rig, &w).unwrap();
            let len = 0.5 * (body.arm_len[0] + body.arm_len[1]);
            let hp = w[head].w_axis.truncate();
            for sh in body.shoulder {
                assert!((hp - sh).dot(body.up) > 0.1 * len, "{}: head {} not above the shoulders", h.name, n(head));
            }
            // Hidden head: the subtree collapses onto the head joint, nothing else moves.
            let mut l = base.clone();
            collapse_head(&mut l, head);
            let wc = layer::world_of(&h.s, &l);
            let mut spread = 0f32;
            for i in 0..h.s.bones.len() {
                let (a, b) = (w[i].w_axis.truncate(), wc[i].w_axis.truncate());
                if sub.contains(&i) {
                    spread = spread.max((b - hp).length());
                } else {
                    assert!((a - b).length() <= 1e-6 * len.max(1.), "{} {}: moved by the hidden head", h.name, n(i));
                }
            }
            assert!(spread < 2e-3 * len, "{}: head subtree spread {spread} after the collapse", h.name);
            // The eye: above and in front of the head; the toes point forward.
            let fp = super::first_person_view(&h.s, &rig, &w).unwrap();
            assert_eq!(fp.head, head);
            let d = fp.eye - hp;
            assert!(d.dot(fp.up) > 0. && d.dot(fp.forward) > 0., "{}: eye {d:?} not above and in front", h.name);
            let toes: Vec<f32> = h
                .s
                .bones
                .iter()
                .enumerate()
                .filter(|(_, b)| b.parent >= 0 && d2r_xr_rig::rig::tokens(&b.name).iter().any(|t| matches!(t.as_str(), "toe" | "toes" | "ball")))
                .map(|(i, b)| {
                    let v = w[i].w_axis.truncate() - w[b.parent as usize].w_axis.truncate();
                    (v - fp.up * v.dot(fp.up)).normalize_or_zero().dot(fp.forward)
                })
                .collect();
            assert!(toes.is_empty() || toes.iter().sum::<f32>() > 0., "{}: the first-person forward points away from the toes {toes:?}", h.name);
            // Controller grips in skeleton space (palms facing each other, fingers forward and a little up).
            let (mut reached, mut total, mut miss_max, mut turn_max) = (0, 0, 0f32, 0f32);
            for hand in &rig.hands {
                let (i, sg) = (hand.side.index(), hand.side.sign());
                for (fwd, down, out) in [(0.55f32, -0.25f32, 0.15f32), (0.7, 0., 0.05), (0.45, -0.45, 0.25)] {
                    let grip = body.shoulder[i] + (body.forward * fwd + body.up * down + body.right * (sg * out)) * body.arm_len[i];
                    let fingers = (body.forward + body.up * 0.3).normalize();
                    let palm = -body.right * sg;
                    let mut key = super::XrKey::default();
                    key.sides[i] = Some(super::XrSide { hand: None, arm: None, held: false, grip: Some((grip.to_array(), fingers.to_array(), palm.to_array(), 1.)) });
                    let f = super::frame(&h.s, &rig, &base, &key).unwrap();
                    let mut l = base.clone();
                    let rep = layer::apply(&h.s, &rig, &mut l, &f, &opts).unwrap();
                    let tg = first_person::grip_target_axes(&h.s, hand, grip, fingers, palm);
                    assert!((grip - tg.position).normalize().dot(fingers) > 0.9999, "{}: grip point not ahead of the wrist", h.name);
                    let wl = layer::world_of(&h.s, &l);
                    let miss = (wl[hand.arm.wrist].w_axis.truncate() - tg.position).length() / body.arm_len[i];
                    let turn = wl[hand.arm.wrist].to_scale_rotation_translation().1.angle_between(tg.rotation.unwrap()).to_degrees();
                    total += 1;
                    if rep.sides[i].reached == Some(true) {
                        reached += 1;
                        assert!(miss < 0.005, "{} {:?}: grip reached but wrist off by {miss:.4} arm", h.name, hand.side);
                    }
                    miss_max = miss_max.max(miss);
                    turn_max = turn_max.max(turn);
                }
            }
            assert_eq!(reached, total, "{}: reachable grips not reached", h.name);
            // The AUTHORED synthetic stream in a Y-up world made from the body frame (a rotation: no mirror).
            let world_from_skel = Mat4::from_mat3(Mat3::from_cols(fp.right, fp.up, fp.right.cross(fp.up)).transpose());
            let skel_from_world = world_from_skel.inverse();
            let to_w = |p: Vec3| world_from_skel.transform_point3(p);
            let eye_w = to_w(fp.eye);
            let floor = w.iter().map(|m| to_w(m.w_axis.truncate()).y).fold(f32::INFINITY, f32::min);
            let stream = replay::synthetic(30., 8.);
            let scale = (eye_w.y - floor) / authored::EYE_HEIGHT;
            let anchor = Anchor::recentre(&stream.frames[0].head(), eye_w, world_from_skel.transform_vector3(fp.forward), scale);
            let near = 0.05 * scale;
            let drive = super::InputDrive::default();
            let (mut seen, mut elbows, mut looks, mut grips, mut grips_reached, mut miss_sum) = (0, 0, 0, 0, 0, 0f32);
            for f in &stream.frames {
                let key = super::key_from_input(f, &anchor, skel_from_world, &drive);
                let lf = super::frame(&h.s, &rig, &base, &key).unwrap();
                let mut l = base.clone();
                let rep = layer::apply(&h.s, &rig, &mut l, &lf, &opts).unwrap();
                collapse_head(&mut l, head);
                let wl = layer::world_of(&h.s, &l);
                for hand in &rig.hands {
                    let i = hand.side.index();
                    let (at, fi, pa, _) = key.sides[i].unwrap().grip.unwrap();
                    let tg = first_person::grip_target_axes(&h.s, hand, Vec3::from_array(at), Vec3::from_array(fi), Vec3::from_array(pa));
                    let miss = (wl[hand.arm.wrist].w_axis.truncate() - tg.position).length() / body.arm_len[i];
                    assert!(miss.is_finite(), "{}: non-finite wrist", h.name);
                    grips += 1;
                    miss_sum += miss;
                    grips_reached += (rep.sides[i].reached == Some(true)) as u32;
                    for v in &f.views {
                        let e = anchor.eye(&v.pose, &v.fov, near);
                        let inside = |p: Vec3| {
                            let c = e.projection * e.view * to_w(p).extend(1.);
                            c.w > 0. && (c.x / c.w).abs() <= 1. && (c.y / c.w).abs() <= 1.
                        };
                        looks += 1;
                        seen += inside(wl[hand.arm.wrist].w_axis.truncate()) as u32;
                        elbows += inside(wl[hand.arm.fore].w_axis.truncate()) as u32;
                    }
                }
            }
            println!(
                "xr first person {}: head {} ({} below: {:?}); eye +{:.3} up +{:.3} forward ({:.3} arm); toes {:?}; grips {reached}/{total} reached, wrist miss max {miss_max:.4} arm, hand turn max {turn_max:.1} deg; synthetic stream (scale {scale:.3}/m): {grips_reached}/{grips} grips reached, mean miss {:.3} arm; wrists in view {seen}/{looks}, elbows in view {elbows}/{looks}",
                h.name,
                n(head),
                sub.len(),
                sub.iter().take(8).map(|&i| n(i)).collect::<Vec<_>>(),
                d.dot(fp.up),
                d.dot(fp.forward),
                len,
                toes.iter().map(|t| format!("{t:.2}")).collect::<Vec<_>>(),
                miss_sum / grips as f32
            );
            assert!(seen * 2 >= looks, "{}: wrists in view only {seen}/{looks}", h.name);
        }
    }
}
