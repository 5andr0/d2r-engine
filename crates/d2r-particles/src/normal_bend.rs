//! Native mode-0 billboard vertex normals and tangents (NormalBend), lane 902.
//!
//! Chain (STATIC): the billboard-source builder stores
//! `factor = NormalBend && NormalBendingFactor present ? NormalBendingFactor : 0`;
//! the BillboardingMode 0 kernel calls the bend helper once per batch and
//! rotates every corner vector per particle by the particle angle about
//! `k = sign * C` (Rodrigues), the same rotation as the corner positions.
//! Labels: reference slice + CPU closed form (max abs diff 1.27e-7 over 144
//! vertices). Only BillboardingMode 0 calls it; other modes UNRESOLVED.
//!
//! `A`, `B`, `C` are rows 0..2 of the per-view matrix copied by the job
//! builder. The corner positions use the same `A`, `B`
//! (`P + R(angle) (u A + v B) size`), so `A`/`B` are the camera right/up rows
//! (HYPOTHESIS in 901, pinned here by the shared position formula).

/// Corner order of vertex 0..3: `(u, v)` along `A`, `B`.
pub const CORNERS: [(f32, f32); 4] = [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)];
/// Upper clamp of the bending factor (no lower clamp; `factor == 0` takes the unbent path).
pub const MAX_FACTOR: f32 = 0.99;

