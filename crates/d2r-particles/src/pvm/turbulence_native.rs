//! Native-parity procedural vector field: original basis construction, phase rotation,
//! and all nine procedural evaluation branches (Linear/Cubic/Quintic x FastFakeFlow,
//! analytic-gradient doubled curl for pure unit flow, and shared-cell finite-difference
//! curl blended with potential vector for general FlowFactor/DivergenceFactor).

const PERM: [usize; 256] = super::noise::perlin_permutation!();
const fn f(bits: u32) -> f32 {
    f32::from_bits(bits)
}
const OFFSETS: [[f32; 3]; 3] = [
    [0.; 3],
    [f(1106990072), f(1111452025), f(1095544865)],
    [f(3278447903), f(3269644517), f(3275312988)],
];
const EPS: f32 = f(0x38d1b717);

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
/// Original polynomial sine. Out-of-range phases (CVTT domain) return 0.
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
    analytic_curl_x2(table, octaves, 1, p)
}

/// Full procedural turbulence evaluation covering all nine native branches:
/// - `fast_fake_flow`: forward finite-difference gradient of one offset potential (step `2 * eps`)
/// - `flow == 1.0 && divergence == 0.0`: analytic-gradient doubled curl of three offset potentials
/// - general `flow` / `divergence`: shared-cell central finite-difference curl blended with potential vector
#[allow(clippy::too_many_arguments)]
pub fn evaluate(
    table: &[f32; 256],
    octaves: &[(f32, f32)],
    interpolator: u32,
    flow: f32,
    divergence: f32,
    fast_fake_flow: bool,
    p: [f32; 3],
) -> [f32; 3] {
    if fast_fake_flow {
        return fast_fake_flow_velocity(table, octaves, interpolator, p);
    }
    if flow == 1.0 && divergence == 0.0 {
        return analytic_curl_x2(table, octaves, interpolator, p);
    }
    mixed_flow_velocity(table, octaves, interpolator, flow, divergence, p)
}

