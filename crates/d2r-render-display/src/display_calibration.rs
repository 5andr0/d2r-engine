//! perf OP4: the original Brightness (SDR "GammaHD") and Color Blind display controls.
//!
//! The original applies both while it generates the display LUT: the CPU writes them into the
//! 1280 B constant block (CB10) of `cs_lut_combine_c` (LUT_COMBINE1) before the dispatch, and the
//! tonemap samples the generated 65-cube (STATIC, cleanup OP4, `wiki/Technical/Options quality
//! tiers.md` section "OP4"). The viewer already runs that
//! program every frame with the fresh-default block ([`crate::display::lut_constants`]); this module
//! produces the same block for other setting values and writes it when a value changes. Nothing
//! else changes: same program, dispatch, grading volume, targets, bloom and tonemap.
//!
//! Settings (descriptor ranges and defaults, STATIC; the root host's Settings.json holds the defaults:
//! "GammaHD": 2400, "Color Blind Mode": 0, "Color Blind Strength": 100):
//! - GammaHD 1600..3200, default 2400, slider step 100 (SOURCE `gammacalibrationpanelhd.json`
//!   `"increment": 100`). Change callback: `g = f32(v) / 1000.0f` (int -> float convert, float divide).
//! - Color Blind Mode 0..3 (Normal / Protan / Deutan / Tritan), default 0, stored as a byte.
//! - Color Blind Strength 0..100, default 100. Change callback: `f32(v) / 100.0f`.
//!
//! Rows written (CB10 row r = words 4r..4r+3), as the original upload writes them:
//! - [35..38] = the simulation matrix of the mode, rows = the four 16 B constant columns transposed
//!   (row 35+k = (a_k, b_k, c_k, d_k)); exact f32 bits ([`SIMULATION`]).
//! - [39..42] = the second matrix set of the mode, built the same way ([`COMPOSE_SIMULATION`]).
//! - [43..46] = the identity.
//! - [47].x = mode as a 32-bit integer (byte zero-extended); [47].y = strength.
//! - [49].w = SDR slope `(1.055 * pow(0.0031308, 1 / g) - 0.055) / 0.0031308` in doubles, stored as f32.
//! - [52].z = g.
//!
//! Readers (STATIC, a scan of all 10,847 programs of the 162 original shader packages for CB10
//! reads):
//! - `cs_lut_combine_c` permutation 1 (the viewer's LUT program) reads rows 34..37, 47, 49..52, 66
//!   and 67 ([`LUT_COMBINE1_ROWS`]). It never reads rows 38..46, so writing them does not change the
//!   generated LUT.
//! - Rows 39..41 have one reader: `ps_compose_p`, all six permutations ([`COMPOSE_ROWS`]). It
//!   composes an alpha layer (t11) and in some permutations a horizontally ranged layer (t12) over
//!   t10. It corrects only those layers with the second set, using its own LMS basis and inverse,
//!   and then scales them by paper white / 160 when HDR is on. The scene layer t10 gets no correction
//!   there because the LUT already corrected it. Layer roles (STATIC): t10 = the final scene target,
//!   t11 = the UI target, t12 = the classic-graphics frame. The viewer hosts mode 0 (the UI layer) in
//!   [`crate::display_compose`] while Color Blind is active.
//! - Rows 38, 42 and 43..46 are read by no original program.
//! - One `ps_ui_p` permutation repeats the LUT colour path in a pixel shader, reading rows 35..37
//!   (first set), 47, 49..52, 66 and 67. Its host pass is unknown and the viewer does not host it.
//!
//! HDR rows ([`HdrOutput`], [`write_hdr_rows`]) are established statically but are not live: the viewer
//! presents SDR only, so [51].w stays 0 and the SDR words stay as [`crate::display::lut_constants`]
//! has them. The swap-chain negotiation, the start values and the output encoding that make them live
//! are in [`crate::display_hdr`] (gated).
//!
//! Neutral values (2400, 0, 100) give [`crate::display::lut_constants`] on every word permutation 1
//! reads; the block differs only in rows 38..46, which no viewer program reads (test below). A run
//! without stored values therefore renders as before.
//!
//! Found and kept (not corrected): the linear-segment threshold stays 0.0031308 for every g, so the
//! slope is negative below g = 1.952 (GammaHD 1600..1900 on the slider's steps).

use std::sync::atomic::{AtomicU32, Ordering};

pub const GAMMA_HD_MIN: i32 = 1600;
pub const GAMMA_HD_MAX: i32 = 3200;
pub const GAMMA_HD_DEFAULT: i32 = 2400;
/// SOURCE `gammacalibrationpanelhd.json` slider `"increment": 100`.
pub const GAMMA_HD_STEP: i32 = 100;
pub const MODE_MAX: u8 = 3;
pub const STRENGTH_MAX: i32 = 100;
pub const STRENGTH_DEFAULT: i32 = 100;

