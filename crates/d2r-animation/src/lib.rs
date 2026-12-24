//! Original source curves and row-vector skeleton poses. No looping or clock policy.
//! Packing derives from the MIT Norbyte/lslib layouts retained by source.
pub use d2r_assets::skeleton::{Bone, Skeleton, Transform};
use std::collections::{BTreeMap, BTreeSet};

pub mod decode;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(String),
    #[error("source asset: {0}")]
    Asset(String),
}
pub type Result<T> = std::result::Result<T, Error>;
pub(crate) fn need(ok: bool, message: &str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Error::Invalid(message.into()))
    }
}

#[derive(Clone, Debug)]
pub struct Curve {
    pub format: u32,
    pub degree: u32,
    pub dimension: usize,
    pub identity: bool,
    pub times: Vec<f32>,
    pub controls: Vec<Vec<f32>>,
}
#[derive(Clone, Debug)]
pub struct Track {
    pub name: String,
    pub orientation: Curve,
    pub position: Curve,
    pub scale: Curve,
}
#[derive(Clone, Debug)]
pub struct Animation {
    pub name: String,
    pub duration: f32,
    pub time_step: f32,
    pub tracks: Vec<Track>,
}

pub type Matrix = [f32; 16];
pub fn identity() -> Matrix {
    [
        1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
    ]
}
/// Explicit scalar order matches the source noncontracting f32 oracle.
pub fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    let mut out = [0.; 16];
    for row in 0..4 {
        for col in 0..4 {
            for k in 0..4 {
                out[row * 4 + col] += a[row * 4 + k] * b[k * 4 + col];
            }
        }
    }
    out
}

/// Retains every source knot. Internal polynomial ratios deliberately extrapolate
/// beyond a quantized final knot; the clip-level entry point bounds external time.
pub fn sample_original(curve: &Curve, time: f32) -> Result<Vec<f32>> {
    let mut out = [0.; 9];
    sample_original_into(curve, time, &mut out)?;
    Ok(out[..curve.dimension].to_vec())
}

/// [`sample_original`] into a fixed buffer: the first `curve.dimension` entries are written, the rest untouched.
pub fn sample_original_into(curve: &Curve, time: f32, out: &mut [f32; 9]) -> Result<()> {
    need(time.is_finite(), "Nonfinite original spline sample time")?;
    need(
        matches!(curve.dimension, 3 | 4 | 9),
        "Unsupported curve dimension",
    )?;
    let dimension = curve.dimension;
    let out = &mut out[..dimension];
    if curve.identity {
        out.fill(0.);
        if dimension == 4 {
            out[3] = 1.;
        }
        if dimension == 9 {
            out[0] = 1.;
            out[4] = 1.;
            out[8] = 1.;
        }
        return Ok(());
    }
    need(
        !curve.times.is_empty() && curve.times.len() == curve.controls.len(),
        "Empty/mismatched curve keys",
    )?;
    if curve.controls.len() == 1 {
        need(
            curve.controls[0].len() == dimension && curve.controls[0].iter().all(|v| v.is_finite()),
            "Malformed constant curve",
        )?;
        out.copy_from_slice(&curve.controls[0]);
        return Ok(());
    }
    need(
        curve.degree == 2,
        "Original sampler supports observed quadratic curves only",
    )?;
    let count = curve.times.len();
    need(count >= 3, "Too few quadratic controls")?;
    let k = curve
        .times
        .partition_point(|knot| *knot <= time)
        .min(count - 1) as isize;
    let index = |i: isize| i.clamp(0, count as isize - 1) as usize;
    for i in [k - 2, k - 1, k] {
        need(
            curve.controls[index(i)].len() == dimension,
            "Malformed curve control dimension",
        )?;
    }
    let knot = |i| curve.times[index(i)];
    let ratio = |a: f32, b: f32| if b > 0. { a / b } else { 0. };
    let a = ratio(time - knot(k - 2), knot(k) - knot(k - 2));
    let b = ratio(time - knot(k - 1), knot(k + 1) - knot(k - 1));
    let mix = ratio(time - knot(k - 1), knot(k) - knot(k - 1));
    for (j, value) in out.iter_mut().enumerate() {
        let lo = curve.controls[index(k - 2)][j] * (1. - a) + curve.controls[index(k - 1)][j] * a;
        let hi = curve.controls[index(k - 1)][j] * (1. - b) + curve.controls[index(k)][j] * b;
        *value = lo * (1. - mix) + hi * mix;
    }
    if dimension == 4 {
        let mut n = 0.;
        for v in out.iter() {
            n += v * v;
        }
        need(n > 0. && n.is_finite(), "Zero/nonfinite spline quaternion")?;
        let length = n.sqrt();
        for v in out.iter_mut() {
            *v /= length;
        }
    }
    need(out.iter().all(|v| v.is_finite()), "Nonfinite spline result")?;
    Ok(())
}

