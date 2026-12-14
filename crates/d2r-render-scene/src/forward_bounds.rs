//! L18map (stony-field-mountain-walls): world XZ extents of the forward-pass placements
//! (`DetailNormalMaterial` cliffs and mountain walls, `StandardBlend` walls) per owner window.
//!
//! These placements are not `bankDraws`, so Batch 16A `model_bounds` never widened their owner window's
//! draw test, and a border cliff vanished whenever its owner window left the camera footprint. The bounds here
//! come from the installed model's own vertex positions (`model::Mesh::vertices`, `vertex_scale` applied) and
//! the placement's original world matrix. No pad or tuned constant is added.
//! Off switch: `D2R_FORWARD_OWNER_BOUNDS=0` (the scene then uses the window bounds as before).
use std::collections::BTreeMap;

/// Model-space axis-aligned box `(min, max)`.
pub type LocalBox = ([f32; 3], [f32; 3]);

pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_FORWARD_OWNER_BOUNDS").map_or(true, |v| v.trim() != "0"))
}

/// Grows `acc` by one model-space position; non-finite positions are ignored.
pub fn extend(acc: &mut Option<LocalBox>, p: [f32; 3]) {
    if !p.iter().all(|v| v.is_finite()) {
        return;
    }
    match acc {
        None => *acc = Some((p, p)),
        Some((lo, hi)) => {
            for i in 0..3 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
        }
    }
}

/// World XZ bounds `[min_x, min_z, max_x, max_z]` of a model-space box placed by a row-vector world matrix
/// (`p' = p * M`, translation in row 3): the eight corners are transformed, so rotation and mirroring are exact.
pub fn placed_xz(local: &LocalBox, world: &[[f64; 4]; 4]) -> Option<[f32; 4]> {
    let (lo, hi) = local;
    let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    for corner in 0..8 {
        let p = [
            if corner & 1 == 0 { lo[0] } else { hi[0] } as f64,
            if corner & 2 == 0 { lo[1] } else { hi[1] } as f64,
            if corner & 4 == 0 { lo[2] } else { hi[2] } as f64,
        ];
        let x = p[0] * world[0][0] + p[1] * world[1][0] + p[2] * world[2][0] + world[3][0];
        let z = p[0] * world[0][2] + p[1] * world[1][2] + p[2] * world[2][2] + world[3][2];
        b = [b[0].min(x), b[1].min(z), b[2].max(x), b[3].max(z)];
    }
    let b = b.map(|v| v as f32);
    b.iter().all(|v| v.is_finite()).then_some(b)
}

/// Union of two XZ bounds.
pub fn union(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

/// Folds placed XZ bounds into one box per owner window key (`"x-z"`, the forward pass `owner_key`).
pub fn per_owner(items: impl IntoIterator<Item = (String, [f32; 4])>) -> BTreeMap<String, [f32; 4]> {
    let mut out: BTreeMap<String, [f32; 4]> = BTreeMap::new();
    for (key, b) in items {
        out.entry(key).and_modify(|a| *a = union(*a, b)).or_insert(b);
    }
    out
}

/// Merges the owner boxes of several passes.
pub fn merge(into: &mut BTreeMap<String, [f32; 4]>, from: &BTreeMap<String, [f32; 4]>) {
    for (key, b) in from {
        into.entry(key.clone()).and_modify(|a| *a = union(*a, *b)).or_insert(*b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDENTITY: [[f64; 4]; 4] = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.], [0., 0., 0., 1.]];

    #[test]
    fn forward_owner_bounds_cover_the_whole_placed_mesh() {
        let mut local = None;
        for p in [[-100., 0., -20.], [300., 50., 40.], [f32::NAN, 0., 0.]] {
            extend(&mut local, p);
        }
        let local = local.unwrap();
        assert_eq!(local, ([-100., 0., -20.], [300., 50., 40.]));

        // Translation only: the mesh extent, not a pad around the origin, sets the bounds.
        let mut world = IDENTITY;
        world[3] = [1000., 0., 2000., 1.];
        assert_eq!(placed_xz(&local, &world), Some([900., 1980., 1300., 2040.]));

        // 90 degree yaw (row vectors): x' = -z, z' = x.
        let yaw = [[0., 0., 1., 0.], [0., 1., 0., 0.], [-1., 0., 0., 0.], [1000., 0., 2000., 1.]];
        assert_eq!(placed_xz(&local, &yaw), Some([960., 1900., 1020., 2300.]));

        // Mirror on X keeps the box exact.
        let mirror = [[-1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.], [0., 0., 0., 1.]];
        assert_eq!(placed_xz(&local, &mirror), Some([-300., -20., 100., 40.]));

        // Two cliffs in window 3-4 and one in 5-4 fold per owner; a far cliff widens its owner past the window.
        let owners = per_owner([
            ("3-4".to_string(), [0., 0., 10., 10.]),
            ("3-4".to_string(), [-500., 5., 4., 800.]),
            ("5-4".to_string(), [1., 2., 3., 4.]),
        ]);
        assert_eq!(owners["3-4"], [-500., 0., 10., 800.]);
        assert_eq!(owners["5-4"], [1., 2., 3., 4.]);
        let mut all = owners.clone();
        merge(&mut all, &per_owner([("5-4".to_string(), [-1., 2., 3., 40.]), ("9-9".to_string(), [0., 0., 1., 1.])]));
        assert_eq!(all["5-4"], [-1., 2., 3., 40.]);
        assert_eq!(all.len(), 3);
    }
}