/// Start values (env, the store exports stored values under these names; never written by the viewer).
pub const ENV_GAMMA_HD: &str = "D2R_GAMMA_HD";
pub const ENV_COLOR_BLIND_MODE: &str = "D2R_COLOR_BLIND_MODE";
pub const ENV_COLOR_BLIND_STRENGTH: &str = "D2R_COLOR_BLIND_STRENGTH";

/// One set of Brightness / Color Blind setting values as the client stores them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Calibration {
    /// GammaHD 1600..3200.
    pub gamma_hd: i32,
    /// Color Blind Mode 0..3.
    pub mode: u8,
    /// Color Blind Strength 0..100.
    pub strength: i32,
}

impl Default for Calibration {
    fn default() -> Self {
        Self { gamma_hd: GAMMA_HD_DEFAULT, mode: 0, strength: STRENGTH_DEFAULT }
    }
}

impl Calibration {
    /// Values clamped to the descriptors' ranges (the client's validators clamp).
    pub fn clamped(self) -> Self {
        Self {
            gamma_hd: self.gamma_hd.clamp(GAMMA_HD_MIN, GAMMA_HD_MAX),
            mode: self.mode.min(MODE_MAX),
            strength: self.strength.clamp(0, STRENGTH_MAX),
        }
    }
    pub fn is_neutral(self) -> bool {
        self.clamped() == Self::default()
    }
}

/// Display gamma of a GammaHD value: `f32(clamped) / 1000.0f` (the change callback's convert + divide).
pub fn gamma(gamma_hd: i32) -> f32 {
    gamma_hd.clamp(GAMMA_HD_MIN, GAMMA_HD_MAX) as f32 / 1000f32
}

/// CB10[49].w: the SDR linear-segment slope at gamma `g` (the upload's double expression, then f32).
/// Non-finite or non-positive inputs fall back to the default display gamma (`2.4`).
pub fn sdr_slope(g: f32) -> f32 {
    let g = if g.is_finite() && g > 0.0 { g as f64 } else { gamma(GAMMA_HD_DEFAULT) as f64 };
    ((1.055f64 * 0.0031308f64.powf(1.0 / g) - 0.055) / 0.0031308) as f32
}

/// CB10[47].y: `f32(clamped) / 100.0f`.
pub fn strength(v: i32) -> f32 {
    v.clamp(0, STRENGTH_MAX) as f32 / 100f32
}

/// The four 16 B constant columns (a, b, c, d) of each mode's simulation matrix, as f32 bits
/// (STATIC). The mode switch takes 1 / 2 / 3,
/// every other value the identity.
pub const SIMULATION: [[[u32; 4]; 4]; 4] = [
    // 0 Normal: identity
    [[0x3f80_0000, 0, 0, 0], [0, 0x3f80_0000, 0, 0], [0, 0, 0x3f80_0000, 0], [0, 0, 0, 0x3f80_0000]],
    // 1 Protan: a = (0, 1.06208, -0.062082, 0)
    [[0, 0x3f87_f23d, 0xbd7e_49b2, 0], [0, 0x3f80_0000, 0, 0], [0, 0, 0x3f80_0000, 0], [0, 0, 0, 0x3f80_0000]],
    // 2 Deutan: b = (0.941552, 0, 0.058434, 0)
    [[0x3f80_0000, 0, 0, 0], [0x3f71_098d, 0, 0x3d6f_587d, 0], [0, 0, 0x3f80_0000, 0], [0, 0, 0, 0x3f80_0000]],
    // 3 Tritan: c = (-16.1077, 17.1076, 0, 0)
    [[0x3f80_0000, 0, 0, 0], [0, 0x3f80_0000, 0, 0], [0xc180_dc92, 0x4188_dc5d, 0, 0], [0, 0, 0, 0x3f80_0000]],
];

