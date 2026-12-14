//! Two-bone arm IK (shoulder, elbow, wrist) to a world-space hand target.
//!
//! Column-vector matrices (`world = parent_world * local`). The solver works on the world matrices of a sampled
//! pose, rotates the upper arm and the forearm about their joints and returns the new local matrices of the three
//! arm joints; everything below the wrist (hand, fingers, twist helpers parented under these joints) follows through
//! the hierarchy.
//!
//! - Reach: the shoulder-to-target distance is clamped to the elbow range of motion (flexion
//!   [`ArmLimits::elbow_flex`]); a target outside it is reported as not reached and the wrist stops on the line toward it.
//! - Elbow pole: the elbow lies in the plane through the shoulder, the target and a hint point; the hint is behind the
//!   hand along its forward axis, biased downward (hand orientation drives the elbow, as on most VR full-body rigs).
//! - The upper arm aligns its (bone, hinge) frame so the elbow stays a hinge; the forearm turns about that hinge.
//! - Shoulder cone: the upper-arm direction stays within [`ArmLimits::shoulder_cone`] of the rest direction (in the
//!   clavicle's frame).
//! - Forearm roll and wrist, measured from the neutral wrist (the bind wrist relative to the forearm, a straight hand),
//!   not from the clip's wrist, so a clip that bends the wrist (the Druid idle) does not hold the tracked hand back:
//!   the hand goal's roll about the forearm axis is measured anatomically (0 = full supination, the palm toward the
//!   side the elbow bends to) and limited to [`ArmLimits::pronation`]. The forearm bone takes the roll halfway
//!   between mid-position and the goal (replacing the clip's forearm roll) and the wrist twists the rest
//!   ([`ArmLimits::wrist_twist`]); the swing is limited to the [`ArmLimits::wrist`] cone. Without the roll step the
//!   whole pronation fell on the wrist cone and a palm turned to the camera stayed palm-down (GPU run 2026-12-12).
//! - AUTHORED limits inside published normal ranges (elbow 0..145 degrees flexion; wrist flexion and extension about
//!   70 degrees; pronation and supination about 80 to 90 degrees each; AAOS tables).

use glam::{Mat3, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ArmLimits {
    /// Elbow flexion range (radians, 0 = straight).
    pub elbow_flex: [f32; 2],
    /// The upper arm stays within this angle of its rest direction (radians).
    pub shoulder_cone: f32,
    /// The hand's swing (bend away from the forearm axis) stays within this angle of the neutral (bind) wrist
    /// relative to the forearm (radians).
    pub wrist: f32,
    /// Pronation range (radians) about the forearm axis, from full supination (0: the palm faces the side the elbow
    /// bends toward) to full pronation (pi: the palm faces away from it); mid-position (thumb toward the bend side)
    /// is pi/2.
    pub pronation: [f32; 2],
    /// The wrist's own twist about the forearm axis on top of the forearm roll (radians).
    pub wrist_twist: f32,
}
impl Default for ArmLimits {
    fn default() -> Self {
        Self { elbow_flex: [3f32.to_radians(), 145f32.to_radians()], shoulder_cone: 130f32.to_radians(), wrist: 75f32.to_radians(), pronation: [(-5f32).to_radians(), 175f32.to_radians()], wrist_twist: 50f32.to_radians() }
    }
}

/// The world-space goal of one hand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArmTarget {
    /// Wrist joint position (world).
    pub position: Vec3,
    /// Wrist joint world rotation (in the hero wrist joint's own axes), None keeps the clip's wrist relative to the
    /// forearm.
    pub rotation: Option<Quat>,
    /// Elbow hint (world point); None derives it from the hand orientation ([`elbow_hint`]).
    pub pole: Option<Vec3>,
}

