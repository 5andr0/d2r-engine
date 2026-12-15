//! Procedural turbulence sampler (904): exact port of the reference `buildTurbulenceSampler`
//! (`binding/sampler_binder.cpp`) and `sampleTurbulenceVelocity` (`sampler/turbulence.cpp`) as run by
//! probe_b/probe with D2R_SOURCE_TURBULENCE (D2R turbulence schema, field names of the v29 schema).
//! External vector fields (`DataSource == 1`, `.pkvf`) are not ported and are refused at sample time.
use super::asset::Object;
use super::libm;

pub const GRADIENT_COUNT: usize = 256;
const MAX_OCTAVES: usize = 24;

#[derive(Clone, Debug)]
pub struct Turbulence {
    /// `DataSource == 1` (External vector field): not ported.
    pub external: bool,
    pub strength: f32,
    pub wavelength: f32,
    pub global_scale: f32,
    pub lacunarity: f32,
    pub gain: f32,
    pub gain_multiplier: f32,
    pub octaves: u32,
    pub interpolator: u32,
    pub seed: u32,
    pub time_scale: f32,
    pub time_base: f32,
    pub time_random_variation: f32,
    pub delta: f32,
    pub dnorm: f32,
    pub gradients: Vec<f32>,
    pub rigid_basis: Vec<f32>,
    pub spin_rate: Vec<f32>,
    pub flow: f32,
    pub divergence: f32,
    pub fast_fake_flow: bool,
    /// Native-parity field for procedural turbulence samplers; `None` keeps the older
    /// reconstruction below (when `D2R_TURB_NATIVE=0` or interpolator is outside 0..=2).
    pub native: Option<Box<super::turbulence_native::NativeField>>,
    /// Rotated table cached for `TimeScale == 0` (constant phase `TimeBase`).
    pub native_fixed: Option<Box<[f32; GRADIENT_COUNT]>>,
    /// Precomputed `(inv_wavelength, amplitude)` octave pairs.
    octave_pairs: [(f32, f32); MAX_OCTAVES],
    octave_count: usize,
}

/// `std::mt19937` (32-bit Mersenne Twister, default parameters).
struct Mt19937 {
    s: [u32; 624],
    i: usize,
}
impl Mt19937 {
    fn new(seed: u32) -> Self {
        let mut s = [0u32; 624];
        s[0] = seed;
        for k in 1..624 {
            s[k] = 1_812_433_253u32.wrapping_mul(s[k - 1] ^ (s[k - 1] >> 30)).wrapping_add(k as u32);
        }
        Mt19937 { s, i: 624 }
    }
    fn next(&mut self) -> u32 {
        if self.i >= 624 {
            for k in 0..624 {
                let y = (self.s[k] & 0x8000_0000) | (self.s[(k + 1) % 624] & 0x7FFF_FFFF);
                let mut v = self.s[(k + 397) % 624] ^ (y >> 1);
                if y & 1 != 0 {
                    v ^= 0x9908_B0DF;
                }
                self.s[k] = v;
            }
            self.i = 0;
        }
        let mut y = self.s[self.i];
        self.i += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9D2C_5680;
        y ^= (y << 15) & 0xEFC6_0000;
        y ^= y >> 18;
        y
    }
}

/// `generateTurbulenceBasis`
fn generate_basis(seed: u32, time_random_variation: f32, rigid: &mut [f32], spin: &mut [f32]) {
    const TAU: f32 = 6.283_185_307_179_586_4;
    const PI: f32 = 3.141_592_653_589_793_2;
    let uniform = time_random_variation < 1.0e-5;
    let mut mt = Mt19937::new(seed);
    let mut next01 = || (mt.next() >> 8) as f32 * (1.0f32 / 16_777_216.0);
    for i in 0..rigid.len() {
        rigid[i] = next01() * TAU;
        if i < spin.len() {
            spin[i] = if uniform { TAU } else { TAU + ((next01() * 2.0) - 1.0) * time_random_variation * PI };
        }
    }
}
/// `rotateTurbulenceBasis`
fn rotate_basis(rigid: &[f32], spin: &[f32], rotation: f32, out: &mut [f32]) {
    let n = rigid.len().min(spin.len()).min(out.len());
    for i in 0..n {
        out[i] = libm::sinf(rigid[i] + rotation * spin[i]);
    }
}