/// The second matrix set (CB10 rows 39..42), built like [`SIMULATION`] by the upload's second mode
/// switch. Each mode swaps the same column as the first set, with other values: Protan a, Deutan b,
/// Tritan c. Column d is (0, 0, 0, 1) in every mode. Exact f32 bits (STATIC). Read
/// only by `ps_compose_p` (see the module docs).
pub const COMPOSE_SIMULATION: [[[u32; 4]; 4]; 4] = [
    // 0 Normal: identity
    [[0x3f80_0000, 0, 0, 0], [0, 0x3f80_0000, 0, 0], [0, 0, 0x3f80_0000, 0], [0, 0, 0, 0x3f80_0000]],
    // 1 Protan: a = (0, 1.05115, -0.051158, 0)
    [[0, 0x3f86_8c15, 0xbd51_8b0d, 0], [0, 0x3f80_0000, 0, 0], [0, 0, 0x3f80_0000, 0], [0, 0, 0, 0x3f80_0000]],
    // 2 Deutan: b = (0.951337, 0, 0.048668, 0)
    [[0x3f80_0000, 0, 0, 0], [0x3f73_8ad2, 0, 0x3d47_5819, 0], [0, 0, 0x3f80_0000, 0], [0, 0, 0, 0x3f80_0000]],
    // 3 Tritan: c = (-19.5473, 20.5472, 0, 0)
    [[0x3f80_0000, 0, 0, 0], [0, 0x3f80_0000, 0, 0], [0xc19c_60df, 0x41a4_60aa, 0, 0], [0, 0, 0, 0x3f80_0000]],
];

/// CB10 rows `cs_lut_combine_c` permutation 1 reads (STATIC).
pub const LUT_COMBINE1_ROWS: [usize; 11] = [34, 35, 36, 37, 47, 49, 50, 51, 52, 66, 67];
/// CB10 rows every `ps_compose_p` permutation reads (STATIC; declared CB10[52]).
pub const COMPOSE_ROWS: [usize; 6] = [39, 40, 41, 47, 50, 51];

fn transposed(set: &[[[u32; 4]; 4]; 4], mode: u8) -> [[f32; 4]; 4] {
    let cols = &set[if mode <= MODE_MAX { mode as usize } else { 0 }];
    std::array::from_fn(|k| std::array::from_fn(|c| f32::from_bits(cols[c][k])))
}

/// CB10 rows 35..38 of a mode: row 35+k = (a_k, b_k, c_k, d_k) (the upload transposes the columns).
pub fn simulation_rows(mode: u8) -> [[f32; 4]; 4] {
    transposed(&SIMULATION, mode)
}

/// CB10 rows 39..42 of a mode (the second set, transposed the same way).
pub fn compose_rows(mode: u8) -> [[f32; 4]; 4] {
    transposed(&COMPOSE_SIMULATION, mode)
}

/// Writes the calibration rows into a 1280 B LUT_COMBINE1 block (320 f32 words).
pub fn write_rows(words: &mut [f32; 320], c: Calibration) {
    let c = c.clamped();
    let identity = transposed(&SIMULATION, 0);
    for (first, rows) in [(35, simulation_rows(c.mode)), (39, compose_rows(c.mode)), (43, identity)] {
        for (k, row) in rows.iter().enumerate() {
            words[(first + k) * 4..(first + k + 1) * 4].copy_from_slice(row);
        }
    }
    words[47 * 4] = f32::from_bits(c.mode as u32);
    words[47 * 4 + 1] = strength(c.strength);
    let g = gamma(c.gamma_hd);
    words[49 * 4 + 3] = sdr_slope(g);
    words[52 * 4 + 2] = g;
}

// ------------------------------------------------------------ HDR (not live) -----

pub const PAPER_WHITE_MIN: i32 = 80;
pub const PAPER_WHITE_MAX: i32 = 1000;
pub const PAPER_WHITE_DEFAULT: i32 = 200;
pub const MAX_LUMINANCE_MIN: i32 = 400;
pub const MAX_LUMINANCE_MAX: i32 = 10000;
pub const MAX_LUMINANCE_DEFAULT: i32 = 600;
pub const HDR_CONTRAST_MIN: i32 = 1;
pub const HDR_CONTRAST_MAX: i32 = 1000;
pub const HDR_CONTRAST_DEFAULT: i32 = 200;
/// Base CB10[67].x and .y: the renderer field the upload copies into row 67 is written only with the
/// constant (0.0001, 0.0001, 0.77, 0.9), by the renderer constructor and its init (STATIC, a scan of
/// every literal displacement into that renderer block; no write through a pointer found). This equals
/// row 67 of [`crate::display::lut_constants`].
pub const CURVE_XY_BITS: u32 = 0x38d1_b717;

/// HDR calibration and output state the upload reads when HDR is active (STATIC):
/// - The settings callbacks store the integer as a float with no divide: PaperWhiteNits ->
///   [50].w, MaxLuminance -> [52].x (in SDR the upload writes the constant 250 there instead),
///   HDRContrast -> the [67].x / .y multiplier.
/// - The renderer turns HDR on at start only when the display query reports HDR support and the
///   swap-chain colour-space byte is 2 or 4. It then takes [52].y from the display's minimum
///   luminance, the MaxLuminance start value from its maximum luminance, and paper white 200.
/// - [34].w = the Anti Aliasing setting (0 Off, 1 FXAA, 2 SMAA1x, 3 SMAAT2x), or 0 while an upscaler
///   is active. In the HDR branch permutation 1 PQ-encodes (x / 125, then ST.2084) only when
///   [34].w == 1; any other value leaves the output linear scRGB (1.0 = 80 nits), which the FP16 scRGB
///   swap chain takes unchanged; `ps_fxaa_p` decodes the PQ form back to it at its end. There is no
///   separate encode pass (STATIC; [`crate::display_hdr`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HdrOutput {
    pub paper_white: i32,
    pub max_luminance: i32,
    pub contrast: i32,
    /// The display's minimum luminance from the display query ([52].y).
    pub display_min_luminance: f32,
    pub anti_aliasing: u8,
    pub upscaler: bool,
}

