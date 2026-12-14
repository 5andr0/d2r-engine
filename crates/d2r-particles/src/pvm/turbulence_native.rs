//! Native-parity procedural vector field: the original sampler's basis
//! construction, rotation and analytic-gradient cubic curl kernel (STATIC), checked offline
//! against the emulated original functions (Charged Bolt suite and the HandofGodMissile tangle queries).
//!
//! Verified branch only: procedural data source, Interpolator 1 (cubic), FlowFactor 1,
//! DivergenceFactor 0, FastFakeFlow false, coordinate mode 0 (identity, retained runtime
//! observation). The result is twice the curl of the three offset potentials. Other
//! branches stay on the older reconstruction in `turbulence.rs` (UNRESOLVED).
//!
//! The operation order follows `context/vectorfield/kernel.rs`, which ports the
//! same original kernel for the source-context path (limited there to two octaves).

const PERM: [usize; 256] = super::noise::perlin_permutation!();
const fn f(bits: u32) -> f32 {
    f32::from_bits(bits)
}
const OFFSETS: [[f32; 3]; 3] = [
    [0.; 3],
    [f(1106990072), f(1111452025), f(1095544865)],
    [f(3278447903), f(3269644517), f(3275312988)],
];

/// Native construction: seeded SIMD twister state, then 256 basis angles and 256 spin rates.
#[derive(Clone, Debug)]
pub struct NativeField {
    /// Unrotated scalar table (the construction values `g`), used when the rotation is 0.
    pub table: [f32; 256],
    pub basis: [f32; 256],
    pub spin: [f32; 256],
}

fn seeded(seed: u32) -> [u32; 624] {
    let mut state = [0u32; 624];
    state[0] = seed;
    for i in 1..624 {
        state[i] = 1812433253u32.wrapping_mul(state[i - 1] ^ (state[i - 1] >> 30)).wrapping_add(i as u32);
    }
    let mut c: [u32; 4] = state[616..620].try_into().unwrap();
    let mut d: [u32; 4] = state[620..624].try_into().unwrap();
    let mask = [0xdfffffef, 0xddfecb7f, 0xbffaffff, 0xbffffff6];
    for i in 0..156 {
        let a: [u32; 4] = state[i * 4..i * 4 + 4].try_into().unwrap();
        let j = (i + 122) % 156;
        let b: [u32; 4] = state[j * 4..j * 4 + 4].try_into().unwrap();
        let r = std::array::from_fn(|k| {
            a[k] ^ ((a[k] << 8) | if k > 0 { a[k - 1] >> 24 } else { 0 })
                ^ ((b[k] >> 11) & mask[k])
                ^ ((c[k] >> 8) | if k < 3 { c[k + 1] << 24 } else { 0 })
                ^ (d[k] << 18)
        });
        state[i * 4..i * 4 + 4].copy_from_slice(&r);
        c = d;
        d = r;
    }
    state
}
/// Original polynomial inverse sine.
fn inverse_sine(value: f32) -> f32 {
    let x = value.abs().min(1.);
    let mut q = x * f(3146702705) + f(1017084477);
    for coefficient in [3174619780, 1035217724, 3193679493, 1070141403] {
        q = q * x + f(coefficient);
    }
    q *= (1. - x).sqrt();
    let selected = if value < 0. { f(1078530011) - q } else { q };
    f(1070141403) - selected
}
/// Original polynomial sine. Out-of-range phases (CVTT domain) return 0: UNRESOLVED.
fn sine(angle: f32) -> f32 {
    let p = angle * f(1042479491);
    if !(p.is_finite() && (-2147483648. ..2147483648.).contains(&p)) {
        return 0.;
    }
    let mut x = (p - (p as i32 as f32)).abs();
    x = x + x;
    x -= 1.;
    if p < 0. {
        x = -x;
    }
    let mut y = x * (-4.);
    y -= x.abs() * y;
    (y.abs() * y - y) * f(1046831718) + y
}

impl NativeField {
    pub fn new(seed: u32, variation: f32) -> Self {
        let state = seeded(seed);
        let mut table = [0.; 256];
        let mut basis = [0.; 256];
        let mut spin = [0.; 256];
        let tau = f(1086918619);
        let pi = f(1078530011);
        let old_amp = 0.2f32 * pi;
        let old_low = tau - old_amp;
        let span = (tau + old_amp) - old_low;
        let bias = old_low - span;
        let new_amp = variation * pi;
        let factor = new_amp / old_amp;
        let new_low = tau - new_amp;
        for i in 0..256 {
            let raw = f((state[i] & 0x7fffff) | 0x3f800000) * 2. - 3.;
            let g = if i & 1 != 0 { f32::from_bits(raw.to_bits() ^ 0x80000000) } else { raw };
            table[i] = g;
            basis[i] = inverse_sine(g);
            let raw = f((state[i + 256] & 0x7fffff) | 0x3f800000) * span + bias;
            // Uniform-spin branch below 1e-5 follows the C++ reconstruction; only variation
            // 0.5 is checked against native.
            spin[i] = if variation < 1.0e-5 { tau } else { (raw - old_low) * factor + new_low };
        }
        Self { table, basis, spin }
    }
    /// Scalar table for a rotation phase (`time * TimeScale + TimeBase`).
    pub fn rotated(&self, phase: f32) -> [f32; 256] {
        if phase == 0. {
            return self.table;
        }
        std::array::from_fn(|i| sine(self.basis[i] + phase * self.spin[i]))
    }
}

