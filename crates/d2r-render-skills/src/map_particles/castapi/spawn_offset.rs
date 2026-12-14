//! Placement of a `SpawnVFX` `translationOffset`.
//!
//! The spawn transform is `T(offset) x R x B` (row vectors, the rotation offset leaves the position alone):
//! - `B` is the attach bone's world (`attachToEntity` true: bone model x unit world, the effect is parented to that
//!   socket) or the unit world (false).
//! - `R = rot(orientation bone) x rot(attach bone)^-1` from their model-space rotations when the orientation bone
//!   resolves (an unresolved attach bone counts as identity), else identity.
//!
//! So the offset turns and scales with the unit, rides the attach bone, and follows the orientation bone's rotation
//! when one is named. It is never in world axes.
//!
//! The effect itself takes the rotation of the whole transform ([`spawn_matrix`]): `TRS(offset, rotation)` turns
//! it by the `rotationOffset` (degrees; Hamilton `q_z x q_y x q_x`, each about that axis of the frame it is applied
//! to), `R` by the orientation bone, `B` by the attach bone socket or the unit world. A detached event spawns at the
//! unit origin; the attach bone only enters through `R`.

/// Bone model matrices of an event whose orientation bone resolved: (attach bone, orientation bone).
#[derive(Clone, Copy, Debug)]
pub struct Orient<'a> {
    pub attach: Option<&'a [f32; 16]>,
    pub orient: &'a [f32; 16],
}

/// World displacement of `offset` from the spawn origin. `base`: the attach bone world (attached) or the unit world
/// (detached), row vectors.
pub fn spawn_offset(offset: [f32; 3], base: &[f32; 16], orient: Option<Orient>) -> [f32; 3] {
    if offset == [0.0; 3] {
        return offset;
    }
    let local = match orient {
        Some(o) => {
            let ro = rotation(o.orient);
            let v = mul3(offset, &ro);
            match o.attach {
                // v x rot(attach)^-1 = v x rot(attach)^T
                Some(a) => {
                    let ra = rotation(a);
                    std::array::from_fn(|r| dot(v, ra[r]))
                }
                None => v,
            }
        }
        None => offset,
    };
    std::array::from_fn(|c| local[0] * base[c] + local[1] * base[4 + c] + local[2] * base[8 + c])
}

/// The spawn transform `TRS(offset, rotation_deg) x R x base` (row vectors): row 3 is the spawn point, the rotation
/// the effect's heading. `base`: identity for an attached event (the result is local to the attach bone socket) or
/// the unit world (detached).
pub fn spawn_matrix(base: &[f32; 16], orient: Option<Orient>, offset: [f32; 3], rotation_deg: [f32; 3]) -> [f32; 16] {
    let mut m = *base;
    if let Some(o) = orient {
        m = d2r_animation::multiply(&relative(o), &m);
    }
    let t: [f32; 3] = std::array::from_fn(|c| offset[0] * m[c] + offset[1] * m[4 + c] + offset[2] * m[8 + c] + m[12 + c]);
    m[12..15].copy_from_slice(&t);
    if rotation_deg != [0.0; 3] {
        m = d2r_animation::multiply(&rotation_offset(&m, rotation_deg), &m);
    }
    m
}

/// `R = rot(orientation bone) x rot(attach bone)^-1` as a row-vector matrix.
fn relative(o: Orient) -> [f32; 16] {
    let ro = rotation(o.orient);
    let rel: [[f32; 3]; 3] = match o.attach {
        Some(a) => {
            let ra = rotation(a);
            std::array::from_fn(|r| std::array::from_fn(|c| dot(ro[r], ra[c])))
        }
        None => ro,
    };
    let mut m = IDENTITY;
    for r in 0..3 {
        m[r * 4..r * 4 + 3].copy_from_slice(&rel[r]);
    }
    m
}

/// The rotation of `rotationOffset` (degrees) applied to frame `m`: `q = q_z x q_y x q_x` (Hamilton), each quaternion
/// about that axis of `m` (`e_k x m`, as given, not normalized) by the half angle `deg * pi / 180 * 0.5`; the matrix
/// of `q` with no translation.
fn rotation_offset(m: &[f32; 16], deg: [f32; 3]) -> [f32; 16] {
    let q_axis = |k: usize| -> [f32; 4] {
        let (s, c) = (deg[k] * std::f32::consts::PI / 180.0 * 0.5).sin_cos();
        [m[k * 4] * s, m[k * 4 + 1] * s, m[k * 4 + 2] * s, c]
    };
    let q = hamilton(hamilton(q_axis(2), q_axis(1)), q_axis(0));
    quat_matrix(q)
}