impl Turbulence {
    /// `buildTurbulenceSampler` (field defaults of the reference binder).
    pub fn bind(d: &Object) -> Turbulence {
        let mut t = Turbulence {
            external: d.uint("DataSource").unwrap_or(0) == 1,
            strength: d.float("Strength").unwrap_or(0.1),
            wavelength: d.float("Wavelength").unwrap_or(0.5),
            global_scale: d.float("GlobalScale").unwrap_or(1.0),
            lacunarity: d.float("Lacunarity").unwrap_or(0.5),
            gain: d.float("Gain").unwrap_or(0.5),
            gain_multiplier: d.float("GainMultiplier").unwrap_or(1.0),
            octaves: d.uint("Octaves").unwrap_or(2),
            interpolator: d.int("Interpolator").unwrap_or(1) as u32,
            seed: d.uint("InitialSeed").unwrap_or(1_114_229_502),
            time_scale: d.float("TimeScale").unwrap_or(0.0),
            time_base: d.float("TimeBase").unwrap_or(0.0),
            time_random_variation: d.float("TimeRandomVariation").unwrap_or(0.5),
            delta: 1.0e-4,
            dnorm: 5000.0,
            gradients: Vec::new(),
            rigid_basis: Vec::new(),
            spin_rate: Vec::new(),
            flow: d.float("FlowFactor").unwrap_or(1.0),
            divergence: d.float("DivergenceFactor").unwrap_or(0.0),
            fast_fake_flow: d.bool_("FastFakeFlow").unwrap_or(false),
            native: None,
            native_fixed: None,
            octave_pairs: [(0.0, 0.0); MAX_OCTAVES],
            octave_count: 0,
        };
        t.finish();
        t
    }

    /// Test constructor from field values (procedural, cubic, flow 1, divergence 0).
    #[allow(clippy::too_many_arguments)]
    pub fn from_values(
        global_scale: f32,
        strength: f32,
        wavelength: f32,
        octaves: u32,
        lacunarity: f32,
        gain: f32,
        time_scale: f32,
        time_base: f32,
        time_random_variation: f32,
    ) -> Turbulence {
        let mut t = Turbulence {
            external: false,
            strength,
            wavelength,
            global_scale,
            lacunarity,
            gain,
            gain_multiplier: 1.0,
            octaves,
            interpolator: 1,
            seed: 1_114_229_502,
            time_scale,
            time_base,
            time_random_variation,
            delta: 1.0e-4,
            dnorm: 5000.0,
            gradients: Vec::new(),
            rigid_basis: Vec::new(),
            spin_rate: Vec::new(),
            flow: 1.0,
            divergence: 0.0,
            fast_fake_flow: false,
            native: None,
            native_fixed: None,
            octave_pairs: [(0.0, 0.0); MAX_OCTAVES],
            octave_count: 0,
        };
        t.finish();
        t
    }

    /// Procedural branch supported by the native-parity kernel (all 3 interpolators x all flow modes).
    pub fn native_branch(&self) -> bool {
        !self.external && self.interpolator <= 2
    }

    fn finish(&mut self) {
        let t = self;
        if t.external {
            return;
        }
        let mut oct = [(0.0f32, 0.0f32); MAX_OCTAVES];
        let count = t.build_octaves(&mut oct);
        t.octave_pairs = oct;
        t.octave_count = count;
        if t.native_branch() && native_on() {
            let field = super::turbulence_native::NativeField::new(t.seed, t.time_random_variation);
            if t.time_scale == 0.0 {
                t.native_fixed = Some(Box::new(field.rotated(t.time_base)));
            }
            t.native = Some(Box::new(field));
        }
        let mut basis = vec![0f32; GRADIENT_COUNT];
        let mut spin = vec![0f32; GRADIENT_COUNT];
        let mut grads = vec![0f32; GRADIENT_COUNT];
        generate_basis(t.seed, t.time_random_variation, &mut basis, &mut spin);
        rotate_basis(&basis, &spin, 0.0, &mut grads);
        t.rigid_basis = basis;
        t.spin_rate = spin;
        t.gradients = grads;
    }

    /// Sampler velocity: native-parity kernel across all procedural branches (identity coordinates,
    /// phase `time * TimeScale + TimeBase`), or the older reconstruction when `D2R_TURB_NATIVE=0`.
    pub fn velocity(&self, pos_world: [f32; 3], time: f32) -> [f32; 3] {
        if let Some(native) = &self.native {
            let oct = &self.octave_pairs[..self.octave_count];
            if let Some(table) = &self.native_fixed {
                return super::turbulence_native::evaluate(
                    table,
                    oct,
                    self.interpolator,
                    self.flow,
                    self.divergence,
                    self.fast_fake_flow,
                    pos_world,
                );
            }
            let phase = time * self.time_scale + self.time_base;
            if phase == 0.0 {
                return super::turbulence_native::evaluate(
                    &native.table,
                    oct,
                    self.interpolator,
                    self.flow,
                    self.divergence,
                    self.fast_fake_flow,
                    pos_world,
                );
            }
            return with_rotated_table(self.seed, self.time_random_variation, phase, native, |table| {
                super::turbulence_native::evaluate(
                    table,
                    oct,
                    self.interpolator,
                    self.flow,
                    self.divergence,
                    self.fast_fake_flow,
                    pos_world,
                )
            });
        }
        self.velocity_old(pos_world, time)
    }

