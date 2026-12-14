//! vrphase3 1212: first-person pieces of the hero rig (VR plan phase 3).
//!
//! - [`head_joint`]: the hero's head joint, found by structure and name (no name table per class);
//! - [`collapse_head`]: the head hidden for the first-person camera: the head joint's local basis scaled down to
//!   [`HEAD_COLLAPSE`], so every joint below it (face, hair, helmet bones) and every vertex skinned to them
//!   collapses onto the head joint (the neck top). The skin, the mesh and the materials are unchanged;
//! - [`eye_point`]: where the first-person eye sits relative to the head joint (AUTHORED offsets, see the constants);
//! - [`grip_target`]: an OpenXR controller grip pose (skeleton space) as the arm target of a hand.
//!
//! Matrices: column form (`glam`), as the rest of this crate; `d2r_animation::Matrix` arrays are the same numbers.

use crate::hand::Side;
use crate::ik::{ArmTarget, align};
use crate::rig::{HandRig, HeroRig, bind_world_of, is_descendant, side_of, tokens};
use d2r_animation::{Matrix, Skeleton};
use glam::{Mat4, Quat, Vec3};

/// The scale of the collapsed head (not 0: no exactly degenerate basis reaches the skinning normals).
pub const HEAD_COLLAPSE: f32 = 1e-3;
/// AUTHORED: the eye above the head joint, in arm lengths (upper arm + forearm). About 8 cm on a 0.62 m arm.
pub const EYE_UP: f32 = 0.13;
/// AUTHORED: the eye in front of the head joint, in arm lengths. About 10 cm on a 0.62 m arm.
pub const EYE_FORWARD: f32 = 0.16;
/// AUTHORED: the controller grip position (the palm centre of the closed hand, OpenXR `grip/pose`) lies this share of
/// the wrist-to-knuckle distance in front of the wrist joint.
pub const GRIP_PALM: f32 = 0.5;

fn depth(s: &Skeleton, i: usize) -> usize {
    let (mut d, mut p) = (0, s.bones[i].parent);
    while p >= 0 {
        d += 1;
        p = s.bones[p as usize].parent;
    }
    d
}

/// The head joint: a joint named `head` (a whole token, so not `forehead`), without a side, outside both arms and not
/// a helper (`end`, `nub`, `attach`, ...). The shallowest one wins (the head itself, not a face joint under it).
pub fn head_joint(s: &Skeleton, rig: &HeroRig) -> Option<usize> {
    let helper = ["end", "nub", "tip", "attach", "socket", "fx", "helper", "twist"];
    (0..s.bones.len())
        .filter(|&i| {
            let t = tokens(&s.bones[i].name);
            t.iter().any(|x| x == "head")
                && !t.iter().any(|x| helper.contains(&x.as_str()))
                && side_of(&s.bones[i].name).is_none()
                && !rig.hands.iter().any(|h| is_descendant(s, i, h.arm.upper))
        })
        .min_by_key(|&i| (depth(s, i), i))
}

/// Every joint below `head` (not the head joint itself).
pub fn head_subtree(s: &Skeleton, head: usize) -> Vec<usize> {
    (0..s.bones.len()).filter(|&i| i != head && is_descendant(s, i, head)).collect()
}

/// Hides the head: scales the head joint's local basis (keeps its position), so the head subtree collapses onto it.
pub fn collapse_head(local: &mut [Matrix], head: usize) {
    let m = &mut local[head];
    for r in 0..3 {
        for c in 0..3 {
            m[r * 4 + c] *= HEAD_COLLAPSE;
        }
    }
}

/// The first-person eye of a posed hero (skeleton space): the head joint moved [`EYE_UP`] arm lengths along `up` and
/// [`EYE_FORWARD`] along `forward` (both unit, the body frame of the pose).
pub fn eye_point(world: &[Mat4], head: usize, up: Vec3, forward: Vec3, arm_len: f32) -> Vec3 {
    world[head].w_axis.truncate() + up * (EYE_UP * arm_len) + forward * (EYE_FORWARD * arm_len)
}

/// The wrist-to-knuckle distance of a hand in the bind pose (wrist joint to the middle finger's first driven joint;
/// the index finger when the rig has no middle finger).
pub fn knuckle_distance(s: &Skeleton, h: &HandRig) -> f32 {
    let p = |i: usize| bind_world_of(s, i).w_axis.truncate();
    let f = h.fingers.iter().find(|f| f.finger == crate::hand::Finger::Middle).or_else(|| h.fingers.iter().find(|f| f.finger == crate::hand::Finger::Index));
    f.map_or(0., |f| (p(f.joints[0]) - p(h.arm.wrist)).length())
}

/// The finger direction and the palm normal (the side the palm faces) of an OpenXR grip orientation: `-Z` points
/// along the straightened index finger; `+X` leaves the palm on the left hand and enters it on the right hand
/// (OpenXR 1.1, "Standard pose identifiers", grip pose).
pub fn grip_axes(side: Side, q: Quat) -> (Vec3, Vec3) {
    let fingers = q * Vec3::NEG_Z;
    let palm = match side {
        Side::Left => q * Vec3::X,
        Side::Right => q * Vec3::NEG_X,
    };
    (fingers, palm)
}

/// The arm target of a controller grip pose in skeleton space: the wrist [`GRIP_PALM`] of the knuckle distance behind
/// the grip position along the fingers, the hand turned so its forward axis follows the fingers and its back faces
/// away from the palm.
pub fn grip_target(s: &Skeleton, h: &HandRig, position: Vec3, rotation: Quat) -> ArmTarget {
    let (fingers, palm) = grip_axes(h.side, rotation.normalize());
    grip_target_axes(s, h, position, fingers, palm)
}
/// [`grip_target`] from the grip axes (finger direction, palm normal) instead of the grip rotation: the form a grip
/// takes after a world-to-skeleton transform that may mirror (directions stay valid, a quaternion would not).
pub fn grip_target_axes(s: &Skeleton, h: &HandRig, position: Vec3, fingers: Vec3, palm: Vec3) -> ArmTarget {
    let fingers = fingers.normalize();
    let wrist = position - fingers * (GRIP_PALM * knuckle_distance(s, h));
    ArmTarget { position: wrist, rotation: Some(align(h.forward_local, h.dorsal_local, fingers, -palm)), pole: None }
}
