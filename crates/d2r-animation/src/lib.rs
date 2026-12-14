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
    need(time.is_finite(), "Nonfinite original spline sample time")?;
    need(
        matches!(curve.dimension, 3 | 4 | 9),
        "Unsupported curve dimension",
    )?;
    if curve.identity {
        let mut out = vec![0.; curve.dimension];
        if curve.dimension == 4 {
            out[3] = 1.;
        }
        if curve.dimension == 9 {
            out[0] = 1.;
            out[4] = 1.;
            out[8] = 1.;
        }
        return Ok(out);
    }
    need(
        !curve.times.is_empty() && curve.times.len() == curve.controls.len(),
        "Empty/mismatched curve keys",
    )?;
    if curve.controls.len() == 1 {
        need(
            curve.controls[0].len() == curve.dimension
                && curve.controls[0].iter().all(|v| v.is_finite()),
            "Malformed constant curve",
        )?;
        return Ok(curve.controls[0].clone());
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
            curve.controls[index(i)].len() == curve.dimension,
            "Malformed curve control dimension",
        )?;
    }
    let knot = |i| curve.times[index(i)];
    let ratio = |a: f32, b: f32| if b > 0. { a / b } else { 0. };
    let a = ratio(time - knot(k - 2), knot(k) - knot(k - 2));
    let b = ratio(time - knot(k - 1), knot(k + 1) - knot(k - 1));
    let mix = ratio(time - knot(k - 1), knot(k) - knot(k - 1));
    let mut out = vec![0.; curve.dimension];
    for (j, value) in out.iter_mut().enumerate() {
        let lo = curve.controls[index(k - 2)][j] * (1. - a) + curve.controls[index(k - 1)][j] * a;
        let hi = curve.controls[index(k - 1)][j] * (1. - b) + curve.controls[index(k)][j] * b;
        *value = lo * (1. - mix) + hi * mix;
    }
    if curve.dimension == 4 {
        let mut n = 0.;
        for v in &out {
            n += v * v;
        }
        need(n > 0. && n.is_finite(), "Zero/nonfinite spline quaternion")?;
        let length = n.sqrt();
        for v in &mut out {
            *v /= length;
        }
    }
    need(out.iter().all(|v| v.is_finite()), "Nonfinite spline result")?;
    Ok(out)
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

#[derive(Clone, Debug)]
pub struct Pose {
    pub local: Vec<Matrix>,
    pub world: Vec<Matrix>,
    pub skin: Vec<Matrix>,
}

/// Checked shared boundary for motion's already sampled local affine matrices.
pub fn build_pose(parents: &[i32], inverse: &[Matrix], local: &[Matrix]) -> Result<Pose> {
    need(
        !parents.is_empty() && parents.len() == inverse.len() && parents.len() == local.len(),
        "Pose array length mismatch",
    )?;
    need(
        local
            .iter()
            .chain(inverse.iter())
            .flatten()
            .all(|v| v.is_finite()),
        "Nonfinite pose matrix",
    )?;
    let mut world = Vec::with_capacity(local.len());
    let mut skin = Vec::with_capacity(local.len());
    for (i, (&parent, m)) in parents.iter().zip(local).enumerate() {
        need(
            parent >= -1 && (parent < 0 || (parent as usize) < i),
            "Skeleton is not parent-first",
        )?;
        let m = if parent >= 0 {
            multiply(m, &world[parent as usize])
        } else {
            *m
        };
        world.push(m);
        skin.push(multiply(&inverse[i], &m));
    }
    need(
        world
            .iter()
            .chain(skin.iter())
            .flatten()
            .all(|v| v.is_finite()),
        "Nonfinite hierarchical pose",
    )?;
    Ok(Pose {
        local: local.to_vec(),
        world,
        skin,
    })
}

pub fn sample_locals(s: &Skeleton, a: &Animation, time: f32) -> Result<Vec<Matrix>> {
    need(
        time.is_finite() && time >= 0. && time <= a.duration,
        "Sample outside original clip duration",
    )?;
    // Source track names can repeat within one group or across groups. A repeated name
    // is ambiguous only when it maps to a bone of the skeleton being posed.
    let mut tracks = BTreeMap::new();
    let mut repeated = BTreeSet::new();
    for t in &a.tracks {
        if tracks.insert(t.name.as_str(), t).is_some() {
            repeated.insert(t.name.as_str());
        }
    }
    need(
        !s.bones.iter().any(|b| repeated.contains(b.name.as_str())),
        "Duplicate source track name",
    )?;
    let mut names = BTreeSet::new();
    let mut out = Vec::with_capacity(s.bones.len());
    for b in &s.bones {
        need(
            !b.name.is_empty() && names.insert(b.name.as_str()),
            "Duplicate/empty bone name",
        )?;
        let mut local = b.local.clone();
        if let Some(t) = tracks.get(b.name.as_str()) {
            need(
                t.position.dimension == 3 && t.orientation.dimension == 4 && t.scale.dimension == 9,
                "Pose curve channel mismatch",
            )?;
            local
                .translation
                .copy_from_slice(&sample_original(&t.position, time)?);
            local
                .rotation
                .copy_from_slice(&sample_original(&t.orientation, time)?);
            local
                .scale
                .copy_from_slice(&sample_original(&t.scale, time)?);
        }
        out.push(compose(&local)?);
    }
    Ok(out)
}
pub fn pose_original(s: &Skeleton, a: &Animation, time: f32) -> Result<Pose> {
    let local = sample_locals(s, a, time)?;
    build_pose(
        &s.bones.iter().map(|b| b.parent).collect::<Vec<_>>(),
        &s.bones.iter().map(|b| b.inverse).collect::<Vec<_>>(),
        &local,
    )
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