    /// Older C++ reference reconstruction of `sampleTurbulenceVelocity(t, posWorld, time)`;
    /// does not match the emulated original sampler. UNRESOLVED branches only.
    pub fn velocity_old(&self, pos_world: [f32; 3], time: f32) -> [f32; 3] {
        if self.gradients.is_empty() {
            return [0.0; 3];
        }
        let p = [pos_world[0], pos_world[2], -pos_world[1]];
        let rotation = time * self.time_scale + self.time_base;
        let mut rotated = [0f32; GRADIENT_COUNT];
        let grad: &[f32] = if rotation != 0.0 && !self.rigid_basis.is_empty() && !self.spin_rate.is_empty() {
            rotate_basis(&self.rigid_basis, &self.spin_rate, rotation, &mut rotated);
            &rotated
        } else {
            &self.gradients
        };
        let mut oct = [(0f32, 0f32); MAX_OCTAVES];
        let count = self.build_octaves(&mut oct);
        let mut dpx = [0f32; 3];
        let mut dpy = [0f32; 3];
        let mut dpz = [0f32; 3];
        const OFF0: [f32; 3] = [0.0, 0.0, 0.0];
        const OFF1: [f32; 3] = [31.416, 47.853_001, 12.793];
        const OFF2: [f32; 3] = [-233.145, -113.408, -185.31];
        for &(f, a) in &oct[..count] {
            let acc = |off: [f32; 3], dst: &mut [f32; 3]| {
                let s = [(f * p[0]) + off[0], (f * p[1]) + off[1], (f * p[2]) + off[2]];
                let g = noise_gradient(s, grad, self.interpolator, self.delta, self.dnorm);
                dst[0] += a * g[0];
                dst[1] += a * g[1];
                dst[2] += a * g[2];
            };
            acc(OFF0, &mut dpx);
            acc(OFF1, &mut dpy);
            acc(OFF2, &mut dpz);
        }
        let curl = [dpz[1] - dpy[2], dpx[2] - dpz[0], dpy[0] - dpx[1]];
        [curl[0], -curl[2], curl[1]]
    }

    /// `buildOctaves`: (invFreq, amp) pairs.
    fn build_octaves(&self, out: &mut [(f32, f32); MAX_OCTAVES]) -> usize {
        let mut wavelength = self.global_scale * self.wavelength;
        if !(wavelength > 0.0) && !(wavelength < 0.0) {
            wavelength = 1.0e-7;
        }
        let octaves = self.octaves.max(1);
        let lac = cmax(self.lacunarity, libm::powf(1.0e-7 / wavelength, 1.0 / octaves as f32));
        let g = self.gain * self.gain_multiplier;
        let mut amp = self.global_scale * self.strength;
        if lac == 1.0 || g == 0.0 {
            let mut sum = 0.0f32;
            let mut a = amp;
            for _ in 0..octaves {
                sum += a;
                a *= g;
            }
            out[0] = (1.0 / wavelength, sum);
            return 1;
        }
        let count = (octaves as usize).min(MAX_OCTAVES);
        for o in out.iter_mut().take(count) {
            *o = (1.0 / wavelength, amp);
            wavelength *= lac;
            amp *= g;
        }
        count
    }
}

/// Thread-local rotated table cache keyed by `(seed, variation_bits, phase_bits)` so
/// particles evaluated on the same tick reuse the 256-entry animated scalar table.
fn with_rotated_table<R>(
    seed: u32,
    variation: f32,
    phase: f32,
    native: &super::turbulence_native::NativeField,
    f: impl FnOnce(&[f32; GRADIENT_COUNT]) -> R,
) -> R {
    struct Entry {
        key: (u32, u32, u32),
        table: [f32; GRADIENT_COUNT],
    }
    struct Cache {
        entries: [Entry; 4],
        next: usize,
    }
    std::thread_local! {
        static CACHE: std::cell::RefCell<Cache> = std::cell::RefCell::new(Cache {
            entries: std::array::from_fn(|_| Entry {
                key: (0, u32::MAX, u32::MAX),
                table: [0.0; GRADIENT_COUNT],
            }),
            next: 0,
        });
    }
    let key = (seed, variation.to_bits(), phase.to_bits());
    CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        for entry in &cache.entries {
            if entry.key == key {
                return f(&entry.table);
            }
        }
        let slot = cache.next;
        cache.next = (slot + 1) & 3;
        cache.entries[slot].key = key;
        cache.entries[slot].table = native.rotated(phase);
        f(&cache.entries[slot].table)
    })
}