pub fn compose(t: &Transform) -> Result<Matrix> {
    need(t.flags & !7 == 0, "Unsupported transform flags")?;
    need(
        t.translation
            .iter()
            .chain(t.rotation.iter())
            .chain(t.scale.iter())
            .all(|v| v.is_finite()),
        "Nonfinite source transform",
    )?;
    let [x, y, z, w] = t.rotation;
    let mut n = 0.;
    for v in t.rotation {
        n += v * v;
    }
    need(n > 0. && n.is_finite(), "Invalid source quaternion")?;
    let k = 2. / n;
    let r = [
        1. - k * (y * y + z * z),
        k * (x * y + z * w),
        k * (x * z - y * w),
        k * (x * y - z * w),
        1. - k * (x * x + z * z),
        k * (y * z + x * w),
        k * (x * z + y * w),
        k * (y * z - x * w),
        1. - k * (x * x + y * y),
    ];
    let mut m = identity();
    for row in 0..3 {
        for col in 0..3 {
            m[row * 4 + col] = 0.;
            for j in 0..3 {
                m[row * 4 + col] += t.scale[row * 3 + j] * r[j * 3 + col];
            }
        }
    }
    m[12..15].copy_from_slice(&t.translation);
    Ok(m)
}

#[derive(Clone, Debug, Default)]
pub struct Pose {
    pub local: Vec<Matrix>,
    pub world: Vec<Matrix>,
    pub skin: Vec<Matrix>,
}

impl Pose {
    /// Fills `world` and `skin` from the composed `local` matrices, reusing capacity; on error both are left cleared.
    pub fn build_from_locals(&mut self, s: &Skeleton) -> Result<()> {
        build_world_skin(
            s.bones.len(),
            |i| s.bones[i].parent,
            |i| &s.bones[i].inverse,
            self,
        )
    }
}

fn build_world_skin<'a>(
    count: usize,
    parent_of: impl Fn(usize) -> i32,
    inverse_of: impl Fn(usize) -> &'a Matrix,
    pose: &mut Pose,
) -> Result<()> {
    let built = try_build_world_skin(count, parent_of, inverse_of, pose);
    if built.is_err() {
        pose.world.clear();
        pose.skin.clear();
    }
    built
}

fn try_build_world_skin<'a>(
    count: usize,
    parent_of: impl Fn(usize) -> i32,
    inverse_of: impl Fn(usize) -> &'a Matrix,
    pose: &mut Pose,
) -> Result<()> {
    pose.world.clear();
    pose.skin.clear();
    need(
        count != 0 && count == pose.local.len(),
        "Pose array length mismatch",
    )?;
    need(
        pose.local.iter().flatten().all(|v| v.is_finite())
            && (0..count).all(|i| inverse_of(i).iter().all(|v| v.is_finite())),
        "Nonfinite pose matrix",
    )?;
    pose.world.reserve(count);
    pose.skin.reserve(count);
    for i in 0..count {
        let parent = parent_of(i);
        need(
            parent >= -1 && (parent < 0 || (parent as usize) < i),
            "Skeleton is not parent-first",
        )?;
        let m = pose.local[i];
        let m = if parent >= 0 {
            multiply(&m, &pose.world[parent as usize])
        } else {
            m
        };
        pose.world.push(m);
        pose.skin.push(multiply(inverse_of(i), &m));
    }
    need(
        pose.world
            .iter()
            .chain(pose.skin.iter())
            .flatten()
            .all(|v| v.is_finite()),
        "Nonfinite hierarchical pose",
    )?;
    Ok(())
}