/// Hamilton product `a x b` (x, y, z, w).
fn hamilton(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[3] * b[0] + b[3] * a[0] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] + b[3] * a[1] + a[2] * b[0] - a[0] * b[2],
        a[3] * b[2] + b[3] * a[2] + a[0] * b[1] - a[1] * b[0],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}

/// Row-vector rotation matrix of quaternion `q` (`p' = p x M` turns `p` by `q`).
fn quat_matrix([x, y, z, w]: [f32; 4]) -> [f32; 16] {
    [
        1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + z * w), 2.0 * (x * z - y * w), 0.0,
        2.0 * (x * y - z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + x * w), 0.0,
        2.0 * (x * z + y * w), 2.0 * (y * z - x * w), 1.0 - 2.0 * (x * x + y * y), 0.0,
        0.0, 0.0, 0.0, 1.0,
    ]
}

/// The heading quaternion (x, y, z, w) of a row-vector transform (scale removed): local +z goes to the transform's
/// +z row, as the owner rotation of a particle instance.
pub fn matrix_heading(m: &[f32; 16]) -> [f32; 4] {
    let [x, y, _] = rotation(m);
    let z = cross(x, y);
    // Column-vector rotation r(i, j) = row j, component i.
    let rows = [x, y, z];
    let r = |i: usize, j: usize| rows[j][i];
    let tr = r(0, 0) + r(1, 1) + r(2, 2);
    let q = if tr > 0.0 {
        let s = 0.5 / (tr + 1.0).sqrt();
        [(r(2, 1) - r(1, 2)) * s, (r(0, 2) - r(2, 0)) * s, (r(1, 0) - r(0, 1)) * s, 0.25 / s]
    } else if r(0, 0) > r(1, 1) && r(0, 0) > r(2, 2) {
        let s = 2.0 * (1.0 + r(0, 0) - r(1, 1) - r(2, 2)).sqrt();
        [0.25 * s, (r(0, 1) + r(1, 0)) / s, (r(0, 2) + r(2, 0)) / s, (r(2, 1) - r(1, 2)) / s]
    } else if r(1, 1) > r(2, 2) {
        let s = 2.0 * (1.0 + r(1, 1) - r(0, 0) - r(2, 2)).sqrt();
        [(r(0, 1) + r(1, 0)) / s, 0.25 * s, (r(1, 2) + r(2, 1)) / s, (r(0, 2) - r(2, 0)) / s]
    } else {
        let s = 2.0 * (1.0 + r(2, 2) - r(0, 0) - r(1, 1)).sqrt();
        [(r(0, 2) + r(2, 0)) / s, (r(1, 2) + r(2, 1)) / s, 0.25 * s, (r(1, 0) - r(0, 1)) / s]
    };
    let l = q.iter().map(|c| c * c).sum::<f32>().sqrt().max(1e-12);
    q.map(|c| c / l)
}

