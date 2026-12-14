use super::{PRISON_IDLE_CLIP, PRISON_SPAWN_CLIP, PrisonFx, PrisonKind};
use crate::map_particles::castapi::EffectMotion;
use glam::{Mat4, Quat, Vec3, Vec4};
use d2r_animation::{Matrix, identity, multiply};

/// Empty-orientation SpawnVFX attachment in the engine's row-vector storage convention.
/// The incoming socket supplies the actual axes, including scale, for the three angles.
pub fn spawn_vfx_transform(basis: &Matrix, offset: [f32; 3], degrees: [f32; 3]) -> Matrix {
    let mut local = identity();
    local[12..15].copy_from_slice(&offset);
    let translated = multiply(&local, basis);
    if degrees == [0.; 3] {
        return translated;
    }

    let axes = [0, 1, 2].map(|i| {
        let (s, c) = (degrees[i].to_radians() * 0.5).sin_cos();
        let axis = Vec3::new(basis[i * 4], basis[i * 4 + 1], basis[i * 4 + 2]);
        (axis * s).extend(c)
    });
    // Scaled basis axes can produce nonunit quaternions. Preserve those lengths through composition.
    let product = |a: Vec4, b: Vec4| {
        let (v, u) = (a.truncate(), b.truncate());
        (a.w * u + b.w * v + v.cross(u)).extend(a.w * b.w - v.dot(u))
    };
    let [x, y, z, w] = product(product(axes[2], axes[1]), axes[0]).to_array();
    #[rustfmt::skip]
    let rotation = [
        1. - 2. * (y*y + z*z), 2. * (x*y + z*w), 2. * (x*z - y*w), 0.,
        2. * (x*y - z*w), 1. - 2. * (x*x + z*z), 2. * (y*z + x*w), 0.,
        2. * (x*z + y*w), 2. * (y*z - x*w), 1. - 2. * (x*x + y*y), 0.,
        0., 0., 0., 1.,
    ];
    multiply(&rotation, &translated)
}

#[derive(Clone, Copy)]
pub(super) struct SocketPose {
    pub position: Vec3,
    rotation: Quat,
}
impl SocketPose {
    pub fn forward(self) -> [f32; 3] {
        (self.rotation * Vec3::Z).to_array()
    }
}

pub(super) fn socket_pose(
    kind: &PrisonKind,
    world: &Matrix,
    fx: &PrisonFx,
    clip: &str,
    t: f32,
) -> Result<SocketPose, String> {
    let bone = kind
        .set
        .bone_index(&fx.bone)
        .ok_or_else(|| format!("{} has no bone {}", kind.class.entity, fx.bone))?;
    let pose = kind.set.pose_matrices(clip, t).map_err(|e| e.to_string())?;
    let basis = multiply(pose.world.get(bone).ok_or("missing socket pose")?, world);
    let matrix = Mat4::from_cols_array(&spawn_vfx_transform(&basis, fx.offset, fx.rotation_degrees));
    if matrix.determinant().abs() <= f32::EPSILON {
        return Err(format!("{} has a singular {clip} socket", kind.class.entity));
    }
    let (_, rotation, position) = matrix.to_scale_rotation_translation();
    Ok(SocketPose {
        position,
        rotation: rotation.normalize(),
    })
}

pub(super) struct DebrisMotion {
    rise: Vec<SocketPose>,
    rise_left: f32,
    neutral: Vec<SocketPose>,
    neutral_s: f32,
}

impl DebrisMotion {
    // The particle VM reads its moving host once per 60 Hz step.
    const HZ: f32 = 60.;
    pub fn new(kind: &PrisonKind, world: &Matrix, fx: &PrisonFx) -> Result<Self, String> {
        let rise_left = (kind.skill1_s - fx.time).max(0.);
        let samples = |clip: &str, start: f32, len: f32| {
            (0..=(len * Self::HZ).ceil() as usize)
                .map(|i| socket_pose(kind, world, fx, clip, start + (i as f32 / Self::HZ).min(len)))
                .collect::<Result<Vec<_>, _>>()
        };
        let rise = samples(PRISON_SPAWN_CLIP, fx.time, if fx.attach { rise_left } else { 0. })?;
        let neutral = if fx.attach {
            samples(PRISON_IDLE_CLIP, 0., kind.neutral_s)?
        } else {
            Vec::new()
        };
        Ok(Self {
            rise,
            rise_left,
            neutral,
            neutral_s: kind.neutral_s,
        })
    }
    pub fn anchor(&self) -> [f32; 3] {
        self.rise[0].position.to_array()
    }
    fn pose(&self, t: f32) -> SocketPose {
        let (poses, time, duration) = if t >= self.rise_left && !self.neutral.is_empty() {
            let age = t - self.rise_left;
            (
                &self.neutral,
                if self.neutral_s > 0. {
                    age.rem_euclid(self.neutral_s)
                } else {
                    0.
                },
                self.neutral_s,
            )
        } else {
            (&self.rise, t.max(0.), self.rise_left)
        };
        let sample = time * Self::HZ;
        let index = (sample.floor() as usize).min(poses.len() - 1);
        let a = poses[index];
        let Some(b) = poses.get(index + 1) else { return a };
        let segment = (duration * Self::HZ - index as f32).min(1.);
        let f = (sample.fract() / segment).clamp(0., 1.);
        SocketPose {
            position: a.position.lerp(b.position, f),
            rotation: a.rotation.slerp(b.rotation, f),
        }
    }
}

impl EffectMotion for DebrisMotion {
    fn path(&self, t: f32) -> ([f32; 3], [f32; 3]) {
        let p = self.pose(t);
        let delta = self.pose(t + 1. / Self::HZ).position - p.position;
        let direction = delta.try_normalize().map_or_else(|| p.forward(), |v| v.to_array());
        ((p.position - self.rise[0].position).to_array(), direction)
    }
    fn speed_at(&self, t: f32) -> f32 {
        self.pose(t).position.distance(self.pose(t + 1. / Self::HZ).position) * Self::HZ
    }
    fn rotation_at(&self, t: f32) -> Option<[f32; 4]> {
        Some(self.pose(t).rotation.to_array())
    }
}