/// Checked shared boundary for motion's already sampled local affine matrices.
pub fn build_pose(parents: &[i32], inverse: &[Matrix], local: &[Matrix]) -> Result<Pose> {
    need(
        !parents.is_empty() && parents.len() == inverse.len() && parents.len() == local.len(),
        "Pose array length mismatch",
    )?;
    let mut pose = Pose {
        local: local.to_vec(),
        ..Pose::default()
    };
    build_world_skin(parents.len(), |i| parents[i], |i| &inverse[i], &mut pose)?;
    Ok(pose)
}

/// A `(skeleton, animation)` pair's track-to-bone table, built once; sampling refuses a pair with other bone or track counts.
#[derive(Clone, Debug)]
pub struct BoundClip {
    bones: usize,
    tracks: usize,
    /// The track of each bone; a repeated track name resolves to its last track.
    track_of: Vec<Option<u32>>,
    /// The strict sampler's error, found at bind time (ambiguous track name, empty or repeated bone name).
    defect: Option<&'static str>,
}

/// Reusable buffers of the bound sampler: the outgoing and incoming local transforms of a crossfade.
#[derive(Clone, Debug, Default)]
pub struct PoseScratch {
    pub from: Vec<Transform>,
    pub to: Vec<Transform>,
}

fn time_in_clip(a: &Animation, time: f32) -> Result<()> {
    need(
        time.is_finite() && time >= 0. && time <= a.duration,
        "Sample outside original clip duration",
    )
}

impl BoundClip {
    pub fn bind(s: &Skeleton, a: &Animation) -> Self {
        let mut tracks = BTreeMap::new();
        let mut repeated = BTreeSet::new();
        for (i, t) in a.tracks.iter().enumerate() {
            if tracks.insert(t.name.as_str(), i).is_some() {
                repeated.insert(t.name.as_str());
            }
        }
        // A repeated track name is ambiguous only when it maps to a bone of the skeleton being posed.
        let mut defect = s
            .bones
            .iter()
            .any(|b| repeated.contains(b.name.as_str()))
            .then_some("Duplicate source track name");
        let mut names = BTreeSet::new();
        let mut bad_bone = false;
        let track_of = s
            .bones
            .iter()
            .map(|b| {
                bad_bone |= b.name.is_empty() || !names.insert(b.name.as_str());
                tracks.get(b.name.as_str()).map(|&i| i as u32)
            })
            .collect();
        defect = defect.or(bad_bone.then_some("Duplicate/empty bone name"));
        Self {
            bones: s.bones.len(),
            tracks: a.tracks.len(),
            track_of,
            defect,
        }
    }

    fn check(&self, s: &Skeleton, a: &Animation) -> Result<()> {
        need(
            self.bones == s.bones.len() && self.tracks == a.tracks.len(),
            "Bound clip does not match the skeleton and animation",
        )
    }

    fn local_at(&self, s: &Skeleton, a: &Animation, bone: usize, time: f32) -> Result<Transform> {
        let mut local = s.bones[bone].local.clone();
        if let Some(track) = self.track_of[bone] {
            let t = &a.tracks[track as usize];
            need(
                t.position.dimension == 3 && t.orientation.dimension == 4 && t.scale.dimension == 9,
                "Pose curve channel mismatch",
            )?;
            let mut value = [0.; 9];
            sample_original_into(&t.position, time, &mut value)?;
            local.translation.copy_from_slice(&value[..3]);
            sample_original_into(&t.orientation, time, &mut value)?;
            local.rotation.copy_from_slice(&value[..4]);
            sample_original_into(&t.scale, time, &mut value)?;
            local.scale.copy_from_slice(&value);
        }
        Ok(local)
    }