const IDENTITY: [f32; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

/// World displacement of `offset` for an attached event on a bone whose world is `bone_world` (no orientation bone).
pub fn attached_offset(offset: [f32; 3], bone_world: &[f32; 16]) -> [f32; 3] {
    spawn_offset(offset, bone_world, None)
}

/// The orthonormal rotation rows of a row-vector matrix (scale removed).
fn rotation(m: &[f32; 16]) -> [[f32; 3]; 3] {
    let row = |r: usize| [m[r * 4], m[r * 4 + 1], m[r * 4 + 2]];
    let x = norm(row(0));
    let y = norm(sub(row(1), scale(x, dot(row(1), x))));
    let z0 = cross(x, y);
    // Keep the matrix handedness (a mirrored bone keeps its mirrored z).
    let z = if dot(z0, row(2)) < 0.0 { scale(z0, -1.0) } else { z0 };
    [x, y, z]
}

fn mul3(v: [f32; 3], m: &[[f32; 3]; 3]) -> [f32; 3] {
    std::array::from_fn(|c| v[0] * m[0][c] + v[1] * m[1][c] + v[2] * m[2][c])
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn scale(a: [f32; 3], s: f32) -> [f32; 3] {
    a.map(|c| c * s)
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norm(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt();
    if l > 1e-12 { scale(a, 1.0 / l) } else { [0.0; 3] }
}

#[cfg(test)]
mod tests {
    use super::*;
    use d2r_animation::multiply;

    /// Row-vector yaw about +y by `a` radians with uniform scale `s` and translation `t`.
    fn yaw(a: f32, s: f32, t: [f32; 3]) -> [f32; 16] {
        let (sn, cs) = a.sin_cos();
        [cs * s, 0.0, -sn * s, 0.0, 0.0, s, 0.0, 0.0, sn * s, 0.0, cs * s, 0.0, t[0], t[1], t[2], 1.0]
    }
    fn rot_x(a: f32, t: [f32; 3]) -> [f32; 16] {
        let (sn, cs) = a.sin_cos();
        [1.0, 0.0, 0.0, 0.0, 0.0, cs, sn, 0.0, 0.0, -sn, cs, 0.0, t[0], t[1], t[2], 1.0]
    }
    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        (0..3).all(|c| (a[c] - b[c]).abs() < 1e-4)
    }

    /// The offset turns with the unit: (0, 0, 8) on an unrotated root lands 8 units along the unit's model +z, so a
    /// half turn of the unit flips it, and the unit scale scales it.
    #[test]
    fn offset_follows_the_unit_facing_and_scale() {
        let root = yaw(0.0, 1.0, [0.0; 3]);
        for (facing, s, want) in [(0.0, 1.0, [0.0, 0.0, 8.0]), (std::f32::consts::PI, 1.0, [0.0, 0.0, -8.0]),
            (std::f32::consts::FRAC_PI_2, 1.0, [8.0, 0.0, 0.0]), (0.0, 1.5, [0.0, 0.0, 12.0])] {
            let unit = yaw(facing, s, [100.0, 0.0, 50.0]);
            let bone_world = multiply(&root, &unit);
            assert!(close(attached_offset([0.0, 0.0, 8.0], &bone_world), want), "facing {facing} scale {s}");
            // Detached on the same root/root: identity R, the unit world.
            let o = Orient { attach: Some(&root), orient: &root };
            assert!(close(spawn_offset([0.0, 0.0, 8.0], &unit, Some(o)), want));
        }
    }

    /// Attached with an orientation bone: the offset takes the orientation bone's rotation, not the attach bone's.
    #[test]
    fn orientation_bone_replaces_the_attach_bone_rotation() {
        let unit = yaw(0.3, 1.0, [5.0, 0.0, 7.0]);
        let attach = rot_x(1.1, [0.0, 4.0, 0.5]);
        let orient = yaw(-0.7, 1.0, [0.0, 0.0, 0.0]);
        let bone_world = multiply(&attach, &unit);
        let o = Orient { attach: Some(&attach), orient: &orient };
        let got = spawn_offset([1.0, 2.0, 3.0], &bone_world, Some(o));
        let want_world = multiply(&orient, &unit);
        let want = std::array::from_fn(|c| 1.0 * want_world[c] + 2.0 * want_world[4 + c] + 3.0 * want_world[8 + c]);
        assert!(close(got, want), "{got:?} vs {want:?}");
        // Without the orientation bone the attach bone's world frame carries it.
        let plain = attached_offset([1.0, 2.0, 3.0], &bone_world);
        let want_plain = std::array::from_fn(|c| 1.0 * bone_world[c] + 2.0 * bone_world[4 + c] + 3.0 * bone_world[8 + c]);
        assert!(close(plain, want_plain));
    }

    fn close4(a: &[f32; 16], b: &[f32; 16]) -> bool {
        (0..16).all(|i| (a[i] - b[i]).abs() < 1e-4)
    }
    fn translation(m: &[f32; 16]) -> [f32; 3] {
        [m[12], m[13], m[14]]
    }

    /// Without a rotation offset the spawn transform is `T(offset) x R x base`: its point is the base origin plus
    /// [`spawn_offset`], its rotation `R x base`.
    #[test]
    fn spawn_matrix_matches_the_offset_placement() {
        let unit = yaw(0.4, 1.2, [3.0, 0.5, -2.0]);
        let attach = rot_x(0.9, [0.0, 2.0, 0.3]);
        let orient = yaw(-1.1, 1.0, [0.0, 0.0, 0.0]);
        let offset = [0.5, -1.0, 2.0];
        for o in [None, Some(Orient { attach: Some(&attach), orient: &orient }), Some(Orient { attach: None, orient: &orient })] {
            let m = spawn_matrix(&unit, o, offset, [0.0; 3]);
            let d = spawn_offset(offset, &unit, o);
            assert!(close(translation(&m), std::array::from_fn(|c| unit[12 + c] + d[c])), "{m:?}");
            let r = match o {
                Some(o) => multiply(&relative(o), &unit),
                None => unit,
            };
            assert!((0..12).all(|i| (m[i] - r[i]).abs() < 1e-4), "{m:?} vs {r:?}");
        }
        // Attached (identity base): the transform is local to the socket; the socket product gives the world.
        let bone_world = multiply(&attach, &unit);
        let local = spawn_matrix(&IDENTITY, Some(Orient { attach: Some(&attach), orient: &orient }), offset, [0.0; 3]);
        let world = multiply(&local, &bone_world);
        // R x attach = the orientation bone's rotation at the attach bone's origin.
        let want_rot = multiply(&orient, &unit);
        assert!((0..12).all(|i| (world[i] - want_rot[i]).abs() < 1e-4), "{world:?}");
        let d = spawn_offset(offset, &bone_world, Some(Orient { attach: Some(&attach), orient: &orient }));
        assert!(close(translation(&world), std::array::from_fn(|c| bone_world[12 + c] + d[c])));
    }

    /// The rotation offset: 2 degrees about z turns the frame's x row to (cos 2, sin 2, 0); the three axes compose
    /// as `q_z x q_y x q_x` (x first, row vectors `M(x) x M(y) x M(z)`); the spawn point stays.
    #[test]
    fn rotation_offset_composes_z_y_x() {
        let m = spawn_matrix(&IDENTITY, None, [0.0; 3], [0.0, 0.0, 2.0]);
        let a = 2.0f32.to_radians();
        assert!(close([m[0], m[1], m[2]], [a.cos(), a.sin(), 0.0]), "{m:?}");
        let one = |d: [f32; 3]| spawn_matrix(&IDENTITY, None, [0.0; 3], d);
        let (x, y, z) = (25.0, -40.0, 70.0);
        let all = one([x, y, z]);
        let want = multiply(&multiply(&one([x, 0.0, 0.0]), &one([0.0, y, 0.0])), &one([0.0, 0.0, z]));
        assert!(close4(&all, &want), "{all:?} vs {want:?}");
        // The Evil Hut skill1 event: (0, 2, 0) on root, rotation (60, 0, 90): the point stays (0, 2, 0) and the
        // effect's +z row is e_z x M(x 60) x M(z 90) = (0.8660, 0, 0.5).
        let hut = spawn_matrix(&IDENTITY, None, [0.0, 2.0, 0.0], [60.0, 0.0, 90.0]);
        assert!(close(translation(&hut), [0.0, 2.0, 0.0]));
        assert!(close([hut[8], hut[9], hut[10]], [0.866_025_4, 0.0, 0.5]), "{hut:?}");
        // On a turned base the offset rotates the effect about the base's own axes (the base rows here).
        let unit = yaw(0.7, 1.0, [4.0, 0.0, 1.0]);
        let turned = spawn_matrix(&unit, None, [1.0, 0.0, 0.0], [0.0, 30.0, 0.0]);
        assert!(close(translation(&turned), std::array::from_fn(|c| unit[12 + c] + unit[c])));
    }

    /// The heading of a yawed (and scaled) transform is the yaw quaternion (0, sin a/2, 0, cos a/2), the owner
    /// rotation `heading_quat` gives the facing (sin a, 0, cos a).
    #[test]
    fn heading_of_a_yaw() {
        for (a, s) in [(0.0f32, 1.0f32), (0.8, 1.0), (2.5, 1.4), (-1.9, 0.7)] {
            let q = matrix_heading(&yaw(a, s, [9.0, 1.0, 2.0]));
            let want = [0.0, (a * 0.5).sin(), 0.0, (a * 0.5).cos()];
            let same = (0..4).all(|i| (q[i] - want[i]).abs() < 1e-4) || (0..4).all(|i| (q[i] + want[i]).abs() < 1e-4);
            assert!(same, "yaw {a}: {q:?} vs {want:?}");
            let fwd = crate::map_particles::diablo::heading_quat([a.sin(), 0.0, a.cos()]);
            assert!((0..4).all(|i| (fwd[i] - want[i]).abs() < 1e-4), "{fwd:?}");
        }
    }

    /// A posed socket turned 0.6457 rad: (3, 0, 0) lands at (7.3959, -2, 7.1946) from the origin (5, -2, 9), the
    /// translation of T(offset) x basis.
    #[test]
    fn matches_the_socket_product() {
        let basis = yaw(0.6457, 1.0, [5.0, -2.0, 9.0]);
        let t = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 3.0, 0.0, 0.0, 1.0];
        let p = multiply(&t, &basis);
        let d = attached_offset([3.0, 0.0, 0.0], &basis);
        assert!(close(d, [p[12] - 5.0, p[13] + 2.0, p[14] - 9.0]));
        let at = [5.0 + d[0], -2.0 + d[1], 9.0 + d[2]];
        // Reference values rounded to four places.
        assert!((0..3).all(|c| (at[c] - [7.3959, -2.0, 7.1946][c]).abs() < 2e-4), "{at:?}");
        assert_eq!(attached_offset([0.0; 3], &basis), [0.0; 3]);
    }
}
