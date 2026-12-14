//! Stereo math: poses, the OpenXR field of view as an asymmetric reverse-Z projection, the per-eye view and the
//! tracking-to-world [`Anchor`].
//!
//! Conventions:
//! - tracking space (OpenXR): right-handed, metres, `+Y` up, the user initially looking along `-Z`;
//! - the game world as the engine's cameras see it (`Camera::frame`: `look_to_rh` with `+Y` up and
//!   `perspective_infinite_reverse_rh`): right-handed, `+Y` up, world units. The anchor is a rigid map (a turn about
//!   `+Y` and a translation) times one uniform scale, so no axis flips between the two;
//! - view space: right-handed, `-Z` forward; clip depth reversed (1 at the near plane, 0 at infinity), the convention
//!   of glam's `perspective_infinite_reverse_rh` the engine already uses.

use glam::{Mat4, Quat, Vec3, Vec4};
use serde::{Deserialize, Serialize};

/// A rigid pose (position, orientation `x, y, z, w`), as OpenXR `XrPosef`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pose {
    pub position: [f32; 3],
    pub orientation: [f32; 4],
}
impl Default for Pose {
    fn default() -> Self {
        Self::IDENTITY
    }
}
impl Pose {
    pub const IDENTITY: Pose = Pose { position: [0.; 3], orientation: [0., 0., 0., 1.] };
    pub fn new(position: Vec3, orientation: Quat) -> Self {
        Pose { position: position.to_array(), orientation: orientation.normalize().to_array() }
    }
    pub fn pos(&self) -> Vec3 {
        Vec3::from_array(self.position)
    }
    /// The orientation, normalised (identity for a zero or non-finite quaternion).
    pub fn rot(&self) -> Quat {
        let q = Quat::from_array(self.orientation);
        let n = q.length();
        if n.is_finite() && n > 1e-6 { q / n } else { Quat::IDENTITY }
    }
    /// The pose as a matrix (`parent_from_pose`).
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_rotation_translation(self.rot(), self.pos())
    }
    /// Linear position and spherical orientation interpolation.
    pub fn lerp(&self, o: &Pose, t: f32) -> Pose {
        Pose::new(self.pos().lerp(o.pos(), t), self.rot().slerp(o.rot(), t))
    }
}

/// A field of view as OpenXR `XrFovf`: the four half-angles in radians, `left` and `down` negative for a view that
/// contains its axis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Fov {
    pub left: f32,
    pub right: f32,
    pub up: f32,
    pub down: f32,
}
impl Fov {
    /// A symmetric field of view: vertical angle `fov_y` (radians) and the aspect width / height.
    pub fn symmetric(fov_y: f32, aspect: f32) -> Fov {
        let ty = (0.5 * fov_y).tan();
        let ax = (ty * aspect).atan();
        Fov { left: -ax, right: ax, up: 0.5 * fov_y, down: -0.5 * fov_y }
    }
    /// The same field of view mirrored left to right (the other eye of a mirror-symmetric headset).
    pub fn mirrored(&self) -> Fov {
        Fov { left: -self.right, right: -self.left, up: self.up, down: self.down }
    }
    /// Width / height of the image plane (the pixel aspect of a square-pixel eye image).
    pub fn aspect(&self) -> f32 {
        (self.right.tan() - self.left.tan()) / (self.up.tan() - self.down.tan())
    }
}

/// The asymmetric projection of a field of view: right-handed view space, infinite far plane, reversed depth (clip
/// `z / w` is 1 at `near` and goes to 0 at infinity); clip `x, y` span -1..1 over the four tangents. With a
/// symmetric field of view it equals `Mat4::perspective_infinite_reverse_rh` (CPU test).
pub fn projection(fov: &Fov, near: f32) -> Mat4 {
    let (l, r, u, d) = (fov.left.tan(), fov.right.tan(), fov.up.tan(), fov.down.tan());
    Mat4::from_cols(
        Vec4::new(2. / (r - l), 0., 0., 0.),
        Vec4::new(0., 2. / (u - d), 0., 0.),
        Vec4::new((r + l) / (r - l), (u + d) / (u - d), 0., -1.),
        Vec4::new(0., 0., near, 0.),
    )
}

/// The horizontal part of a direction (`y` dropped), unit; `-Z` when it has none (looking straight up or down).
pub fn horizontal(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0., v.z).try_normalize().unwrap_or(Vec3::NEG_Z)
}

/// One eye of a stereo frame in world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EyeFrame {
    /// `world_from_eye` (rigid).
    pub world_from_eye: Mat4,
    /// `eye_from_world`: the view matrix (right-handed, `-Z` forward).
    pub view: Mat4,
    /// [`projection`] of the eye's field of view.
    pub projection: Mat4,
    /// The eye position in world space.
    pub eye: Vec3,
}