/// Per-vertex normal (xyz) and tangent (xyz, w = 1.0) of one billboard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    pub normal: [f32; 3],
    pub tangent: [f32; 4],
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(s: f32, v: [f32; 3]) -> [f32; 3] {
    [s * v[0], s * v[1], s * v[2]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn normalize(v: [f32; 3]) -> [f32; 3] {
    mul(1. / dot(v, v).sqrt(), v)
}
/// Rodrigues rotation `v cos + (k x v) sin + k (k.v)(1 - cos)`.
pub fn rotate(v: [f32; 3], k: [f32; 3], cos: f32, sin: f32) -> [f32; 3] {
    add(add(mul(cos, v), mul(sin, cross(k, v))), mul(dot(k, v) * (1. - cos), k))
}

/// Unrotated corner vectors of the bend helper.
/// `t = min(f, 0.99)`, `s = 1 - t`;
/// `N = (s C + t (u A + v B)) / sqrt(2 t^2 + s^2)`,
/// `T = (normalize(A - t (u v B + u C)), 1)`; `f == 0`: `N = C`, `T = (A, 1)`.
pub fn bend(a: [f32; 3], b: [f32; 3], c: [f32; 3], factor: f32) -> [Corner; 4] {
    CORNERS.map(|(u, v)| {
        if factor == 0. {
            return Corner { normal: c, tangent: [a[0], a[1], a[2], 1.] };
        }
        let t = factor.min(MAX_FACTOR);
        let s = 1. - t;
        let n = mul(1. / (2. * t * t + s * s).sqrt(), add(mul(s, c), mul(t, add(mul(u, a), mul(v, b)))));
        let tt = normalize(add(a, mul(-t, add(mul(u * v, b), mul(u, c)))));
        Corner { normal: n, tangent: [tt[0], tt[1], tt[2], 1.] }
    })
}

/// Final per-vertex normal/tangent of one particle: [`bend`] rotated by
/// `angle` about `sign * C` (sign +1: table byte != 0; every known direct
/// write selects +1, indirect writers UNRESOLVED).
pub fn billboard(a: [f32; 3], b: [f32; 3], c: [f32; 3], factor: f32, angle: f32, sign: f32) -> [Corner; 4] {
    let k = mul(sign, c);
    let (sin, cos) = (angle.sin(), angle.cos());
    bend(a, b, c, factor).map(|x| {
        let n = rotate(x.normal, k, cos, sin);
        let t = rotate([x.tangent[0], x.tangent[1], x.tangent[2]], k, cos, sin);
        Corner { normal: n, tangent: [t[0], t[1], t[2], 1.] }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: ([f32; 3], [f32; 3], [f32; 3]) = ([1., 0., 0.], [0., 1., 0.], [0., 0., 1.]);
    /// 901 "tilted" basis (right, up, C = right x up toward the eye), derived by 901 from the 887 gameplay
    /// eye offset (within 1e-3 of the original camera rotation rows).
    const TILT: ([f32; 3], [f32; 3], [f32; 3]) = (
        [0.707_106_77, 0.0, -0.707_106_77],
        [-0.352_984_6, 0.866_489_3, -0.352_984_6],
        [0.612_700_5, 0.499_195_6, 0.612_700_5],
    );
    fn check(got: [Corner; 4], n: [[f32; 3]; 4], t: [[f32; 3]; 4]) {
        for i in 0..4 {
            for c in 0..3 {
                assert!((got[i].normal[c] - n[i][c]).abs() < 2e-6, "N{i} {:?} vs {:?}", got[i].normal, n[i]);
                assert!((got[i].tangent[c] - t[i][c]).abs() < 2e-6, "T{i} {:?} vs {:?}", got[i].tangent, t[i]);
            }
            assert_eq!(got[i].tangent[3], 1.0);
        }
    }
    /// 901 reference vectors (case 7, particle angle 0.5).
    #[test]
    fn tilted_half_bend_matches_reference() {
        let (a, b, c) = TILT;
        check(
            billboard(a, b, c, 0.5, 0.5, 1.),
            [[0.467_748_34, -0.390_656_83, 0.792_842_15], [0.988_881_7, 0.089_025_56, -0.119_110_75], [0.239_737_18, 0.967_078_2, -0.085_356_63], [-0.281_396_15, 0.487_395_9, 0.826_596_26]],
            [[0.883_493_5, 0.232_543_89, -0.406_648_07], [-0.146_499_6, 0.445_829_4, -0.883_048_1], [0.383_225_56, -0.175_047_67, -0.906_915_9], [0.353_768_26, 0.853_420_97, -0.382_780_25]],
        );
    }
    /// Case 11: factor 1.0 (clamped to 0.99), angle pi/2, table index 2 (sign -1).
    #[test]
    fn clamped_factor_and_negative_axis_match_reference() {
        let (a, b, c) = TILT;
        check(
            billboard(a, b, c, 1.0, std::f32::consts::FRAC_PI_2, -1.),
            [[-0.745_202_5, 0.616_250_2, 0.254_771_9], [-0.246_019_72, -0.609_119_4, 0.753_954_7], [0.753_954_7, -0.609_119_36, -0.246_019_7], [0.254_771_9, 0.616_250_2, -0.745_202_5]],
            [[0.150_839_21, -0.216_379_34, 0.964_586_7], [0.259_483_16, -0.790_86, -0.554_264_3], [-0.554_264_25, -0.790_86, 0.259_483_13], [0.964_586_6, -0.216_379_31, 0.150_839_21]],
        );
    }
    /// Case 4: identity basis, factor 0.5, angle 0.5, sign -1.
    #[test]
    fn identity_basis_matches_reference() {
        let (a, b, c) = ID;
        check(
            billboard(a, b, c, 0.5, 0.5, -1.),
            [[-0.783_468_96, -0.229_876_04, 0.577_350_26], [0.229_876_04, -0.783_468_96, 0.577_350_26], [0.783_468_96, 0.229_876_04, 0.577_350_26], [-0.229_876_04, 0.783_468_96, 0.577_350_26]],
            [[0.520_818_47, -0.749_720_9, 0.408_248_28], [0.912_267_8, -0.033_177_73, -0.408_248_28], [0.520_818_47, -0.749_720_9, -0.408_248_28], [0.912_267_8, -0.033_177_73, 0.408_248_28]],
        );
    }
    /// Case 6: factor 0 takes the unbent path N = C, T = (A, 1) before the rotation.
    #[test]
    fn unbent_path_is_c_and_a() {
        let (a, b, c) = TILT;
        let n = [0.612_700_46, 0.499_195_6, 0.612_700_46];
        let t = [0.451_314_75, 0.415_417_1, -0.789_774_36];
        check(billboard(a, b, c, 0.0, 0.5, 1.), [n; 4], [t; 4]);
        assert_eq!(bend(a, b, c, 0.0)[2], Corner { normal: c, tangent: [a[0], a[1], a[2], 1.] });
    }
    /// Every case of the local reference fixture (12 cases x 3 angles x 4 vertices), read from `D2R_NORMAL_BEND`.
    #[test]
    #[ignore = "local reference fixture"]
    fn every_reference_vector_matches() {
        let Ok(path) = std::env::var("D2R_NORMAL_BEND") else { return };
        let d: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let v3 = |v: &serde_json::Value| -> [f32; 3] { std::array::from_fn(|i| v[i].as_f64().unwrap() as f32) };
        let table = [1., 1., -1., -1., 1., 1., -1., -1.];
        let (mut n, mut worst) = (0, 0f32);
        for case in d["cases"].as_array().unwrap() {
            let sign = table[case["axis_table_index"].as_u64().unwrap() as usize];
            for p in case["particles"].as_array().unwrap() {
                let got = billboard(v3(&case["A"]), v3(&case["B"]), v3(&case["C"]), case["factor"].as_f64().unwrap() as f32, p["angle"].as_f64().unwrap() as f32, sign);
                for i in 0..4 {
                    let en = v3(&p["normal"][i]);
                    let et = v3(&p["tangent"][i]);
                    for c in 0..3 {
                        worst = worst.max((got[i].normal[c] - en[c]).abs()).max((got[i].tangent[c] - et[c]).abs());
                    }
                    assert_eq!(p["tangent"][i][3].as_f64(), Some(1.0));
                    n += 1;
                }
            }
        }
        assert_eq!(n, 144);
        assert!(worst < 2e-6, "max abs diff {worst}");
        eprintln!("NormalBend 901 vectors: {n} vertices, max abs diff {worst:e}");
    }
}