/// The joints of one arm chain and the axes the solver needs (from the census).
#[derive(Clone, Debug, PartialEq)]
pub struct ArmChain {
    /// Upper arm (rotates at the shoulder), forearm (rotates at the elbow), wrist (the hand root).
    pub upper: usize,
    pub fore: usize,
    pub wrist: usize,
    /// Parent of the upper arm (the clavicle), whose frame holds the shoulder cone.
    pub clavicle: Option<usize>,
    /// The rest (bind) upper-arm direction in the clavicle's frame (unit).
    pub rest_dir_in_clavicle: Vec3,
    /// The hand's forward axis (wrist toward the middle knuckle) in the wrist joint's frame (unit).
    pub hand_forward: Vec3,
    /// The elbow hinge in the forearm joint's frame (bind, unit), the fallback when the arm is straight.
    pub hinge_in_fore: Vec3,
    /// The neutral wrist: the bind wrist world rotation relative to the bind forearm world rotation.
    pub neutral_wrist: Quat,
    /// The back of the hand in the wrist joint's frame (unit).
    pub hand_dorsal: Vec3,
    /// The sense of pronation about the forearm axis (elbow toward wrist): -1 for a right arm, +1 for a left arm.
    pub pronation_sense: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct IkResult {
    /// New local matrices (column form) of upper, fore and wrist.
    pub upper: Mat4,
    pub fore: Mat4,
    pub wrist: Mat4,
    /// Whether the target position was inside the reach (no clamp of the distance or the shoulder cone).
    pub reached: bool,
    /// Distance from the solved wrist to the target.
    pub miss: f32,
    /// Elbow flexion of the solution (radians).
    pub elbow_flex: f32,
    /// Angle between the solved and the requested wrist rotation (radians; > 0 when the wrist limit clamped it).
    pub wrist_miss: f32,
}

fn rot_of(m: &Mat4) -> Quat {
    let (_, r, _) = m.to_scale_rotation_translation();
    r.normalize()
}
fn pos_of(m: &Mat4) -> Vec3 {
    m.w_axis.truncate()
}
/// A world rotation `d` applied to the world matrix `w` about the point `pivot`.
pub fn rotate_about(w: &Mat4, d: Quat, pivot: Vec3) -> Mat4 {
    Mat4::from_translation(pivot) * Mat4::from_quat(d) * Mat4::from_translation(-pivot) * *w
}
/// The rotation mapping the orthonormalised frame (a, b) onto (a2, b2).
pub fn align(a: Vec3, b: Vec3, a2: Vec3, b2: Vec3) -> Quat {
    let f = |a: Vec3, b: Vec3| {
        let x = a.normalize();
        let y = (b - x * b.dot(x)).normalize();
        Mat3::from_cols(x, y, x.cross(y))
    };
    Quat::from_mat3(&(f(a2, b2) * f(a, b).transpose())).normalize()
}
/// Signed angle of the twist of `q` about the unit `axis` (swing-twist decomposition), in -pi..pi.
pub fn twist_angle(q: Quat, axis: Vec3) -> f32 {
    let q = if q.w < 0. { -q } else { q };
    let p = Vec3::new(q.x, q.y, q.z).dot(axis);
    2. * p.atan2(q.w)
}
/// `a` wrapped to -pi..pi.
pub fn wrap_angle(a: f32) -> f32 {
    let t = std::f32::consts::TAU;
    a - t * ((a + std::f32::consts::PI) / t).floor()
}
/// `a` limited to `[lo, hi]` on the circle: outside, the nearer bound.
pub fn clamp_circular(a: f32, lo: f32, hi: f32) -> f32 {
    let a = wrap_angle(a);
    let inside = |x: f32| x >= lo && x <= hi;
    if inside(a) || inside(a + std::f32::consts::TAU) || inside(a - std::f32::consts::TAU) {
        return if inside(a) { a } else if inside(a + std::f32::consts::TAU) { a + std::f32::consts::TAU } else { a - std::f32::consts::TAU };
    }
    if wrap_angle(a - lo).abs() <= wrap_angle(a - hi).abs() { lo } else { hi }
}
/// Split `q` into swing * twist, the twist about the unit `axis`.
pub fn swing_twist(q: Quat, axis: Vec3) -> (Quat, f32) {
    let t = twist_angle(q, axis);
    ((q * Quat::from_axis_angle(axis, t).inverse()).normalize(), t)
}
/// Limit `q` to at most `max` radians of rotation (shortest path).
pub fn limit_angle(q: Quat, max: f32) -> Quat {
    let q = if q.w < 0. { -q } else { q };
    let a = q.angle_between(Quat::IDENTITY);
    if a <= max { q } else { Quat::IDENTITY.slerp(q, max / a) }
}

/// The elbow hint of a hand pose: behind the wrist along the hand's forward axis by the forearm length, then down
/// by half of it (`down` = world down).
pub fn elbow_hint(wrist: Vec3, wrist_rot: Quat, hand_forward_local: Vec3, fore_len: f32, down: Vec3) -> Vec3 {
    wrist - (wrist_rot * hand_forward_local) * fore_len + down.normalize() * (0.5 * fore_len)
}

/// Solve one arm. `world` are the world matrices of the sampled pose (column form), `parent_world(i)` must be the
/// world of a joint's parent in that same pose (for the upper arm: unchanged by the solve).
pub fn solve(world: &[Mat4], parents: &[i32], chain: &ArmChain, target: &ArmTarget, limits: &ArmLimits, down: Vec3) -> crate::Result<IkResult> {
    crate::need(target.position.is_finite(), || "arm ik: nonfinite target".into())?;
    let (ws, we, ww) = (world[chain.upper], world[chain.fore], world[chain.wrist]);
    let (ps, pe, pw) = (pos_of(&ws), pos_of(&we), pos_of(&ww));
    let (l1, l2) = ((pe - ps).length(), (pw - pe).length());
    crate::need(l1 > 1e-5 && l2 > 1e-5, || "arm ik: zero bone length".into())?;
    // Elbow range: interior angle = pi - flex.
    let reach = |flex: f32| (l1 * l1 + l2 * l2 + 2. * l1 * l2 * flex.cos()).sqrt();
    let (d_min, d_max) = (reach(limits.elbow_flex[1]), reach(limits.elbow_flex[0]));
    let to = target.position - ps;
    let dist = to.length();
    let mut reached = dist >= d_min - 1e-4 && dist <= d_max + 1e-4;
    let dir = if dist > 1e-6 { to / dist } else { (pw - ps).normalize() };
    let d = dist.clamp(d_min, d_max);
    // The pole and the bend plane.
    let wrist_goal_rot = target.rotation.unwrap_or_else(|| rot_of(&ww));
    let hint = target.pole.unwrap_or_else(|| elbow_hint(target.position, wrist_goal_rot, chain.hand_forward, l2, down));
    let mut bend = (hint - ps) - dir * (hint - ps).dot(dir);
    if bend.length_squared() < 1e-10 {
        bend = down - dir * down.dot(dir);
    }
    if bend.length_squared() < 1e-10 {
        bend = dir.any_orthonormal_vector();
    }
    let bend = bend.normalize();
    let cos_a = ((l1 * l1 + d * d - l2 * l2) / (2. * l1 * d)).clamp(-1., 1.);
    let a = cos_a.acos();
    let mut e2 = ps + (dir * a.cos() + bend * a.sin()) * l1;
    let mut w2 = ps + dir * d;
    // Shoulder cone (in the clavicle's frame).
    if let Some(c) = chain.clavicle {
        let rest = (rot_of(&world[c]) * chain.rest_dir_in_clavicle).normalize();
        let u2 = (e2 - ps).normalize();
        let ang = u2.angle_between(rest);
        if ang > limits.shoulder_cone {
            let axis = rest.cross(u2);
            let axis = if axis.length_squared() > 1e-10 { axis.normalize() } else { rest.any_orthonormal_vector() };
            let back = Quat::from_axis_angle(axis, limits.shoulder_cone - ang);
            e2 = ps + back * (e2 - ps);
            w2 = ps + back * (w2 - ps);
            reached = false;
        }
    }
    // Upper arm: align (bone, hinge).
    let (u, v) = (pe - ps, pw - pe);
    let hinge_now = {
        let h = u.cross(v);
        if h.length_squared() > 1e-8 * u.length_squared() * v.length_squared() { h.normalize() } else { (rot_of(&we) * chain.hinge_in_fore).normalize() }
    };
    let (u2, v2) = (e2 - ps, w2 - e2);
    let hinge_new = {
        let h = u2.cross(v2);
        if h.length_squared() > 1e-8 * u2.length_squared() * v2.length_squared() { h.normalize() } else { hinge_now }
    };
    // Aligning hinge to hinge keeps the elbow's bending sense (u x v): the elbow never hyperextends, the pole only
    // turns the upper arm about the shoulder-target line.
    let d1 = align(u, hinge_now, u2, hinge_new);
    let ws2 = rotate_about(&ws, d1, ps);
    let we_a = rotate_about(&we, d1, ps);
    let ww_a = rotate_about(&ww, d1, ps);
    // Forearm: about the hinge from the moved wrist to the goal.
    let pe_a = pos_of(&we_a);
    let d2 = Quat::from_rotation_arc((pos_of(&ww_a) - pe_a).normalize(), (w2 - pe_a).normalize());
    let we_b = rotate_about(&we_a, d2, pe_a);
    let ww_c = rotate_about(&ww_a, d2, pe_a);
    // Pronation: the hand goal's roll about the forearm axis, measured anatomically from full supination (the palm
    // toward the side the elbow bends to), limited to the pronation range. The forearm bone takes the roll halfway
    // between mid-position and the goal (the clip's forearm roll is replaced), the wrist twists the rest, so neither
    // the elbow nor the wrist carries the whole roll.
    let axis = (pos_of(&ww_c) - pe_a).normalize_or_zero();
    let bend = hinge_new.cross(axis).normalize_or_zero();
    let (d3, goal_c) = if axis == Vec3::ZERO || bend == Vec3::ZERO {
        (Quat::IDENTITY, wrist_goal_rot)
    } else {
        let supinated = align(chain.hand_forward, chain.hand_dorsal, axis, -bend);
        let sense = chain.pronation_sense;
        let pron = |q: Quat| wrap_angle(sense * twist_angle((q * supinated.inverse()).normalize(), axis));
        let [lo, hi] = limits.pronation;
        let goal_p = pron(wrist_goal_rot);
        let clamped = clamp_circular(goal_p, lo, hi);
        let goal_c = (Quat::from_axis_angle(axis, sense * (clamped - goal_p)) * wrist_goal_rot).normalize();
        let fore_p = 0.5 * (clamped + 0.5 * (lo + hi));
        let now_p = pron(rot_of(&we_b) * chain.neutral_wrist);
        (Quat::from_axis_angle(axis, sense * wrap_angle(fore_p - now_p)), goal_c)
    };
    let we2 = rotate_about(&we_b, d3, pe_a);
    let ww_b = rotate_about(&ww_c, d3, pe_a);
    // Wrist: from the neutral wrist-in-forearm, the swing limited to the wrist cone and the twist to the wrist's
    // share of the roll.
    let fore_rot = rot_of(&we2);
    let neutral = (fore_rot * chain.neutral_wrist).normalize();
    let hand = if axis == Vec3::ZERO {
        neutral * limit_angle(neutral.inverse() * goal_c, limits.wrist)
    } else {
        let (swing, twist) = swing_twist((goal_c * neutral.inverse()).normalize(), axis);
        (limit_angle(swing, limits.wrist) * Quat::from_axis_angle(axis, twist.clamp(-limits.wrist_twist, limits.wrist_twist)) * neutral).normalize()
    };
    let goal_rel = fore_rot.inverse() * wrist_goal_rot;
    let rel = (fore_rot.inverse() * hand).normalize();
    let wrist_miss = rel.angle_between(goal_rel);
    let (sc, _, tr) = ww_b.to_scale_rotation_translation();
    let ww2 = Mat4::from_scale_rotation_translation(sc, (fore_rot * rel).normalize(), tr);
    // Locals. Joints between the three (twist helpers) keep their locals: they turn rigidly with the joint above
    // them, so a parent's new world is its old world turned by the rotations of the arm joints it hangs below.
    let below = |i: usize, root: usize| {
        let mut p = i as i32;
        while p >= 0 {
            if p as usize == root {
                return true;
            }
            p = parents[p as usize];
        }
        false
    };
    crate::need(below(chain.fore, chain.upper) && below(chain.wrist, chain.fore) && chain.fore != chain.upper && chain.wrist != chain.fore, || "arm ik: chain is not upper > fore > wrist".into())?;
    let moved = |i: usize| -> Mat4 {
        let mut m = world[i];
        if below(i, chain.upper) {
            m = rotate_about(&m, d1, ps);
        }
        if below(i, chain.fore) {
            m = rotate_about(&m, d2, pe_a);
            m = rotate_about(&m, d3, pe_a);
        }
        m
    };
    let pu = parents[chain.upper];
    let pw_upper = if pu >= 0 { world[pu as usize] } else { Mat4::IDENTITY };
    let upper = pw_upper.inverse() * ws2;
    let fore = moved(parents[chain.fore] as usize).inverse() * we2;
    let wrist = moved(parents[chain.wrist] as usize).inverse() * ww2;
    let solved = pos_of(&ww2);
    let flex = std::f32::consts::PI - (ps - pos_of(&we2)).angle_between(solved - pos_of(&we2));
    Ok(IkResult { upper, fore, wrist, reached, miss: (solved - target.position).length(), elbow_flex: flex, wrist_miss })
}

// ---------------------------------------------------------------------------------------------------------------
// Arm target paths (test data).

/// A keyed arm path (`data/arm_paths.json`): wrist targets relative to the shoulder, in the hero's body frame
/// (x = the hero's right, y = forward, z = up), in arm lengths (1 = upper arm + forearm), so one path fits every
/// class. Hand orientation: palm direction and finger direction in the same body frame.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ArmPath {
    pub name: String,
    pub label: String,
    pub keys: Vec<ArmKey>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ArmKey {
    pub t: f32,
    /// Right-arm target (x right, y forward, z up) in arm lengths from the shoulder; the left arm mirrors x.
    pub at: [f32; 3],
    /// Finger direction (body frame), default forward.
    #[serde(default)]
    pub fingers: Option<[f32; 3]>,
    /// Palm normal (body frame), default inward (toward the body midline) for the right hand: -x.
    #[serde(default)]
    pub palm: Option<[f32; 3]>,
}
impl ArmPath {
    pub fn duration(&self) -> f32 {
        self.keys.last().map_or(0., |k| k.t)
    }
    /// The key values at `t` (smoothstep between keys): (target, fingers, palm), body frame, right arm.
    pub fn at(&self, t: f32) -> (Vec3, Vec3, Vec3) {
        let get = |k: &ArmKey| {
            (Vec3::from_array(k.at), Vec3::from_array(k.fingers.unwrap_or([0., 1., 0.])).normalize(), Vec3::from_array(k.palm.unwrap_or([-1., 0., 0.])).normalize())
        };
        if self.keys.is_empty() {
            return (Vec3::new(0., 0.5, 0.), Vec3::Y, -Vec3::X);
        }
        let k = self.keys.partition_point(|k| k.t <= t);
        if k == 0 {
            return get(&self.keys[0]);
        }
        if k >= self.keys.len() {
            return get(&self.keys[self.keys.len() - 1]);
        }
        let (a, b) = (get(&self.keys[k - 1]), get(&self.keys[k]));
        let (ta, tb) = (self.keys[k - 1].t, self.keys[k].t);
        let w = if tb > ta { ((t - ta) / (tb - ta)).clamp(0., 1.) } else { 1. };
        let w = w * w * (3. - 2. * w);
        (a.0.lerp(b.0, w), a.1.lerp(b.1, w).normalize(), a.2.lerp(b.2, w).normalize())
    }
}
