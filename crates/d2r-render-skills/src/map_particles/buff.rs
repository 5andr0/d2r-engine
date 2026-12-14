//! buff: the avatar root hook of the Sorceress state skills.
//!
//! The state skills themselves (Energy Shield 58, Frozen / Shiver / Chilling Armor 40 / 50 / 60, Enchant 52) are
//! castapi registry skills (`castapi::state`); their overlays follow the avatar root handed over here
//! by the scene ([`set_avatar_root`], arrow file, root-applied hook). The other scene hooks of the former
//! own live list ([`extend_catalogue_buffs`], [`apply_buffs`], [`attach_buff`]) do nothing now; the
//! scene owner may drop their lines.
use super::*;
use crate::map_avatar::{AvatarId, Avatars, PendingCast};
use std::sync::Mutex;

/// Avatar root of this frame: the active avatar's ground position and facing yaw (`actor_world` convention).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AvatarRoot {
    pub avatar: AvatarId,
    pub at: [f32; 3],
    pub yaw: f32,
}
/// The last root, the clock time it was reported at, and its velocity (world/s) over the viewer clock since the
/// previous call (zero after an avatar switch).
static ROOT: Mutex<Option<(AvatarRoot, f64, [f32; 3])>> = Mutex::new(None);

/// Hand the active avatar root to the cast streamer.
/// State overlays follow it; the latest call wins.
pub fn set_avatar_root(avatar: AvatarId, at: [f32; 3], yaw: f32) {
    set_root_at(avatar, at, yaw, super::cast::clock(0.0));
}

/// [`set_avatar_root`] at clock time `now` (s). Velocity = displacement / elapsed for the same avatar; an
/// unchanged clock keeps the previous velocity; another avatar starts at rest.
pub fn set_root_at(avatar: AvatarId, at: [f32; 3], yaw: f32, now: f64) {
    if let Ok(mut r) = ROOT.lock() {
        let velocity = match *r {
            Some((p, t, _)) if p.avatar == avatar && now > t => std::array::from_fn(|j| ((at[j] - p.at[j]) as f64 / (now - t)) as f32),
            Some((p, t, v)) if p.avatar == avatar && now <= t => v,
            _ => [0.0; 3],
        };
        *r = Some((AvatarRoot { avatar, at, yaw }, now, velocity));
    }
}

/// The last avatar root, if the hook reported one.
pub fn avatar_root() -> Option<AvatarRoot> {
    avatar_motion().map(|x| x.0)
}

/// The last avatar root and its velocity (world/s over the viewer clock), if the hook reported one.
pub fn avatar_motion() -> Option<(AvatarRoot, [f32; 3])> {
    ROOT.lock().ok().and_then(|r| r.map(|x| (x.0, x.2)))
}

/// Former scene hook (programs are packed and bound by the cast framework now): nothing to do.
pub fn extend_catalogue_buffs(_cat: &mut Catalogue, _repo: &Path) {}

/// Former scene hook (cast `apply` marks the registry state skills castable): nothing to do.
pub fn apply_buffs(_avatars: &mut Avatars) {}

/// Former scene hook: `false`, so the scene hands every state skill cast to cast `attach`.
pub fn attach_buff(_avatars: &Avatars, _c: &PendingCast) -> bool {
    false
}
