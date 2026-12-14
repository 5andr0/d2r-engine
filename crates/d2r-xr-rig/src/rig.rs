//! vrhands phase 1: the arm and hand joints of an installed hero skeleton ([`HeroRig::classify`]) and the
//! per-joint axis frames the retargeting uses.
//!
//! Classification is structural: the wrist is the side's joint with at least three finger-like children; the forearm,
//! upper arm and clavicle are its next ancestors that are not twist joints; each finger chain follows finger-like
//! children. Names give only the side and, where present, the finger (thumb/tmb, index/ind, ...); letter-named
//! chains (classic rigs, finger_A..D) are ordered by knuckle distance from the thumb. Each driven finger joint gets a canonical frame in its own local axes, built from the bind
//! geometry: +Z back along the bone (toward the wrist), +Y out of the back of the hand, X = Y x Z (the OpenXR joint
//! convention), so a canonical rotation means the same motion on every class whatever its authored joint axes.

use crate::census::{bind_world, mat};
use crate::hand::{CanonicalHand, Finger, Side};
use d2r_animation::Skeleton;
use glam::{Mat3, Mat4, Quat, Vec3};

/// One driven finger chain.
#[derive(Clone, Debug, PartialEq)]
pub struct FingerRig {
    pub finger: Finger,
    /// Driven joints, base first: thumb [CMC, MCP, IP], long fingers [MCP, PIP, DIP]; fewer when the rig has fewer.
    pub joints: Vec<usize>,
    /// Joints of the chain that are not driven (metacarpals of the long fingers, tips, ends), base first.
    pub passive: Vec<usize>,
    /// The canonical frame of each driven joint in its local axes (columns X, Y, Z).
    pub frames: Vec<Mat3>,
    /// The bind flexion of each driven joint relative to the previous bone (radians, positive toward the palm): the
    /// reference (open hand) removes it.
    pub bind_flex: Vec<f32>,
    /// The reference (open OpenXR hand) of each driven joint relative to its bind, as a rotation in the joint's
    /// canonical axes: the retargeted local is `bind x C (reference D) C^-1`. Long fingers and the thumb MCP and IP:
    /// Rx(bind flexion) (the bind flexion removed). Thumb base (CMC): the rotation from the hero's bind thumb to the
    /// canonical rest thumb of the OpenXR hand ([`crate::hand::CanonicalHand`]) placed in the hero's hand frame, so
    /// abduction 0 means the same thumb direction on every rig whatever its bind thumb spread.
    pub reference: Vec<Quat>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ArmRig {
    pub clavicle: Option<usize>,
    pub upper: usize,
    pub fore: usize,
    pub wrist: usize,
    /// Other joints in the arm subtrees that the layer leaves to the hierarchy (twist helpers, attachments).
    pub helpers: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HandRig {
    pub side: Side,
    pub arm: ArmRig,
    pub fingers: Vec<FingerRig>,
    /// The hand's forward (wrist to the middle knuckle) and back-of-hand axes in the wrist joint's local frame.
    pub forward_local: Vec3,
    pub dorsal_local: Vec3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeroRig {
    pub name: String,
    pub bones: usize,
    pub hands: Vec<HandRig>,
    /// What the census found missing or merged (for the wiki table).
    pub notes: Vec<String>,
    /// World up of the rig (bind).
    pub up: Vec3,
    /// +1 when the hero faces `up x right` (right = left to right upper arm), -1 when it faces the opposite way
    /// (a left-handed rig space): from the toes (forward of their parent joints) in the bind pose; +1 without toes.
    pub forward_sign: f32,
}

/// Name tokens: lower case, split at `_`, space, `-`, `.` and between letters and digits.
pub fn tokens(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut digit = false;
    for ch in name.chars() {
        if matches!(ch, '_' | ' ' | '-' | '.') {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            continue;
        }
        let d = ch.is_ascii_digit();
        if !cur.is_empty() && d != digit {
            out.push(std::mem::take(&mut cur));
        }
        digit = d;
        cur.push(ch.to_ascii_lowercase());
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}
/// The side of a joint name (`R_`, `_r`, `right`, `L_`, ...).
pub fn side_of(name: &str) -> Option<Side> {
    let t = tokens(name);
    if t.iter().any(|x| x == "r" || x == "right" || x == "rt") {
        Some(Side::Right)
    } else if t.iter().any(|x| x == "l" || x == "left" || x == "lf") {
        Some(Side::Left)
    } else {
        None
    }
}
/// The part a joint name denotes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Clavicle,
    Upper,
    Fore,
    Wrist,
    Finger(Finger),
    Other,
}
pub fn part_of(name: &str) -> Part {
    let t = tokens(name);
    let has = |w: &[&str]| t.iter().any(|x| w.contains(&x.as_str()));
    let helper = has(&["twist", "roll", "helper", "attach", "weapon", "shield", "fx", "end", "nub", "tip", "socket", "bow", "prop"]);
    if helper {
        return Part::Other;
    }
    if has(&["thumb"]) {
        Part::Finger(Finger::Thumb)
    } else if has(&["index", "pointer"]) {
        Part::Finger(Finger::Index)
    } else if has(&["middle", "mid"]) {
        Part::Finger(Finger::Middle)
    } else if has(&["ring"]) {
        Part::Finger(Finger::Ring)
    } else if has(&["pinky", "little", "pinkie"]) {
        Part::Finger(Finger::Little)
    } else if has(&["clavicle", "clav", "collar", "collarbone"]) {
        Part::Clavicle
    } else if has(&["forearm", "lowerarm", "elbow", "lowarm"]) {
        Part::Fore
    } else if has(&["upperarm", "uparm", "shoulder", "arm", "humerus"]) {
        Part::Upper
    } else if has(&["hand", "wrist", "palm"]) {
        Part::Wrist
    } else {
        Part::Other
    }
}
fn is_tip(name: &str) -> bool {
    tokens(name).iter().any(|x| matches!(x.as_str(), "end" | "nub" | "tip"))
}
/// The knuckle (first non-metacarpal joint) of a finger chain.
fn knuckle_of(names: &[&str], chain: &[usize]) -> usize {
    chain.iter().copied().find(|&j| !tokens(names[j]).iter().any(|t| t == "metacarpal")).unwrap_or(chain[0])
}

/// Column-vector world bind matrices and helpers.
struct Bind {
    world: Vec<Mat4>,
}
impl Bind {
    fn p(&self, i: usize) -> Vec3 {
        self.world[i].w_axis.truncate()
    }
    fn rot(&self, i: usize) -> Quat {
        let (_, r, _) = self.world[i].to_scale_rotation_translation();
        r.normalize()
    }
}

fn descendants(s: &Skeleton, root: usize) -> Vec<usize> {
    let mut inside = vec![false; s.bones.len()];
    inside[root] = true;
    let mut out = Vec::new();
    for (i, b) in s.bones.iter().enumerate() {
        if b.parent >= 0 && inside[b.parent as usize] {
            inside[i] = true;
            out.push(i);
        }
    }
    out
}
pub fn is_descendant(s: &Skeleton, i: usize, root: usize) -> bool {
    let mut p = i as i32;
    while p >= 0 {
        if p as usize == root {
            return true;
        }
        p = s.bones[p as usize].parent;
    }
    false
}

/// Name tokens that mark a finger joint (any naming family of the installed heroes).
const FINGER_TOKENS: [&str; 15] = ["finger", "thumb", "tmb", "ind", "index", "mid", "middle", "rng", "ring", "pnk", "pinky", "pinkie", "little", "metacarpal", "fngr"];
fn finger_like(name: &str) -> bool {
    tokens(name).iter().any(|t| FINGER_TOKENS.contains(&t.as_str()))
}
fn is_twist(name: &str) -> bool {
    tokens(name).iter().any(|t| matches!(t.as_str(), "twist" | "roll"))
}
/// The finger a name states, if it states one (`ind`, `index`, `thumb`, `tmb`, ...).
fn named_finger(name: &str) -> Option<Finger> {
    let t = tokens(name);
    let has = |w: &[&str]| t.iter().any(|x| w.contains(&x.as_str()));
    if has(&["thumb", "tmb"]) {
        Some(Finger::Thumb)
    } else if has(&["index", "ind"]) {
        Some(Finger::Index)
    } else if has(&["middle", "mid"]) {
        Some(Finger::Middle)
    } else if has(&["ring", "rng"]) {
        Some(Finger::Ring)
    } else if has(&["pinky", "pinkie", "pnk", "little"]) {
        Some(Finger::Little)
    } else {
        None
    }
}

impl HeroRig {
    /// Classify the arm and hand joints of an installed hero skeleton, by structure (the installed heroes use three
    /// naming families, see the census): the wrist is the joint of a side with at least three finger chains below
    /// it as direct children; the forearm, upper arm and clavicle are its next ancestors that are no twist helpers;
    /// a finger chain follows the finger-named children down. The finger a chain is comes from its name (`ind`,
    /// `hand_index_01`, `tmb`) or, for letter-named chains (`finger_A..D`), from the order of their knuckles away from
    /// the thumb.
    pub fn classify(s: &Skeleton) -> crate::Result<Self> {
        let bind = Bind { world: bind_world(s) };
        let names: Vec<&str> = s.bones.iter().map(|b| b.name.as_str()).collect();
        let n = names.len();
        let mut children = vec![Vec::new(); n];
        for (i, b) in s.bones.iter().enumerate() {
            if b.parent >= 0 {
                children[b.parent as usize].push(i);
            }
        }
        let mut notes = Vec::new();
        let up = rig_up(s, &bind);
        let mut hands = Vec::new();
        for side in Side::BOTH {
            let roots_of = |w: usize| -> Vec<usize> { children[w].iter().copied().filter(|&c| finger_like(names[c])).collect() };
            let wrists: Vec<usize> = (0..n).filter(|&i| side_of(names[i]) == Some(side) && roots_of(i).len() >= 3).collect();
            let Some(&wrist) = wrists.first() else {
                notes.push(format!("{side:?}: no joint with three finger chains"));
                continue;
            };
            if wrists.len() > 1 {
                notes.push(format!("{side:?}: {} wrist candidates, took {}", wrists.len(), names[wrist]));
            }
            // Arm: the next non-twist ancestors.
            let mut up_chain = Vec::new();
            let mut p = s.bones[wrist].parent;
            let mut skipped = Vec::new();
            while p >= 0 && up_chain.len() < 3 {
                let j = p as usize;
                if is_twist(names[j]) {
                    skipped.push(j);
                } else {
                    up_chain.push(j);
                }
                p = s.bones[j].parent;
            }
            crate::need(up_chain.len() >= 2, || format!("{side:?}: wrist {} has no forearm and upper arm", names[wrist]))?;
            let (fore, upper, clavicle) = (up_chain[0], up_chain[1], up_chain.get(2).copied());
            if !skipped.is_empty() {
                notes.push(format!("{side:?}: twist joints inside the arm chain: {}", skipped.iter().map(|&j| names[j]).collect::<Vec<_>>().join(", ")));
            }
            // Finger chains.
            let mut chains: Vec<Vec<usize>> = Vec::new();
            for r in roots_of(wrist) {
                let mut chain = vec![r];
                let mut cur = r;
                loop {
                    let next: Vec<usize> = children[cur].iter().copied().filter(|&c| finger_like(names[c]) || is_tip(names[c])).collect();
                    match next.first() {
                        Some(&c) => {
                            chain.push(c);
                            cur = c;
                        }
                        None => break,
                    }
                }
                chains.push(chain);
            }
            // Finger identity.
            let mut ids: Vec<Option<Finger>> = chains.iter().map(|c| c.iter().find_map(|&j| named_finger(names[j]))).collect();
            let thumb = ids.iter().position(|f| *f == Some(Finger::Thumb));
            if ids.iter().any(|f| f.is_none()) {
                // Letter-named chains: order the long ones by their knuckle distance from the thumb.
                let Some(t) = thumb else {
                    return Err(crate::Error::Invalid(format!("{side:?}: finger chains without names and no thumb")));
                };
                let tp = bind.p(chains[t][chains[t].len().min(2) - 1]);
                let mut long: Vec<usize> = (0..chains.len()).filter(|&k| k != t && ids[k].is_none()).collect();
                long.sort_by(|&a, &b| {
                    let da = (bind.p(knuckle_of(&names, &chains[a])) - tp).length();
                    let db = (bind.p(knuckle_of(&names, &chains[b])) - tp).length();
                    da.total_cmp(&db)
                });
                let free: Vec<Finger> = Finger::ALL[1..].iter().copied().filter(|f| !ids.contains(&Some(*f))).collect();
                crate::need(long.len() <= free.len(), || format!("{side:?}: {} unnamed finger chains", long.len()))?;
                for (k, f) in long.iter().zip(&free) {
                    ids[*k] = Some(*f);
                }
                notes.push(format!(
                    "{side:?}: letter-named fingers by knuckle distance from the thumb: {}",
                    long.iter().map(|&k| format!("{} = {}", names[chains[k][0]], ids[k].unwrap().name())).collect::<Vec<_>>().join(", ")
                ));
            }
            let mut fingers = Vec::new();
            for f in Finger::ALL {
                let Some(k) = ids.iter().position(|x| *x == Some(f)) else {
                    notes.push(format!("{side:?} {}: missing", f.name()));
                    continue;
                };
                let chain = &chains[k];
                // Metacarpals stay passive; then three driven joints; what follows (tips, ends) is passive.
                let meta: Vec<usize> = if f == Finger::Thumb { Vec::new() } else { chain.iter().copied().take_while(|&j| tokens(names[j]).iter().any(|t| t == "metacarpal")).collect() };
                let rest: Vec<usize> = chain[meta.len()..].to_vec();
                let driven: Vec<usize> = rest.iter().copied().take(3).collect();
                let mut passive = meta.clone();
                passive.extend(rest.iter().copied().skip(3));
                if driven.len() < 3 {
                    notes.push(format!("{side:?} {}: {} segments", f.name(), driven.len()));
                }
                if !meta.is_empty() {
                    notes.push(format!("{side:?} {}: metacarpal {}", f.name(), meta.iter().map(|&j| names[j]).collect::<Vec<_>>().join(", ")));
                }
                fingers.push(FingerRig { finger: f, joints: driven, passive, frames: Vec::new(), bind_flex: Vec::new(), reference: Vec::new() });
            }
            let in_arm: Vec<usize> = descendants(s, upper);
            let helpers: Vec<usize> = in_arm
                .iter()
                .copied()
                .filter(|&i| i != fore && i != wrist && !fingers.iter().any(|f| f.joints.contains(&i) || f.passive.contains(&i)))
                .collect();
            let arm = ArmRig { clavicle, upper, fore, wrist, helpers };
            let mut hand = HandRig { side, arm, fingers, forward_local: Vec3::Z, dorsal_local: Vec3::Y };
            frame_hand(s, &bind, &mut hand)?;
            hands.push(hand);
        }
        let forward_sign = forward_sign(s, &bind, &hands, up, &mut notes);
        Ok(Self { name: s.name.clone(), bones: s.bones.len(), hands, notes, up, forward_sign })
    }
    /// The census record of this rig (joint names, chains, bind flexion, frames) for the dump and the wiki tables.
    pub fn to_json(&self, s: &Skeleton) -> serde_json::Value {
        let n = |i: usize| s.bones[i].name.clone();
        let v = |v: Vec3| [v.x, v.y, v.z];
        let hands: Vec<serde_json::Value> = self
            .hands
            .iter()
            .map(|h| {
                let fingers: Vec<serde_json::Value> = h
                    .fingers
                    .iter()
                    .map(|f| {
                        serde_json::json!({
                            "finger": f.finger.name(),
                            "joints": f.joints.iter().map(|&j| n(j)).collect::<Vec<_>>(),
                            "passive": f.passive.iter().map(|&j| n(j)).collect::<Vec<_>>(),
                            "bind_flex_deg": f.bind_flex.iter().map(|x| x.to_degrees()).collect::<Vec<_>>(),
                            "reference_deg": f.reference.iter().map(|q| q.angle_between(Quat::IDENTITY).to_degrees()).collect::<Vec<_>>(),
                            "frames_xyz_local": f.frames.iter().map(|m| [v(m.x_axis), v(m.y_axis), v(m.z_axis)]).collect::<Vec<_>>(),
                        })
                    })
                    .collect();
                serde_json::json!({
                    "side": format!("{:?}", h.side),
                    "clavicle": h.arm.clavicle.map(n), "upper": n(h.arm.upper), "fore": n(h.arm.fore), "wrist": n(h.arm.wrist),
                    "helpers": h.arm.helpers.iter().map(|&j| n(j)).collect::<Vec<_>>(),
                    "forward_local": v(h.forward_local), "dorsal_local": v(h.dorsal_local),
                    "fingers": fingers,
                })
            })
            .collect();
        serde_json::json!({"name": self.name, "bones": self.bones, "up": v(self.up), "forward_sign": self.forward_sign, "notes": self.notes, "hands": hands})
    }
    pub fn hand(&self, side: Side) -> Option<&HandRig> {
        self.hands.iter().find(|h| h.side == side)
    }
    /// Every joint whose local transform the layer may write (arm chains and driven finger joints).
    pub fn written(&self) -> Vec<usize> {
        let mut v = Vec::new();
        for h in &self.hands {
            v.extend([h.arm.upper, h.arm.fore, h.arm.wrist]);
            for f in &h.fingers {
                v.extend(&f.joints);
            }
        }
        v.sort_unstable();
        v.dedup();
        v
    }
}

/// The facing sign of the rig (see [`HeroRig::forward_sign`]).
fn forward_sign(s: &Skeleton, bind: &Bind, hands: &[HandRig], up: Vec3, notes: &mut Vec<String>) -> f32 {
    let (Some(l), Some(r)) = (hands.iter().find(|h| h.side == Side::Left), hands.iter().find(|h| h.side == Side::Right)) else {
        return 1.;
    };
    let right = bind.p(r.arm.upper) - bind.p(l.arm.upper);
    let right = (right - up * right.dot(up)).normalize_or_zero();
    let forward = up.cross(right);
    let mut sum = 0.;
    let mut n = 0;
    for (i, b) in s.bones.iter().enumerate() {
        if b.parent < 0 || !tokens(&b.name).iter().any(|t| matches!(t.as_str(), "toe" | "toes" | "ball")) {
            continue;
        }
        let d = bind.p(i) - bind.p(b.parent as usize);
        let d = d - up * d.dot(up);
        if d.length() > 1e-6 {
            sum += d.normalize().dot(forward);
            n += 1;
        }
    }
    if n == 0 {
        notes.push("no toe joints: facing assumed up x right".into());
        return 1.;
    }
    let sign = if sum >= 0. { 1. } else { -1. };
    notes.push(format!("facing {} up x right ({n} toe joints, mean cos {:.2})", if sign > 0. { "along" } else { "against" }, sum / n as f32));
    sign
}

/// The rig's up axis: from the feet to the head in the bind pose (the axis with the largest extent sign by the
/// head-most joint, snapped to a coordinate axis).
fn rig_up(s: &Skeleton, bind: &Bind) -> Vec3 {
    let head = s.bones.iter().position(|b| tokens(&b.name).iter().any(|t| t == "head"));
    let root = 0usize;
    let d = match head {
        Some(h) => bind.p(h) - bind.p(root),
        None => Vec3::Z,
    };
    let a = d.abs();
    if a.z >= a.x && a.z >= a.y {
        Vec3::Z * d.z.signum()
    } else if a.y >= a.x {
        Vec3::Y * d.y.signum()
    } else {
        Vec3::X * d.x.signum()
    }
}

/// The next joint of a chain or, for the last driven joint, its passive successor or the bone direction it already
/// had: the bone direction of each driven joint (world, bind).
fn bone_dir(s: &Skeleton, bind: &Bind, f: &FingerRig, k: usize) -> Vec3 {
    let j = f.joints[k];
    let next = f.joints.get(k + 1).copied().or_else(|| f.passive.iter().copied().find(|&p| s.bones[p].parent == j as i32));
    match next {
        Some(n) if (bind.p(n) - bind.p(j)).length() > 1e-6 => (bind.p(n) - bind.p(j)).normalize(),
        _ => {
            // The last joint without a child: continue the previous bone.
            if k > 0 {
                (bind.p(j) - bind.p(f.joints[k - 1])).normalize()
            } else {
                let p = s.bones[j].parent.max(0) as usize;
                (bind.p(j) - bind.p(p)).normalize_or_zero()
            }
        }
    }
}

fn frame_hand(s: &Skeleton, bind: &Bind, h: &mut HandRig) -> crate::Result<()> {
    let w = h.arm.wrist;
    let pw = bind.p(w);
    let knuckle = |f: Finger| h.fingers.iter().find(|x| x.finger == f).and_then(|x| x.joints.first().copied()).map(|j| bind.p(j));
    let mid = knuckle(Finger::Middle).or(knuckle(Finger::Ring)).or(knuckle(Finger::Index));
    let (Some(mid), Some(index), Some(little)) = (mid, knuckle(Finger::Index).or(knuckle(Finger::Middle)), knuckle(Finger::Little).or(knuckle(Finger::Ring))) else {
        return Err(crate::Error::Invalid(format!("{:?} hand: not enough fingers to frame", h.side)));
    };
    let forward = (mid - pw).normalize();
    // Dorsal: right hand = (little - w) x (index - w), the left hand the opposite (module hand: OpenXR convention).
    let dorsal = ((little - pw).cross(index - pw) * h.side.sign()).normalize();
    let dorsal = (dorsal - forward * dorsal.dot(forward)).normalize();
    let wr = bind.rot(w).inverse();
    h.forward_local = (wr * forward).normalize();
    h.dorsal_local = (wr * dorsal).normalize();
    let rest_thumb = CanonicalHand::new(h.side).rest[0];
    // Canonical wrist axes in the hero hand (X = Y x Z, Y = back of the hand, Z = -forward).
    let hand_frame = Quat::from_mat3(&Mat3::from_cols(dorsal.cross(-forward), dorsal, -forward)).normalize();
    // Thumb roll: the canonical rest thumb's up (nail side) in the hero hand. The palm-offset rule (`thumb_up`) flips
    // on rigs whose thumb base sits below the palm plane (Amazon), and the installed clips bend the thumb MCP and IP
    // about this axis within a few degrees on most rigs (wiki: VR hands and arms on hero rigs vr-hands 1212).
    let thumb_up_hero = hand_frame * rest_thumb * Vec3::Y;
    for f in &mut h.fingers {
        f.frames.clear();
        f.bind_flex.clear();
        f.reference.clear();
        let mut prev = if f.finger == Finger::Thumb { None } else { Some(forward) };
        // Long fingers: previous bone = the passive metacarpal when present.
        if f.finger != Finger::Thumb {
            if let Some(&m) = f.passive.iter().find(|&&p| s.bones[f.joints[0]].parent == p as i32) {
                let d = bind.p(f.joints[0]) - bind.p(m);
                if d.length() > 1e-6 {
                    prev = Some(d.normalize());
                }
            }
        }
        for k in 0..f.joints.len() {
            let j = f.joints[k];
            let b = bone_dir(s, bind, f, k);
            let up = if f.finger == Finger::Thumb { thumb_up_hero } else { dorsal };
            let z = -b;
            let y = (up - z * up.dot(z)).normalize();
            let x = y.cross(z);
            let r = bind.rot(j).inverse();
            let frame = Mat3::from_cols(r * x, r * y, r * z);
            // Bind flexion relative to the previous bone about X (positive toward the palm, i.e. -Y).
            let flex = match prev {
                Some(p) => {
                    let p2 = p - x * p.dot(x);
                    let b2 = b - x * b.dot(x);
                    if p2.length_squared() > 1e-8 && b2.length_squared() > 1e-8 {
                        let (p2, b2) = (p2.normalize(), b2.normalize());
                        // Rotation from p2 to b2 about x; flexion toward the palm is a negative rotation about x.
                        -(p2.cross(b2).dot(x)).atan2(p2.dot(b2))
                    } else {
                        0.
                    }
                }
                None => 0.,
            };
            let reference = if f.finger == Finger::Thumb && k == 0 {
                // World frame of the hero's bind thumb base (canonical axes) and the canonical rest thumb in the hero
                // hand frame (canonical wrist axes: X = Y x Z, Y = back of the hand, Z = -forward).
                let bind_frame = Quat::from_mat3(&Mat3::from_cols(x, y, z)).normalize();
                (bind_frame.inverse() * hand_frame * rest_thumb).normalize()
            } else {
                Quat::from_rotation_x(flex)
            };
            f.frames.push(frame);
            f.bind_flex.push(flex);
            f.reference.push(reference);
            prev = Some(b);
        }
    }
    Ok(())
}

/// Local bind rotation (unit quaternion) of a joint.
pub fn bind_local_rotation(s: &Skeleton, i: usize) -> Quat {
    let b = &s.bones[i];
    crate::census::quat(b.local.rotation)
}
/// The world bind matrix of a joint (column form).
pub fn bind_world_of(s: &Skeleton, i: usize) -> Mat4 {
    mat(&s.bones[i].inverse).inverse()
}