/// Writes the HDR rows of an HDR-active upload: [34].w, [50].w, [51].w = 1 (an integer, the byte
/// zero-extended), [52].x, [52].y and [67].xy. Not called by the live path: the viewer has no HDR
/// swap chain, so it never sets [51].w, and the SDR branch ignores these words.
pub fn write_hdr_rows(words: &mut [f32; 320], h: HdrOutput) {
    words[34 * 4 + 3] = f32::from_bits(if h.upscaler { 0 } else { h.anti_aliasing as u32 });
    words[50 * 4 + 3] = h.paper_white.clamp(PAPER_WHITE_MIN, PAPER_WHITE_MAX) as f32;
    words[51 * 4 + 3] = f32::from_bits(1);
    words[52 * 4] = h.max_luminance.clamp(MAX_LUMINANCE_MIN, MAX_LUMINANCE_MAX) as f32;
    words[52 * 4 + 1] = if h.display_min_luminance.is_finite() { h.display_min_luminance.max(0.0) } else { 0.0 };
    let contrast = h.contrast.clamp(HDR_CONTRAST_MIN, HDR_CONTRAST_MAX) as f32;
    words[67 * 4] = f32::from_bits(CURVE_XY_BITS) * contrast;
    words[67 * 4 + 1] = f32::from_bits(CURVE_XY_BITS) * contrast;
}

/// The 1280 B LUT_COMBINE1 constant block for a calibration: [`crate::display::lut_constants`] with the
/// calibration rows written (SDR).
pub fn lut_constants(c: Calibration) -> crate::Result<Vec<u8>> {
    lut_constants_with(c, None)
}

/// [`lut_constants`] with the HDR rows of an HDR-active output written as well.
pub fn lut_constants_with(c: Calibration, hdr: Option<HdrOutput>) -> crate::Result<Vec<u8>> {
    let base = crate::display::lut_constants()?;
    crate::need(base.len() == 1280, "LUT_COMBINE1 constant block is 1280 B")?;
    let mut words = [0f32; 320];
    for (w, b) in words.iter_mut().zip(base.chunks_exact(4)) {
        *w = f32::from_le_bytes(b.try_into().unwrap());
    }
    write_rows(&mut words, c);
    if let Some(h) = hdr {
        write_hdr_rows(&mut words, h);
    }
    Ok(words.into_iter().flat_map(f32::to_le_bytes).collect())
}

// ------------------------------------------------------------ live state -----

/// Packed live value: gamma_hd (bits 0..15) | mode (16..23) | strength (24..31); u32::MAX = not read yet.
static LIVE: AtomicU32 = AtomicU32::new(u32::MAX);

fn pack(c: Calibration) -> u32 {
    let c = c.clamped();
    c.gamma_hd as u32 | (c.mode as u32) << 16 | (c.strength as u32) << 24
}
fn unpack(v: u32) -> Calibration {
    Calibration { gamma_hd: (v & 0xffff) as i32, mode: (v >> 16 & 0xff) as u8, strength: (v >> 24) as i32 }
}

/// Start values from the env (`D2R_GAMMA_HD` 1600..3200, `D2R_COLOR_BLIND_MODE` 0..3,
/// `D2R_COLOR_BLIND_STRENGTH` 0..100; clamped; unset or unparsable = the default).
pub fn from_env(env: impl Fn(&str) -> Option<String>) -> Calibration {
    let int = |k: &str| env(k).and_then(|v| v.trim().parse::<i64>().ok());
    let d = Calibration::default();
    Calibration {
        gamma_hd: int(ENV_GAMMA_HD).map_or(d.gamma_hd, |v| v.clamp(GAMMA_HD_MIN as i64, GAMMA_HD_MAX as i64) as i32),
        mode: int(ENV_COLOR_BLIND_MODE).map_or(d.mode, |v| v.clamp(0, MODE_MAX as i64) as u8),
        strength: int(ENV_COLOR_BLIND_STRENGTH).map_or(d.strength, |v| v.clamp(0, STRENGTH_MAX as i64) as i32),
    }
}