/// The map from the tracking space onto the game world: the tracking point `origin_tracking` lands on the world point
/// `origin_world`, the tracking space turned by `yaw` about `+Y` and scaled by `scale` world units per metre.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    pub origin_tracking: [f32; 3],
    pub origin_world: [f32; 3],
    pub yaw: f32,
    pub scale: f32,
}
impl Anchor {
    /// Recentres on the head: the head pose `head` (tracking) lands on the hero eye `eye` (world) with the head's
    /// horizontal look direction along the hero's horizontal `forward`; `scale` world units per metre (the hero's eye
    /// height over the user's).
    pub fn recentre(head: &Pose, eye: Vec3, forward: Vec3, scale: f32) -> Anchor {
        let from = horizontal(head.rot() * Vec3::NEG_Z);
        let to = horizontal(forward);
        let yaw = from.cross(to).y.atan2(from.dot(to));
        Anchor { origin_tracking: head.position, origin_world: eye.to_array(), yaw, scale }
    }
    pub fn rotation(&self) -> Quat {
        Quat::from_rotation_y(self.yaw)
    }
    /// A tracking point in the world.
    pub fn point(&self, p: Vec3) -> Vec3 {
        Vec3::from_array(self.origin_world) + self.rotation() * ((p - Vec3::from_array(self.origin_tracking)) * self.scale)
    }
    /// A tracking direction in the world (unit stays unit).
    pub fn direction(&self, d: Vec3) -> Vec3 {
        self.rotation() * d
    }
    /// A tracking pose in the world: position and orientation.
    pub fn pose(&self, p: &Pose) -> (Vec3, Quat) {
        (self.point(p.pos()), (self.rotation() * p.rot()).normalize())
    }
    /// `world_from_tracking` (rotation, uniform scale, translation).
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_translation(Vec3::from_array(self.origin_world))
            * Mat4::from_quat(self.rotation())
            * Mat4::from_scale(Vec3::splat(self.scale))
            * Mat4::from_translation(-Vec3::from_array(self.origin_tracking))
    }
    /// The world frame of one eye view (pose and field of view in tracking space); `near` in world units.
    pub fn eye(&self, pose: &Pose, fov: &Fov, near: f32) -> EyeFrame {
        let (p, q) = self.pose(pose);
        let world_from_eye = Mat4::from_rotation_translation(q, p);
        EyeFrame { world_from_eye, view: world_from_eye.inverse(), projection: projection(fov, near), eye: p }
    }
}

/// The midpoint of two eye poses (the head pose OpenXR reports in `VIEW` space).
pub fn centre(a: &Pose, b: &Pose) -> Pose {
    a.lerp(b, 0.5)
}

/// One eye fitted to a scene image of fixed aspect (the engine renders only the native 16:9 aspect:
/// `renderer_prep::check_extent`, the map packets' aspect-dependent rows are not re-derived for other shapes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EyeFit {
    /// The field of view the scene renders with: the eye's own, widened around its centre (horizontally for an eye
    /// narrower than the image, else vertically) to the image aspect with square pixels.
    pub render: Fov,
    /// The pixel rectangle of the scene image (`x, y, width, height`, `y` down) holding the eye's own field of view.
    pub rect: [u32; 4],
    /// The field of view of exactly that rectangle (the eye's, up to the rounding to whole pixels): what the
    /// projection layer tells the compositor.
    pub submit: Fov,
}
/// [`EyeFit`] of an eye field of view in an image of `extent` pixels.
pub fn fit_aspect(fov: &Fov, extent: [u32; 2]) -> EyeFit {
    let (w, h) = (extent[0].max(1) as f32, extent[1].max(1) as f32);
    let aspect = w / h;
    let (l, r, u, d) = (fov.left.tan(), fov.right.tan(), fov.up.tan(), fov.down.tan());
    let (sx, sy) = (r - l, u - d);
    if sx <= sy * aspect {
        let span = sy * aspect;
        let lo = 0.5 * (l + r) - 0.5 * span;
        let x0 = ((l - lo) / span * w).round().clamp(0., w);
        let x1 = ((r - lo) / span * w).round().clamp(x0 + 1., w);
        let render = Fov { left: lo.atan(), right: (lo + span).atan(), up: fov.up, down: fov.down };
        let submit = Fov { left: (lo + x0 / w * span).atan(), right: (lo + x1 / w * span).atan(), up: fov.up, down: fov.down };
        EyeFit { render, rect: [x0 as u32, 0, (x1 - x0) as u32, extent[1]], submit }
    } else {
        let span = sx / aspect;
        let hi = 0.5 * (u + d) + 0.5 * span;
        let y0 = ((hi - u) / span * h).round().clamp(0., h);
        let y1 = ((hi - d) / span * h).round().clamp(y0 + 1., h);
        let render = Fov { left: fov.left, right: fov.right, up: hi.atan(), down: (hi - span).atan() };
        let submit = Fov { left: fov.left, right: fov.right, up: (hi - y0 / h * span).atan(), down: (hi - y1 / h * span).atan() };
        EyeFit { render, rect: [0, y0 as u32, extent[0], (y1 - y0) as u32], submit }
    }
}