    /// Local transforms (not composed) at `time` into `out`: a repeated track name resolves to its last track, bone names go unchecked.
    pub fn sample_transforms_into(
        &self,
        s: &Skeleton,
        a: &Animation,
        time: f32,
        out: &mut Vec<Transform>,
    ) -> Result<()> {
        out.clear();
        time_in_clip(a, time)?;
        self.check(s, a)?;
        out.reserve(self.bones);
        for bone in 0..self.bones {
            out.push(self.local_at(s, a, bone, time)?);
        }
        Ok(())
    }

    /// [`sample_locals`] into `out`: the same strict checks, the composed local matrices of every bone.
    pub fn sample_locals_into(
        &self,
        s: &Skeleton,
        a: &Animation,
        time: f32,
        out: &mut Vec<Matrix>,
    ) -> Result<()> {
        out.clear();
        time_in_clip(a, time)?;
        self.check(s, a)?;
        if let Some(defect) = self.defect {
            return Err(Error::Invalid(defect.into()));
        }
        out.reserve(self.bones);
        for bone in 0..self.bones {
            out.push(compose(&self.local_at(s, a, bone, time)?)?);
        }
        Ok(())
    }

    /// [`pose_original`] into `out`, reusing its vectors.
    pub fn pose_into(
        &self,
        s: &Skeleton,
        a: &Animation,
        time: f32,
        out: &mut Pose,
    ) -> Result<()> {
        self.sample_locals_into(s, a, time, &mut out.local)?;
        out.build_from_locals(s)
    }
}

pub fn sample_locals(s: &Skeleton, a: &Animation, time: f32) -> Result<Vec<Matrix>> {
    let mut out = Vec::with_capacity(s.bones.len());
    BoundClip::bind(s, a).sample_locals_into(s, a, time, &mut out)?;
    Ok(out)
}
pub fn pose_original(s: &Skeleton, a: &Animation, time: f32) -> Result<Pose> {
    let mut pose = Pose::default();
    BoundClip::bind(s, a).pose_into(s, a, time, &mut pose)?;
    Ok(pose)
}

/// Resolves mesh-local palette names without treating local slots as skeleton indices.
pub fn resolve_palette(s: &Skeleton, names: &[String]) -> Result<Vec<usize>> {
    let mut map = BTreeMap::new();
    for (i, b) in s.bones.iter().enumerate() {
        need(
            map.insert(b.name.as_str(), i).is_none(),
            "Duplicate skeleton bone name",
        )?;
    }
    names
        .iter()
        .map(|name| {
            map.get(name.as_str()).copied().ok_or_else(|| {
                Error::Invalid(format!("Mesh bone absent from source skeleton: {name}"))
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_unsupported_and_invalid_pose_contracts() {
        let c = Curve {
            format: 1,
            degree: 1,
            dimension: 3,
            identity: false,
            times: vec![0., 1., 2.],
            controls: vec![vec![0.; 3]; 3],
        };
        assert!(sample_original(&c, 0.5).is_err());
        assert!(sample_original(&c, f32::NAN).is_err());
        assert!(build_pose(&[0], &[identity()], &[identity()]).is_err());
        assert!(build_pose(&[-2], &[identity()], &[identity()]).is_err());
        assert!(build_pose(&[-1], &[], &[identity()]).is_err());
        let mut bad = identity();
        bad[0] = f32::INFINITY;
        assert!(build_pose(&[-1], &[identity()], &[bad]).is_err());
    }
}

#[cfg(test)]
mod bound_tests;