/// The live calibration (first read: the env start values).
pub fn current() -> Calibration {
    let v = LIVE.load(Ordering::Relaxed);
    if v != u32::MAX {
        return unpack(v);
    }
    let start = pack(from_env(|k| std::env::var(k).ok()));
    let _ = LIVE.compare_exchange(u32::MAX, start, Ordering::Relaxed, Ordering::Relaxed);
    unpack(LIVE.load(Ordering::Relaxed))
}

/// The Options rows: every display rewrites its LUT_COMBINE1 block before its next frame.
pub fn set(c: Calibration) {
    LIVE.store(pack(c), Ordering::Relaxed);
}
pub fn set_gamma_hd(v: i32) {
    set(Calibration { gamma_hd: v, ..current() });
}
pub fn set_mode(v: u8) {
    set(Calibration { mode: v, ..current() });
}
pub fn set_strength(v: i32) {
    set(Calibration { strength: v, ..current() });
}

/// One display's LUT_COMBINE1 constant buffer and the calibration it holds.
pub struct CalibrationSync {
    buffer: wgpu::Buffer,
    written: Calibration,
    /// The chain presents linear scRGB: the block also carries the HDR rows of the live request
    /// (`display_hdr::chain_hdr`). False = SDR block, as before.
    linear: bool,
    written_hdr: Option<HdrOutput>,
    /// The chain's AA setting, written to [34].w of the HDR rows (`display_hdr::chain_hdr`).
    aa_setting: u32,
}

impl CalibrationSync {
    /// Takes the display's LUT constant buffer (created from [`crate::display::lut_constants`], COPY_DST)
    /// and writes the live calibration's block into it once. Even the neutral block is written, so that
    /// rows 38..46 hold the original upload values. That changes no word permutation 1 reads.
    pub fn new(queue: &wgpu::Queue, buffer: &wgpu::Buffer) -> crate::Result<Self> {
        Self::new_hdr(queue, buffer, false, 0)
    }
    /// [`Self::new`] for a chain that presents linear scRGB when `linear` (HDR rows from the live
    /// request, [34].w = the chain's `aa_setting`).
    pub fn new_hdr(queue: &wgpu::Queue, buffer: &wgpu::Buffer, linear: bool, aa_setting: u32) -> crate::Result<Self> {
        crate::need(buffer.size() == 1280 && buffer.usage().contains(wgpu::BufferUsages::COPY_DST), "LUT_COMBINE1 constant buffer: 1280 B, COPY_DST")?;
        let now = current().clamped();
        let hdr = Self::hdr_now(linear, aa_setting);
        queue.write_buffer(buffer, 0, &lut_constants_with(now, hdr)?);
        Ok(Self { buffer: buffer.clone(), written: now, linear, written_hdr: hdr, aa_setting })
    }
    fn hdr_now(linear: bool, aa_setting: u32) -> Option<HdrOutput> {
        use crate::display_hdr::{chain_hdr, Presentation};
        if linear { chain_hdr(Presentation::LinearScRgb, aa_setting) } else { None }
    }
    /// Writes the block again when the live calibration (or, for a linear chain, the live HDR state)
    /// changed. The LUT is generated every frame, so the next dispatch uses it. Returns (old, new)
    /// calibration when it wrote.
    pub fn sync(&mut self, queue: &wgpu::Queue) -> crate::Result<Option<(Calibration, Calibration)>> {
        let now = current().clamped();
        let hdr = Self::hdr_now(self.linear, self.aa_setting);
        if now == self.written && hdr == self.written_hdr {
            return Ok(None);
        }
        queue.write_buffer(&self.buffer, 0, &lut_constants_with(now, hdr)?);
        self.written_hdr = hdr;
        Ok(Some((std::mem::replace(&mut self.written, now), now)))
    }
    /// Whether the block carries HDR rows (a linear chain with a live request).
    pub fn hdr_rows(&self) -> Option<HdrOutput> {
        self.written_hdr
    }
    pub fn written(&self) -> Calibration {
        self.written
    }
}