fn analytic_curl_x2(table: &[f32; 256], octaves: &[(f32, f32)], interpolator: u32, p: [f32; 3]) -> [f32; 3] {
    let mut potential = [[0.; 3]; 3];
    for &(frequency, amplitude) in octaves {
        for j in 0..3 {
            let q = std::array::from_fn(|k| p[k] * frequency + OFFSETS[j][k]);
            let g = gradient(table, interpolator, q);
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

fn fast_fake_flow_velocity(table: &[f32; 256], octaves: &[(f32, f32)], interpolator: u32, p: [f32; 3]) -> [f32; 3] {
    let step = EPS + EPS;
    let base = [
        p,
        [p[0] + step, p[1], p[2]],
        [p[0], p[1] + step, p[2]],
        [p[0], p[1], p[2] + step],
    ];
    let mut acc = [0f32; 4];
    for &(frequency, amplitude) in octaves {
        let mut probes = base;
        for probe in &mut probes {
            for k in 0..3 {
                probe[k] = probe[k] * frequency + OFFSETS[1][k];
            }
        }
        let values = shared_cell(table, interpolator, probes);
        for k in 0..4 {
            acc[k] += amplitude * values[k];
        }
    }
    [
        (acc[1] - acc[0]) * 5000.,
        (acc[2] - acc[0]) * 5000.,
        (acc[3] - acc[0]) * 5000.,
    ]
}

fn mixed_flow_velocity(
    table: &[f32; 256],
    octaves: &[(f32, f32)],
    interpolator: u32,
    flow: f32,
    divergence: f32,
    p: [f32; 3],
) -> [f32; 3] {
    let mut potential = [[0.; 4]; 3];
    let mut vector = [0.; 3];
    for &(frequency, amplitude) in octaves {
        for j in 0..3 {
            let axes = [[2, 1], [0, 2], [1, 0]][j];
            let mut probes = [p; 4];
            probes[0][axes[0]] += EPS;
            probes[1][axes[0]] -= EPS;
            probes[2][axes[1]] += EPS;
            probes[3][axes[1]] -= EPS;
            for probe in &mut probes {
                for k in 0..3 {
                    probe[k] = probe[k] * frequency + OFFSETS[j][k];
                }
            }
            let values = shared_cell(table, interpolator, probes);
            for k in 0..4 {
                potential[j][k] += amplitude * values[k];
            }
            let q = std::array::from_fn(|k| p[k] * frequency + OFFSETS[j][k]);
            vector[j] += amplitude * value(table, interpolator, q);
        }
    }
    let [a, b, c] = potential;
    let curl = [
        ((c[0] - c[1]) + (b[3] - b[2])) * 5000.,
        ((c[3] - c[2]) + (a[0] - a[1])) * 5000.,
        ((b[0] - b[1]) + (a[3] - a[2])) * 5000.,
    ];
    std::array::from_fn(|i| (vector[i] - curl[i]) * divergence + curl[i] * flow)
}

#[inline]
fn fade(x: f32, interpolator: u32) -> f32 {
    match interpolator {
        0 => x,
        1 => (3. - (x + x)) * (x * x),
        2 => {
            let cube = (x * x) * x;
            ((6. * x - 15.) * x + 10.) * cube
        }
        _ => x,
    }
}

#[inline]
fn fade_deriv(x: f32, interpolator: u32) -> f32 {
    match interpolator {
        0 => 1.,
        1 => x * 6. - x * (x * 6.),
        2 => ((30. * x - 60.) * x + 30.) * (x * x),
        _ => 1.,
    }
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

fn value_in_cell(v: [[[f32; 2]; 2]; 2], t: [f32; 3], interpolator: u32) -> f32 {
    let s = t.map(|x| fade(x, interpolator));
    let x00 = (v[1][0][0] - v[0][0][0]) * s[0] + v[0][0][0];
    let x10 = (v[1][1][0] - v[0][1][0]) * s[0] + v[0][1][0];
    let x01 = (v[1][0][1] - v[0][0][1]) * s[0] + v[0][0][1];
    let x11 = (v[1][1][1] - v[0][1][1]) * s[0] + v[0][1][1];
    let y0 = (x10 - x00) * s[1] + x00;
    let y1 = (x11 - x01) * s[1] + x01;
    (y1 - y0) * s[2] + y0
}

fn value(table: &[f32; 256], interpolator: u32, q: [f32; 3]) -> f32 {
    let Some((c, t)) = cell(q) else { return 0. };
    value_in_cell(corners(table, c), t, interpolator)
}

fn shared_cell(table: &[f32; 256], interpolator: u32, probes: [[f32; 3]; 4]) -> [f32; 4] {
    let Some((c, first)) = cell(probes[0]) else { return [0.; 4] };
    let v = corners(table, c);
    let mut result = [0.; 4];
    for i in 0..4 {
        if !probes[i].iter().all(|x| x.is_finite()) {
            continue;
        }
        let t = if i == 0 {
            first
        } else {
            std::array::from_fn(|k| (probes[i][k] - probes[0][k]) + first[k])
        };
        result[i] = value_in_cell(v, t, interpolator);
    }
    result
}

fn gradient(table: &[f32; 256], interpolator: u32, q: [f32; 3]) -> [f32; 3] {
    // Outside the integer-floor domain, contribute 0.
    let Some((cell, t)) = cell(q) else { return [0.; 3] };
    let v = corners(table, cell);
    let s = t.map(|x| fade(x, interpolator));
    let ds = t.map(|x| fade_deriv(x, interpolator));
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
    use super::*;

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

    #[test]
    fn all_nine_procedural_branches_are_finite_and_consistent() {
        let field = NativeField::new(0x4269cafe, 0.5);
        let table = field.rotated(1.0);
        let unit_octave = [(1.0f32, 0.08f32)];
        let octaves = [(1.0f32, 0.08f32), (2.0408163, 0.04032)];
        let freq_scaled_octaves = octaves.map(|(freq, amp)| (freq, amp * freq));
        let p = [0.37, -1.23, 2.41];

        for interp in 0..=2 {
            // Analytic doubled curl (flow = 1, divergence = 0, fast_fake_flow = false).
            let analytic = evaluate(&table, &octaves, interp, 1.0, 0.0, false, p);
            assert!(analytic.iter().all(|v| v.is_finite()), "interp {interp} analytic finite");
            assert!(analytic.iter().any(|&v| v != 0.0), "interp {interp} analytic nonzero");

            // At OFFSETS[2] (~233), f32 ULP is ~1.5e-5, so central FD with 2*EPS = 2e-4 carries
            // up to ~8% float quantization noise relative to the exact analytic derivative.
            let within_f32_fd_tol = |a: [f32; 3], b: [f32; 3]| -> bool {
                (0..3).all(|i| {
                    let tol = 0.08 * a[i].abs().max(b[i].abs()) + 2e-3;
                    (a[i] - b[i]).abs() <= tol
                })
            };

            // For a unit-frequency octave, finite-difference curl at flow = 2.0 matches the
            // analytic doubled curl directly (chain-rule frequency factor = 1.0).
            let unit_analytic = evaluate(&table, &unit_octave, interp, 1.0, 0.0, false, p);
            let unit_fd_double = evaluate(&table, &unit_octave, interp, 2.0, 0.0, false, p);
            assert!(
                within_f32_fd_tol(unit_analytic, unit_fd_double),
                "interp {interp}: unit-freq analytic 2*curl {unit_analytic:?} vs FD flow=2 {unit_fd_double:?}"
            );

            // For multi-octave fields, FD perturbs in world space before scaling by frequency,
            // so FD curl at flow = 2.0 matches analytic doubled curl with frequency-scaled amplitudes.
            let analytic_scaled = evaluate(&table, &freq_scaled_octaves, interp, 1.0, 0.0, false, p);
            let fd_double = evaluate(&table, &octaves, interp, 2.0, 0.0, false, p);
            assert!(
                within_f32_fd_tol(analytic_scaled, fd_double),
                "interp {interp}: scaled analytic 2*curl {analytic_scaled:?} vs FD flow=2 {fd_double:?}"
            );

            // Divergence blend (flow = 0.0, divergence = 1.0) equals the potential vector.
            let div_only = evaluate(&table, &octaves, interp, 0.0, 1.0, false, p);
            assert!(div_only.iter().all(|v| v.is_finite()) && div_only.iter().any(|&v| v != 0.0));

            // FastFakeFlow forward finite difference is finite and nonzero.
            let fake = evaluate(&table, &octaves, interp, 1.0, 0.0, true, p);
            assert!(fake.iter().all(|v| v.is_finite()) && fake.iter().any(|&v| v != 0.0));
        }

        // Cubic helper matches generic evaluate bit-identically.
        assert_eq!(
            velocity(&table, &octaves, p).map(f32::to_bits),
            evaluate(&table, &octaves, 1, 1.0, 0.0, false, p).map(f32::to_bits)
        );
    }

    #[test]
    fn phase_zero_preserves_constructor_table_and_uniform_spin_matches_tau() {
        let field = NativeField::new(0x4269cafe, 0.5);
        assert_eq!(field.rotated(0.0).map(f32::to_bits), field.table.map(f32::to_bits));
        assert_ne!(field.rotated(0.25).map(f32::to_bits), field.table.map(f32::to_bits));

        let uniform = NativeField::new(0x4269cafe, 0.0);
        assert!(uniform.spin.iter().all(|&s| s == f(1086918619)));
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