/// Cubic analytic-gradient curl, times two, over `(frequency, amplitude)` octaves.
pub fn velocity(table: &[f32; 256], octaves: &[(f32, f32)], p: [f32; 3]) -> [f32; 3] {
    let mut potential = [[0.; 3]; 3];
    for &(frequency, amplitude) in octaves {
        for j in 0..3 {
            let q = std::array::from_fn(|k| p[k] * frequency + OFFSETS[j][k]);
            let g = gradient(table, q);
            for k in 0..3 {
                potential[j][k] += amplitude * g[k];
            }
        }
    }
    let curl = [
        potential[2][1] - potential[1][2],
        potential[0][2] - potential[2][0],
        potential[1][0] - potential[0][1],
    ];
    curl.map(|v| v + v)
}

fn cell(q: [f32; 3]) -> Option<([i32; 3], [f32; 3])> {
    if !q.iter().all(|v| v.is_finite() && *v >= -2147483520. && *v < 2147483520.) {
        return None;
    }
    let trunc = q.map(|v| v as i32);
    let negative: [bool; 3] = std::array::from_fn(|i| q[i] < (trunc[i] as f32));
    let c = std::array::from_fn(|i| trunc[i] - i32::from(negative[i]));
    let t = std::array::from_fn(|i| (q[i] - trunc[i] as f32) + if negative[i] { 1. } else { 0. });
    Some((c, t))
}
fn corners(table: &[f32; 256], cell: [i32; 3]) -> [[[f32; 2]; 2]; 2] {
    std::array::from_fn(|x| {
        std::array::from_fn(|y| {
            std::array::from_fn(|z| {
                let a = PERM[(cell[0].wrapping_add(x as i32) & 255) as usize];
                let b = PERM[(a.wrapping_add((cell[1] & 255) as usize).wrapping_add(y)) & 255];
                table[(b + (cell[2] & 255) as usize + z) & 255]
            })
        })
    })
}
fn gradient(table: &[f32; 256], q: [f32; 3]) -> [f32; 3] {
    // Outside the integer-floor domain the original behaviour is UNRESOLVED; contribute 0.
    let Some((cell, t)) = cell(q) else { return [0.; 3] };
    let v = corners(table, cell);
    let s = t.map(|x| (3. - (x + x)) * (x * x));
    let ds = t.map(|x| x * 6. - x * (x * 6.));
    let [v000, v100, v010, v110, v001, v101, v011, v111] =
        [v[0][0][0], v[1][0][0], v[0][1][0], v[1][1][0], v[0][0][1], v[1][0][1], v[0][1][1], v[1][1][1]];
    let a = [v100 - v000, v010 - v000, v001 - v000];
    let differences = [v110 - v010, v011 - v001, v101 - v100];
    let b: [f32; 3] = std::array::from_fn(|i| differences[i] - a[i]);
    let coefficient = (v000 - v111) + ((differences[0] + differences[1]) + differences[2]);
    [
        ((b[2] * s[2] - (coefficient * s[2]) * s[1]) + (s[1] * b[0] + a[0])) * ds[0],
        ((b[0] * s[0] - (coefficient * s[0]) * s[2]) + (s[2] * b[1] + a[1])) * ds[1],
        ((b[1] * s[1] - (coefficient * s[1]) * s[0]) + (s[0] * b[2] + a[2])) * ds[2],
    ]
}

#[cfg(test)]
mod tests {
    use super::super::turbulence::Turbulence;

    fn charged() -> Turbulence {
        Turbulence::from_values(0.4, 0.3, 4.0, 4, 0.4, 0.5, 1.0, 1.0, 0.5)
    }
    fn hog() -> Turbulence {
        Turbulence::from_values(1.0, 0.08, 1.0, 4, 0.49, 0.504, 0.0, 1.0, 0.5)
    }
    fn arr(v: &serde_json::Value) -> [f32; 3] {
        std::array::from_fn(|i| v[i].as_f64().unwrap() as f32)
    }
    fn err(a: [f32; 3], b: [f32; 3]) -> f32 {
        (0..3).map(|i| (a[i] - b[i]).abs()).fold(0., f32::max)
    }

    /// One run checks both emulated-native suites (paths via env; evidence lives outside the crate):
    /// TURB_CHARGED = charged68 native-vector-suite.json, TURB_HOG = hog-native.json.
    #[test]
    #[ignore]
    fn native_vector_suites() {
        let mut worst = 0f32;
        if let Ok(path) = std::env::var("TURB_CHARGED") {
            let d: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
            let t = charged();
            let mut n = 0;
            let mut e = 0f32;
            for c in d["cases"].as_array().unwrap() {
                if c["coordinateMode"].as_u64() != Some(0) {
                    continue;
                }
                let got = t.velocity(arr(&c["query"]), c["time"].as_f64().unwrap() as f32);
                e = e.max(err(got, arr(&c["native"])));
                n += 1;
            }
            println!("turb charged cases {n} max err {e:e}");
            worst = worst.max(e);
        }
        if let Ok(path) = std::env::var("TURB_HOG") {
            let d: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
            let t = hog();
            let mut n = 0;
            let mut e = 0f32;
            let mut e_old = 0f32;
            for r in d["rows"].as_array().unwrap() {
                let q: [f32; 3] = std::array::from_fn(|i| {
                    f32::from_bits(u32::from_str_radix(r["query_bits"][i].as_str().unwrap(), 16).unwrap())
                });
                let got = t.velocity(q, r["age"].as_f64().unwrap() as f32);
                e = e.max(err(got, arr(&r["native"])));
                e_old = e_old.max(err(t.velocity_old(q, r["age"].as_f64().unwrap() as f32), arr(&r["native"])));
                n += 1;
            }
            println!("turb hog rows {n} max err {e:e} (old reconstruction {e_old:e})");
            worst = worst.max(e);
        }
        assert!(worst < 1.0e-5, "native vector-field mismatch {worst:e}");
    }
}