/// One log line for a change.
pub fn describe(c: Calibration) -> String {
    let c = c.clamped();
    let g = gamma(c.gamma_hd);
    let mode = ["Normal", "Protan", "Deutan", "Tritan"][c.mode as usize];
    format!("GammaHD {} (g {g}, CB10[49].w {}), Color Blind {mode} strength {}", c.gamma_hd, sdr_slope(g), c.strength)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(b: &[u8]) -> Vec<f32> {
        b.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect()
    }

    fn row_of(word: usize) -> usize {
        word / 4
    }

    #[test]
    fn neutral_calibration_equals_the_fresh_default_block_on_every_word_the_program_reads() {
        let w = words(&lut_constants(Calibration::default()).unwrap());
        let base = words(&crate::display::lut_constants().unwrap());
        for i in 0..320 {
            if (38..=46).contains(&row_of(i)) {
                continue;
            }
            assert_eq!(w[i].to_bits(), base[i].to_bits(), "word {i}");
        }
        assert!(LUT_COMBINE1_ROWS.iter().all(|r| !(38..=46).contains(r)), "rows 38..46 are not read by permutation 1");
        // rows 38..46 as the original upload writes them for mode 0: (0,0,0,1), identity, identity
        assert_eq!(&w[152..156], &[0., 0., 0., 1.]);
        for first in [39, 43] {
            for k in 0..4 {
                let row: Vec<f32> = (0..4).map(|c| if c == k { 1. } else { 0. }).collect();
                assert_eq!(&w[(first + k) * 4..(first + k + 1) * 4], &row[..], "row {}", first + k);
            }
        }
        assert!(Calibration::default().is_neutral());
        // out-of-range neutral spellings clamp to other values, so only the defaults are neutral
        assert!(!Calibration { gamma_hd: 1000, ..Default::default() }.is_neutral());
    }

    #[test]
    fn slope_follows_the_upload_expression_and_is_srgb_at_2400() {
        assert_eq!(sdr_slope(gamma(2400)).to_bits(), 0x414e_b84b, "pinned knee of display::lut_constants");
        for (v, want) in [(1600, -8.397f32), (2000, 1.288), (2200, 6.938), (2400, 12.920), (2800, 25.405), (3200, 38.022)] {
            let s = sdr_slope(gamma(v));
            assert!((s - want).abs() < 2e-3, "GammaHD {v}: {s} vs {want}");
        }
        // the original keeps the 0.0031308 threshold for every g: negative slope below g = 1.952 (kept), so on the
        // slider's 100 steps GammaHD 1600..1900 have a negative linear segment and 2000 is the first positive one
        assert!(sdr_slope(gamma(1900)) < 0. && sdr_slope(gamma(2000)) > 0.);
        assert_eq!(gamma(2400), 2.4f32);
    }

    #[test]
    fn rows_land_where_the_program_reads_them() {
        let c = Calibration { gamma_hd: 2800, mode: 1, strength: 40 };
        let w = words(&lut_constants(c).unwrap());
        let base = words(&crate::display::lut_constants().unwrap());
        assert_eq!(&w[140..144], &[0., 0., 0., 0.], "Protan row 35: L' takes nothing from L");
        assert_eq!(w[144].to_bits(), 0x3f87_f23d);
        assert_eq!(&w[145..148], &[1., 0., 0.]);
        assert_eq!(w[148].to_bits(), 0xbd7e_49b2);
        assert_eq!(&w[149..152], &[0., 1., 0.]);
        assert_eq!(w[188].to_bits(), 1, "[47].x = mode as an integer");
        assert_eq!(w[189], 0.4f32);
        assert_eq!(w[199], sdr_slope(2.8));
        assert_eq!(w[210], 2.8f32);
        // second set, Protan: row 39 = (a0, b0, c0, d0) = 0, row 40 = (1.05115, 1, 0, 0), row 41 = (-0.051158, 0, 1, 0)
        assert_eq!(&w[156..160], &[0., 0., 0., 0.]);
        assert_eq!(w[160].to_bits(), 0x3f86_8c15);
        assert_eq!(&w[161..164], &[1., 0., 0.]);
        assert_eq!(w[164].to_bits(), 0xbd51_8b0d);
        assert_eq!(&w[165..168], &[0., 1., 0.]);
        assert_eq!(&w[168..172], &[0., 0., 0., 1.], "row 42 = column d's w");
        let touched: Vec<usize> = (140..188).chain([188, 189, 199, 210]).collect();
        for i in (0..320).filter(|i| !touched.contains(i)) {
            assert_eq!(w[i].to_bits(), base[i].to_bits(), "word {i} unchanged (SDR rows, curve)");
        }
    }

    #[test]
    fn compose_rows_are_the_second_set_transposed() {
        let deutan = compose_rows(2);
        assert_eq!(deutan[0], [1., f32::from_bits(0x3f73_8ad2), 0., 0.]);
        assert!((deutan[2][1] - 0.048668).abs() < 1e-6);
        let tritan = compose_rows(3);
        assert!((tritan[0][2] + 19.5473).abs() < 1e-4 && (tritan[1][2] - 20.547199).abs() < 1e-4);
        assert_eq!(compose_rows(9), compose_rows(0), "other values = the identity (the switch default)");
        for m in 0..=MODE_MAX {
            assert_eq!(compose_rows(m)[3], [0., 0., 0., 1.], "column d = (0,0,0,1) in every mode");
            assert_eq!(simulation_rows(m)[3], [0., 0., 0., 1.]);
        }
        assert!(COMPOSE_ROWS.iter().all(|r| !LUT_COMBINE1_ROWS[1..4].contains(r)), "compose reads the second set, not 35..37");
    }

    #[test]
    fn compose_daltonize_on_cpu_is_identity_for_normal() {
        // CPU replay of ps_compose_p's steps on its layer colour, with its own basis and inverse
        fn apply(rgb: [f32; 3], c: Calibration) -> [f32; 3] {
            let rows = compose_rows(c.mode);
            let lms_of = [[0.3139, 0.6396, 0.0465], [0.1553, 0.7579, 0.0867], [0.0177, 0.1094, 0.8727f32]];
            let rgb_of = [[5.4736, -4.6437, 0.1697], [-1.125, 2.2931, -0.1679], [0.03, -0.1933, 1.1635f32]];
            let lms: [f32; 3] = std::array::from_fn(|i| (0..3).map(|j| lms_of[i][j] * rgb[j]).sum());
            let sim: [f32; 3] = std::array::from_fn(|i| rows[0][i] * lms[0] + rows[1][i] * lms[1] + rows[2][i] * lms[2]);
            let back: [f32; 3] = std::array::from_fn(|i| (0..3).map(|j| rgb_of[i][j] * sim[j]).sum());
            let e = [rgb[0] - back[0], rgb[1] - back[1], rgb[2] - back[2]];
            let e2 = [0., e[1] + 0.7 * e[0], e[2] + 0.7 * e[0]];
            let s = strength(c.strength);
            std::array::from_fn(|i| rgb[i] + s * e2[i])
        }
        let px = [0.8, 0.2, 0.1];
        let normal = apply(px, Calibration::default());
        for i in 0..3 {
            assert!((normal[i] - px[i]).abs() < 1e-3, "Normal ~ identity: {normal:?}");
        }
        let protan = apply(px, Calibration { mode: 1, ..Default::default() });
        assert!((protan[0] - px[0]).abs() < 1e-6 && (protan[1] - 0.446).abs() < 2e-3, "{protan:?}");
    }

    #[test]
    fn hdr_rows_follow_the_upload_and_sdr_leaves_them_alone() {
        let c = Calibration::default();
        let sdr = words(&lut_constants(c).unwrap());
        assert_eq!(words(&lut_constants_with(c, None).unwrap()), sdr);
        assert_eq!(sdr[207].to_bits(), 0, "[51].w = 0: SDR branch");
        assert_eq!(sdr[208], 250., "[52].x = the SDR constant 250");
        assert_eq!(sdr[268].to_bits(), CURVE_XY_BITS, "[67].x base = the renderer's constant");
        assert_eq!(sdr[269].to_bits(), CURVE_XY_BITS);
        let h = HdrOutput { paper_white: 184, max_luminance: 2127, contrast: 111, display_min_luminance: 0.05, anti_aliasing: 1, upscaler: false };
        let w = words(&lut_constants_with(c, Some(h)).unwrap());
        assert_eq!(w[139].to_bits(), 1, "[34].w = AA FXAA: PQ encode");
        assert_eq!(w[203], 184.);
        assert_eq!(w[207].to_bits(), 1, "[51].w = HDR byte as an integer");
        assert_eq!(w[208], 2127.);
        assert_eq!(w[209], 0.05);
        assert_eq!(w[268], f32::from_bits(CURVE_XY_BITS) * 111.);
        assert_eq!(w[269], w[268]);
        assert_eq!(&w[270..272], &sdr[270..272], "[67].zw are not multiplied");
        assert_eq!((w[199], w[210]), (sdr[199], sdr[210]), "SDR slope and gamma stay");
        let up = words(&lut_constants_with(c, Some(HdrOutput { upscaler: true, ..h })).unwrap());
        assert_eq!(up[139].to_bits(), 0, "an active upscaler writes 0");
        let clamped = words(&lut_constants_with(c, Some(HdrOutput { paper_white: 5, max_luminance: 99999, contrast: 0, ..h })).unwrap());
        assert_eq!((clamped[203], clamped[208]), (80., 10000.));
        assert_eq!(clamped[268], f32::from_bits(CURVE_XY_BITS));
    }

    #[test]
    fn simulation_rows_are_the_transposed_columns() {
        let deutan = simulation_rows(2);
        assert_eq!(deutan[0], [1., f32::from_bits(0x3f71_098d), 0., 0.], "row 35 = (a0, b0, c0, d0)");
        assert!((deutan[0][1] - 0.941552).abs() < 1e-6);
        assert!((deutan[2][1] - 0.058434).abs() < 1e-6);
        assert_eq!(deutan[1], [0., 0., 0., 0.]);
        let tritan = simulation_rows(3);
        assert!((tritan[0][2] + 16.1077).abs() < 1e-4 && (tritan[1][2] - 17.107599).abs() < 1e-4);
        assert_eq!(tritan[2], [0., 0., 0., 0.]);
        assert_eq!(simulation_rows(7), simulation_rows(0), "other values = the identity (the switch default)");
    }

    #[test]
    fn daltonize_on_cpu_is_identity_for_normal_and_any_strength_zero() {
        // CPU replay of the program's colour-vision steps (wiki OP4 steps 1..5) with the uploaded rows
        fn apply(rgb: [f32; 3], c: Calibration) -> [f32; 3] {
            let rows = simulation_rows(c.mode);
            let lms_of = [[0.412109, 0.523926, 0.063965], [0.166748, 0.720459, 0.112793], [0.024170, 0.075439, 0.900391f32]];
            let rgb_of = [[3.436610, -2.506450, 0.069845], [-0.791330, 1.983600, -0.192271], [-0.025950, -0.098914, 1.124860f32]];
            let lms: [f32; 3] = std::array::from_fn(|i| (0..3).map(|j| lms_of[i][j] * rgb[j]).sum());
            let sim: [f32; 3] = std::array::from_fn(|i| rows[0][i] * lms[0] + rows[1][i] * lms[1] + rows[2][i] * lms[2]);
            let back: [f32; 3] = std::array::from_fn(|i| (0..3).map(|j| rgb_of[i][j] * sim[j]).sum());
            let e = [rgb[0] - back[0], rgb[1] - back[1], rgb[2] - back[2]];
            let e2 = [0., e[1] + 0.7 * e[0], e[2] + 0.7 * e[0]];
            let s = strength(c.strength);
            std::array::from_fn(|i| rgb[i] + s * e2[i])
        }
        let px = [0.8, 0.2, 0.1];
        let normal = apply(px, Calibration::default());
        for i in 0..3 {
            assert!((normal[i] - px[i]).abs() < 2e-3, "Normal ~ identity (rounded LMS matrices): {normal:?}");
        }
        assert_eq!(apply(px, Calibration { mode: 2, strength: 0, ..Default::default() }), px);
        let protan = apply(px, Calibration { mode: 1, ..Default::default() });
        assert!((protan[0] - px[0]).abs() < 1e-6 && protan[1] != px[1], "the red error moves into green/blue");
    }

    #[test]
    fn env_start_values_clamp_and_pack_round_trips() {
        let env = |k: &str| match k {
            ENV_GAMMA_HD => Some("9000".to_string()),
            ENV_COLOR_BLIND_MODE => Some(" 2 ".to_string()),
            ENV_COLOR_BLIND_STRENGTH => Some("x".to_string()),
            _ => None,
        };
        let c = from_env(env);
        assert_eq!(c, Calibration { gamma_hd: 3200, mode: 2, strength: 100 });
        assert_eq!(from_env(|_| None), Calibration::default());
        for c in [c, Calibration::default(), Calibration { gamma_hd: 1600, mode: 3, strength: 0 }] {
            assert_eq!(unpack(pack(c)), c);
        }
    }

    #[test]
    fn gamma_strength_slope_and_hdr_min_luminance_clamp_cleanly() {
        assert_eq!(gamma(0), 1.6);
        assert_eq!(gamma(-500), 1.6);
        assert_eq!(gamma(9999), 3.2);
        assert_eq!(strength(-10), 0.0);
        assert_eq!(strength(250), 1.0);
        assert_eq!(sdr_slope(0.0).to_bits(), sdr_slope(gamma(GAMMA_HD_DEFAULT)).to_bits());
        assert_eq!(sdr_slope(-2.0).to_bits(), sdr_slope(gamma(GAMMA_HD_DEFAULT)).to_bits());
        assert_eq!(sdr_slope(f32::NAN).to_bits(), sdr_slope(gamma(GAMMA_HD_DEFAULT)).to_bits());
        assert_eq!(sdr_slope(f32::INFINITY).to_bits(), sdr_slope(gamma(GAMMA_HD_DEFAULT)).to_bits());

        let bad_hdr = HdrOutput {
            paper_white: 200,
            max_luminance: 1000,
            contrast: 200,
            display_min_luminance: f32::NAN,
            anti_aliasing: 0,
            upscaler: false,
        };
        let w = words(&lut_constants_with(Calibration::default(), Some(bad_hdr)).unwrap());
        assert_eq!(w[209], 0.0);
        let neg_hdr = HdrOutput { display_min_luminance: -0.25, ..bad_hdr };
        let w_neg = words(&lut_constants_with(Calibration::default(), Some(neg_hdr)).unwrap());
        assert_eq!(w_neg[209], 0.0);
    }
}
