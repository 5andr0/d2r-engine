//! Source seeded value-noise kernels; scalar cells retain SSE operation order.
use super::*;
const PERM: [usize; 256] = super::super::super::noise::perlin_permutation!();
const fn f(bits: u32) -> f32 {
    f32::from_bits(bits)
}
const OFFSETS: [[f32; 3]; 3] = [
    [0.; 3],
    [f(1106990072), f(1111452025), f(1095544865)],
    [f(3278447903), f(3269644517), f(3275312988)],
];
pub(super) struct Noise {
    pub(super) table: [f32; 513],
    basis: [f32; 256],
    spin: [f32; 256],
    pub(super) phase: f32,
}
fn seeded(seed: u32) -> [u32; 624] {
    let mut state = [0u32; 624];
    state[0] = seed;
    for i in 1..624 {
        state[i] = 1812433253u32
            .wrapping_mul(state[i - 1] ^ (state[i - 1] >> 30))
            .wrapping_add(i as u32);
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
fn sine(angle: f32) -> ContextResult<f32> {
    let p = angle * f(1042479491);
    need(
        p.is_finite() && p >= -2147483648. && p < 2147483648.,
        "source phase CVTT domain exceeded",
    )?;
    let mut x = (p - (p as i32 as f32)).abs();
    x = x + x;
    x -= 1.;
    if p < 0. {
        x = -x;
    }
    let mut y = x * (-4.);
    y -= x.abs() * y;
    Ok((y.abs() * y - y) * f(1046831718) + y)
}
impl Noise {
    #[cfg(test)]
    pub(super) fn construction(&self) -> (&[f32; 256], &[f32; 256]) {
        (&self.basis, &self.spin)
    }
    pub(super) fn new(d: &Definition) -> Self {
        let state = seeded(d.seed);
        let mut table = [0.; 513];
        let mut basis = [0.; 256];
        let mut spin = [0.; 256];
        let tau = f(1086918619);
        let pi = f(1078530011);
        let old_amp = 0.2f32 * pi;
        let old_low = tau - old_amp;
        let span = (tau + old_amp) - old_low;
        let bias = old_low - span;
        let new_amp = d.variation * pi;
        let factor = new_amp / old_amp;
        let new_low = tau - new_amp;
        for i in 0..256 {
            let raw = f((state[i] & 0x7fffff) | 0x3f800000) * 2. - 3.;
            let g = if i & 1 != 0 {
                f32::from_bits(raw.to_bits() ^ 0x80000000)
            } else {
                raw
            };
            table[i] = g;
            table[i + 256] = g;
            basis[i] = inverse_sine(g);
            let raw = f((state[i + 256] & 0x7fffff) | 0x3f800000) * span + bias;
            spin[i] = if d.variation < 1.0e-5 {
                tau
            } else {
                (raw - old_low) * factor + new_low
            };
        }
        table[512] = table[0];
        Self {
            table,
            basis,
            spin,
            phase: 0.,
        }
    }
    pub(super) fn animate(&mut self, phase: f32) -> ContextResult<()> {
        need(phase.is_finite(), "source vector-field phase nonfinite")?;
        if phase == self.phase {
            return Ok(());
        }
        let mut next = [0.; 256];
        for i in 0..256 {
            next[i] = sine(self.basis[i] + phase * self.spin[i])?;
        }
        self.phase = phase;
        self.table[..256].copy_from_slice(&next);
        self.table[256..512].copy_from_slice(&next);
        self.table[512] = self.table[0];
        Ok(())
    }
    pub(super) fn velocity(&self, d: &Definition, p: [f32; 3]) -> ContextResult<[f32; 3]> {
        if d.fast_fake_flow {
            let step = f(0x38d1b717) + f(0x38d1b717);
            let base = [
                p,
                [p[0] + step, p[1], p[2]],
                [p[0], p[1] + step, p[2]],
                [p[0], p[1], p[2] + step],
            ];
            let mut acc = [0.; 4];
            for &(frequency, amplitude) in &d.octaves {
                let mut probes = base;
                for probe in &mut probes {
                    for k in 0..3 {
                        probe[k] = probe[k] * frequency + OFFSETS[1][k];
                    }
                }
                let values = self.shared_cell_with(probes, d.interpolator)?;
                for k in 0..4 {
                    acc[k] += amplitude * values[k];
                }
            }
            let result = [
                (acc[1] - acc[0]) * 5000.,
                (acc[2] - acc[0]) * 5000.,
                (acc[3] - acc[0]) * 5000.,
            ];
            need(
                result.iter().all(|v| v.is_finite()),
                "source fast-fake-flow vector-field overflow",
            )?;
            return Ok(result);
        }
        if d.flow == 1. && d.divergence == 0. {
            let mut potential = [[0.; 3]; 3];
            for &(frequency, amplitude) in &d.octaves {
                for j in 0..3 {
                    let q = std::array::from_fn(|k| p[k] * frequency + OFFSETS[j][k]);
                    let g = self.gradient(q, d.interpolator)?;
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
            let result = curl.map(|v| v + v);
            need(
                result.iter().all(|v| v.is_finite()),
                "source analytic curl overflow",
            )?;
            Ok(result)
        } else {
            let eps = f(0x38d1b717);
            let mut potential = [[0.; 4]; 3];
            let mut vector = [0.; 3];
            for &(frequency, amplitude) in &d.octaves {
                for j in 0..3 {
                    let axes = [[2, 1], [0, 2], [1, 0]][j];
                    let mut probes = [p; 4];
                    probes[0][axes[0]] += eps;
                    probes[1][axes[0]] -= eps;
                    probes[2][axes[1]] += eps;
                    probes[3][axes[1]] -= eps;
                    for probe in &mut probes {
                        for k in 0..3 {
                            probe[k] = probe[k] * frequency + OFFSETS[j][k];
                        }
                    }
                    let values = self.shared_cell_with(probes, d.interpolator)?;
                    for k in 0..4 {
                        potential[j][k] += amplitude * values[k];
                    }
                    let q = std::array::from_fn(|k| p[k] * frequency + OFFSETS[j][k]);
                    vector[j] += amplitude * self.value(q, d.interpolator)?;
                }
            }
            // For each curl component, subtract each pair separately before adding and scaling.
            let [a, b, c] = potential;
            let curl = [
                ((c[0] - c[1]) + (b[3] - b[2])) * 5000.,
                ((c[3] - c[2]) + (a[0] - a[1])) * 5000.,
                ((b[0] - b[1]) + (a[3] - a[2])) * 5000.,
            ];
            let result =
                std::array::from_fn(|i| (vector[i] - curl[i]) * d.divergence + curl[i] * d.flow);
            need(
                result.iter().all(|v| v.is_finite()),
                "source mixed vector-field overflow",
            )?;
            Ok(result)
        }
    }
    fn corners(&self, cell: [i32; 3]) -> [[[f32; 2]; 2]; 2] {
        std::array::from_fn(|x| {
            std::array::from_fn(|y| {
                std::array::from_fn(|z| {
                    let a = PERM[(cell[0].wrapping_add(x as i32) & 255) as usize];
                    let b = PERM[(a.wrapping_add((cell[1] & 255) as usize).wrapping_add(y)) & 255];
                    self.table[(b + (cell[2] & 255) as usize + z) & 255]
                })
            })
        })
    }
    fn gradient(&self, q: [f32; 3], interpolator: u32) -> ContextResult<[f32; 3]> {
        let (cell, t) = cell(q)?;
        let v = self.corners(cell);
        let s = t.map(|x| fade(x, interpolator));
        let ds = t.map(|x| fade_deriv(x, interpolator));
        let [v000, v100, v010, v110, v001, v101, v011, v111] = [
            v[0][0][0], v[1][0][0], v[0][1][0], v[1][1][0], v[0][0][1], v[1][0][1], v[0][1][1],
            v[1][1][1],
        ];
        let a = [v100 - v000, v010 - v000, v001 - v000];
        let differences = [v110 - v010, v011 - v001, v101 - v100];
        let b = std::array::from_fn::<_, 3, _>(|i| differences[i] - a[i]);
        let coefficient = (v000 - v111) + ((differences[0] + differences[1]) + differences[2]);
        Ok([
            ((b[2] * s[2] - (coefficient * s[2]) * s[1]) + (s[1] * b[0] + a[0])) * ds[0],
            ((b[0] * s[0] - (coefficient * s[0]) * s[2]) + (s[2] * b[1] + a[1])) * ds[1],
            ((b[1] * s[1] - (coefficient * s[1]) * s[0]) + (s[0] * b[2] + a[2])) * ds[2],
        ])
    }
    fn value(&self, q: [f32; 3], interpolator: u32) -> ContextResult<f32> {
        let (c, t) = cell(q)?;
        Ok(value_in_cell(self.corners(c), t, interpolator))
    }
    #[cfg(test)]
    pub(super) fn shared_cell(&self, probes: [[f32; 3]; 4]) -> ContextResult<[f32; 4]> {
        self.shared_cell_with(probes, 2)
    }
    fn shared_cell_with(
        &self,
        probes: [[f32; 3]; 4],
        interpolator: u32,
    ) -> ContextResult<[f32; 4]> {
        let (c, first) = cell(probes[0])?;
        let corners = self.corners(c);
        let mut result = [0.; 4];
        for i in 0..4 {
            need(
                probes[i].iter().all(|v| v.is_finite()),
                "source shared-cell probe nonfinite",
            )?;
            let t = if i == 0 {
                first
            } else {
                std::array::from_fn(|k| (probes[i][k] - probes[0][k]) + first[k])
            };
            result[i] = value_in_cell(corners, t, interpolator);
        }
        Ok(result)
    }
}
fn fade(v: f32, interpolator: u32) -> f32 {
    match interpolator {
        0 => v,
        1 => (3. - (v + v)) * (v * v),
        2 => {
            let cube = (v * v) * v;
            ((6. * v - 15.) * v + 10.) * cube
        }
        _ => v,
    }
}
fn fade_deriv(v: f32, interpolator: u32) -> f32 {
    match interpolator {
        0 => 1.,
        1 => v * 6. - v * (v * 6.),
        2 => ((30. * v - 60.) * v + 30.) * (v * v),
        _ => 1.,
    }
}
fn cell(q: [f32; 3]) -> ContextResult<([i32; 3], [f32; 3])> {
    need(
        q.iter()
            .all(|v| v.is_finite() && *v >= -2147483520. && *v < 2147483520.),
        "source vector-field integer-floor domain exceeded",
    )?;
    let trunc = q.map(|v| v as i32);
    let negative: [bool; 3] = std::array::from_fn(|i| q[i] < (trunc[i] as f32));
    let c = std::array::from_fn(|i| trunc[i] - i32::from(negative[i]));
    let t = std::array::from_fn(|i| (q[i] - trunc[i] as f32) + if negative[i] { 1. } else { 0. });
    Ok((c, t))
}
fn value_in_cell(v: [[[f32; 2]; 2]; 2], t: [f32; 3], interpolator: u32) -> f32 {
    let s = t.map(|v| fade(v, interpolator));
    // Interpolate along X, then Y, then Z.
    let x00 = (v[1][0][0] - v[0][0][0]) * s[0] + v[0][0][0];
    let x10 = (v[1][1][0] - v[0][1][0]) * s[0] + v[0][1][0];
    let x01 = (v[1][0][1] - v[0][0][1]) * s[0] + v[0][0][1];
    let x11 = (v[1][1][1] - v[0][1][1]) * s[0] + v[0][1][1];
    let y0 = (x10 - x00) * s[1] + x00;
    let y1 = (x11 - x01) * s[1] + x01;
    (y1 - y0) * s[2] + y0
}