/// `std::max(a, b)` = `(a < b) ? b : a`.
#[inline]
fn cmax(a: f32, b: f32) -> f32 {
    if a < b { b } else { a }
}

const PERM: [i32; 256] = super::noise::perlin_permutation!();

#[inline]
fn fade_t(t: f32, interp: u32) -> f32 {
    match interp {
        1 => t * t * (3.0 - 2.0 * t),
        2 => ((6.0 * t - 15.0) * t + 10.0) * t * t * t,
        _ => t,
    }
}
/// `coherentNoise`
fn coherent_noise(p: [f32; 3], grad: &[f32], interp: u32) -> f32 {
    let fx = libm::floorf(p[0]);
    let fy = libm::floorf(p[1]);
    let fz = libm::floorf(p[2]);
    let (cx, cy, cz) = (libm::f2i(fx), libm::f2i(fy), libm::f2i(fz));
    let u = fade_t(p[0] - fx, interp);
    let v = fade_t(p[1] - fy, interp);
    let w = fade_t(p[2] - fz, interp);
    let corner = |xi: i32, yi: i32, zi: i32| -> f32 {
        let hx = PERM[(xi & 255) as usize];
        let hy = PERM[(hx.wrapping_add(yi) & 255) as usize];
        let h = PERM[(hy.wrapping_add(zi) & 255) as usize];
        grad[(h & 255) as usize]
    };
    let c000 = corner(cx, cy, cz);
    let c100 = corner(cx.wrapping_add(1), cy, cz);
    let c010 = corner(cx, cy.wrapping_add(1), cz);
    let c110 = corner(cx.wrapping_add(1), cy.wrapping_add(1), cz);
    let c001 = corner(cx, cy, cz.wrapping_add(1));
    let c101 = corner(cx.wrapping_add(1), cy, cz.wrapping_add(1));
    let c011 = corner(cx, cy.wrapping_add(1), cz.wrapping_add(1));
    let c111 = corner(cx.wrapping_add(1), cy.wrapping_add(1), cz.wrapping_add(1));
    let x00 = c000 + u * (c100 - c000);
    let x10 = c010 + u * (c110 - c010);
    let x01 = c001 + u * (c101 - c001);
    let x11 = c011 + u * (c111 - c011);
    let y0 = x00 + v * (x10 - x00);
    let y1 = x01 + v * (x11 - x01);
    y0 + w * (y1 - y0)
}
/// `noiseGradient`
fn noise_gradient(s: [f32; 3], grad: &[f32], interp: u32, d: f32, n: f32) -> [f32; 3] {
    [
        (coherent_noise([s[0] + d, s[1], s[2]], grad, interp) - coherent_noise([s[0] - d, s[1], s[2]], grad, interp)) * n,
        (coherent_noise([s[0], s[1] + d, s[2]], grad, interp) - coherent_noise([s[0], s[1] - d, s[2]], grad, interp)) * n,
        (coherent_noise([s[0], s[1], s[2] + d], grad, interp) - coherent_noise([s[0], s[1], s[2] - d], grad, interp)) * n,
    ]
}

#[cfg(test)]
mod tests {
    use super::Mt19937;
    #[test]
    fn mt19937_reference_vector() {
        // C++11 [rand.predef]: the 10000th consecutive invocation of a default-constructed mt19937
        // (seed 5489) produces 4123659995.
        let mut m = Mt19937::new(5489);
        let mut v = 0;
        for _ in 0..10000 {
            v = m.next();
        }
        assert_eq!(v, 4_123_659_995);
    }
}

/// The native-parity branch is ON unless `D2R_TURB_NATIVE=0`, which keeps every procedural
/// sampler on the former reconstruction. Read once per process, so the prepared-cache tag
/// (`packaging::pack_rev_tag`) and every bind agree.
pub fn native_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| native_from(std::env::var(NATIVE_ENV).ok().as_deref()))
}
/// The switch of [`native_on`].
pub const NATIVE_ENV: &str = "D2R_TURB_NATIVE";
/// The decision of [`native_on`] for a `D2R_TURB_NATIVE` value (`None` = unset).
pub fn native_from(value: Option<&str>) -> bool {
    value.map_or(true, |v| v.trim() != "0")
}
