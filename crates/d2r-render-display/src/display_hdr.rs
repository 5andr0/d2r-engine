//! perf OP4: the original HDR output stage. It covers the swap-chain negotiation, the luminance
//! inputs and the encoding from the LUT output to the value presented. It is gated: it does nothing
//! until the prerequisites listed below are present.
//!
//! Established (STATIC, `wiki/Technical/Options quality tiers.md` section "OP4 HDR output"):
//!
//! **Swap chain.** The renderer builds a list of (format, colour space) candidates in preference
//! order ([`CANDIDATES`]): (R16G16B16A16_FLOAT, 2), (R8G8B8A8_UNORM, 0), (B8G8R8A8_UNORM, 0). It
//! takes the first pair the output supports. The supported-pair list always holds the 8-bit SDR
//! pairs. It adds (R16G16B16A16_FLOAT, 2) only when the output's `IDXGIOutput6::GetDesc1` colour
//! space is G2084_NONE_P2020 (12) or G10_NONE_P709 (1), that is, while Windows runs the display in
//! HDR. The pair (R10G10B10A2, 4) is also supported in that case, but the app never asks for it, so
//! the original runs HDR only as FP16 scRGB.
//!
//! The engine colour space goes to DXGI through the table [0, 1, 1, 0, 12]. Engine colour space 2 is
//! therefore DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709 (scRGB). The renderer applies it with
//! `CheckColorSpaceSupport` and then `SetColorSpace1` (only when the PRESENT bit is set). wgpu 30
//! applies the same colour space for `Rgba16Float` + [`wgpu::SurfaceColorSpace::ExtendedSrgbLinear`]
//! ([`choose_swap_chain`]).
//!
//! **HDR on and the luminance inputs.** At start the renderer turns HDR on only when the display
//! query reports HDR and the chosen engine colour space is 2 or 4. It then stores:
//! - the display's minimum luminance -> CB10 [52].y;
//! - the display's maximum luminance -> the MaxLuminance start value -> [52].x (SDR writes 250);
//! - paper white 200 -> [50].w.
//!
//! The stored settings override these through their change callbacks: `f32(v)`, no divide.
//! wgpu's `Surface::display_hdr_info` reads the same `GetDesc1` (min / max nits). Its
//! `coarse.high_dynamic_range` uses the same two colour spaces as the original pair list
//! ([`DisplayQuery::from_wgpu`]). See [`start`].
//!
//! **Encoding.** The final HDR output is linear scRGB (1.0 = 80 nits) in BT.709 primaries; the
//! swap chain takes it unchanged. The value travels like this:
//! - `ps_tonemap_p` PQ-encodes the scene (x * 0.008, then ST.2084) as the coordinate into the
//!   generated LUT and outputs the LUT value.
//! - In its HDR branch `cs_lut_combine_c` decodes the coordinate (x 125), applies paper white
//!   ([50].w * 0.0125) and the tone curve to the peak [52].x, and converts BT.2020 to BT.709
//!   (max 0).
//! - It then PQ-encodes again only when [34].w == 1 (FXAA). Every other case writes linear scRGB.
//! - `ps_fxaa_p` works on that PQ signal and decodes it back at its end ([`pq_decode`], x 125) under
//!   [51].w.
//! - `ps_smaa_edge_detection_p` and `ps_smaa_resolve_p` take linear input. They PQ-encode only for
//!   their internal comparisons and blend the linear samples, so the output stays linear.
//! - The final upsample and sharpen read no HDR row.
//!
//! So no separate encode pass exists: with AA Off or SMAA, the LUT value is the presented value;
//! with FXAA, the FXAA end decodes PQ to the same linear value ([`Encoding`], [`presented`]).
//!
//! **UI layer in HDR.** `ps_ui_p` writes linear UI colour when [51].w is set (no GammaHD re-encode).
//! `ps_compose_p` scales the UI layer by [50].w * 0.00625 (paper white / 160) before it composes it
//! over the scene. [`crate::display_compose`] carries that scale.
//!
//! **Viewer state, gated: the readiness interface.** The display885 chain can produce the linear
//! scRGB frame itself ([`Presentation`]). The surface, overlays and frame consumers belong to ui.
//! HDR is live only when both sides say so:
//! 1. ui calls [`request_linear_present`]`(Some(hdr))` before it creates (or re-creates) the scene
//!    display. It does so only when the display query reports HDR, the surface offers
//!    `Rgba16Float` + `ExtendedSrgbLinear`, and every consumer of the frame accepts `Rgba16Float`
//!    (present copy, overlays, compose, recording, NR / SR, readback). `None` withdraws the request.
//! 2. The chain answers with `MapDisplay::display_presentation()`. It is `LinearScRgb` only for a
//!    supported path ([`presentation_for`]: AA Off, final stage on or off; SMAA 1x / T2x once the
//!    SMAA host runs on a float colour, [`SMAA_LINEAR_HOSTED`]). Then the output is `Rgba16Float`,
//!    linear scRGB, and the LUT block carries the HDR rows with [34].w = the AA setting (never 1, so
//!    the LUT writes linear). FXAA is not hosted and keeps the SDR chain.
//! 3. ui configures the surface from [`choose_swap_chain`]`(caps, display,
//!    presentation.chain_ready())` and checks the answer again after every chain rebuild (live AA
//!    or resize). The swap chain must stay `Rgba8Unorm` whenever the chain reports `Sdr`.
//!
//! Without a request nothing changes: SDR, Normal and strength 0 are byte-identical.
//!
//! Presentation source per scaler mode (traced in the viewer):
//! - No scaler: the display output is shown (present copy into the swap image).
//! - DLSS SR: the SR output (`Rgba16Float`, linear scene colour at the output extent) is the display
//!   chain's input, so the shown frame is still the display output in [`Presentation::format`]. SR
//!   forces AA Off (as the original does while DLSS runs), and every SR on / off, resize and AA rebuild
//!   makes the chain again through `MapDisplay::new`, which asks [`presentation_for`] again. SR is
//!   therefore a supported linear path.
//! - DLSS NR: NR runs after the display chain. It copies the display output into its colour input and
//!   the frame shown is its output. Both are `Rgba8Unorm` ([`NR_COLOUR_FORMAT`]: the NR textures and
//!   the Vulkan views handed to NGX are R8G8B8A8_UNORM). NR is toggled live without a chain rebuild, so
//!   the gate is per frame: [`nr_gate`]`(display_out.format())` holds NR while the output is linear
//!   and the display output is shown instead. The shown frame then always matches the presentation
//!   format ([`present_copy_ok`]).
//!
//! Intermediate RGBA8 clamps in the chain:
//! - the output and the upsample target follow [`Presentation::format`];
//! - the stage-off tonemap target follows it as well;
//! - the F360 R11G11B10 tonemap target holds linear scRGB (>= 0);
//! - the upsample program has no clamp (its sharpen may give small negatives, as the original FP16
//!   swap chain receives them);
//! - the host SMAA colour: RGBA8 on the SDR chain (host format); on a linear chain the original
//!   F360 format `Rg11b10Ufloat` ([`smaa_colour_format`]).
//!
//! SMAA in HDR (STATIC): the original creates its SMAA targets
//! without an HDR condition (only AA >= 2): edges R8G8 (engine format 12) and the neighbour colour
//! RGBA8 (engine format 31). The colour it works on is the tonemap target F360, the morph pass blends
//! into F360, and the T2x resolve writes F410. The original allocates F360 and F410 with the same
//! engine format, R11G11B10_FLOAT, with no HDR branch, and the T2x history copy has F360's format
//! (aa925 evidence). So history and resolve are R11G11B10 in SDR and HDR; the original resolve does
//! not write RGBA16F. CB10 [51].w (the renderer's HDR byte) selects the PQ perception in the edge and
//! resolve passes. So the RGBA8 SMAA colour of the host is a host limitation, and the R11G11B10 float
//! path is original. The neighbour colour stays RGBA8 in HDR, so a linear neighbour value above 1.0
//! (80 nits) clamps there, as in the original. With the final stage on, the host SMAA on a linear
//! chain works on `Rg11b10Ufloat` (colour copies, T2x history, resolve), as the original; the host
//! resolve writes the AA target in place of a separate F410 of the same format. With the final stage
//! off (host only, `D2R_FINAL_STAGE=0`) the AA target is the `Rgba16Float` output: a labelled host
//! difference with more precision than the original. The SMAA host side (map_smaa, owner aa925,
//! 9efe4cbcc) sets [`SMAA_LINEAR_HOSTED`]; without a linear request every SMAA chain stays SDR.

use std::sync::Mutex;

use crate::display_calibration::{HdrOutput, HDR_CONTRAST_DEFAULT, MAX_LUMINANCE_MAX, MAX_LUMINANCE_MIN, PAPER_WHITE_DEFAULT};

/// Engine format ids of the candidates (the renderer's format table maps them to DXGI).
pub const ENGINE_FORMAT_RGBA16F: u8 = 50;
pub const ENGINE_FORMAT_RGBA8: u8 = 31;
pub const ENGINE_FORMAT_BGRA8: u8 = 36;
/// The swap-chain candidates in the renderer's preference order: (engine format, engine colour space).
pub const CANDIDATES: [(u8, u8); 3] = [(ENGINE_FORMAT_RGBA16F, 2), (ENGINE_FORMAT_RGBA8, 0), (ENGINE_FORMAT_BGRA8, 0)];
/// Engine colour space -> DXGI_COLOR_SPACE_TYPE (the renderer's table, 5 entries).
pub const DXGI_COLOUR_SPACE: [u32; 5] = [0, 1, 1, 0, 12];
/// Paper white the renderer stores when HDR turns on at start ([50].w, nits).
pub const PAPER_WHITE_START: i32 = 200;
/// [52].x in SDR: the upload writes this constant instead of MaxLuminance.
pub const SDR_MAX_LUMINANCE: f32 = 250.0;
/// `ps_compose_p` HDR scale of the UI layer: [50].w * this (exact f32 bits 0x3bcccccd).
pub const UI_HDR_SCALE: f32 = 0.00625;

// ST.2084 constants as the original programs store them (exact f32 bits).
const PQ_IN_SCALE: f32 = 0.008; // 0x3c03126f: x / 125, i.e. 1.0 = 80 nits -> 10000 nits = 1
const PQ_M1: f32 = 0.159_301_757_812_5; // 0x3e232000
const PQ_M2: f32 = 78.84375; // 0x429db000
const PQ_C1: f32 = 0.835_937_5; // 0x3f560000
const PQ_C2: f32 = 18.851_562_5; // 0x4196d000
const PQ_C3: f32 = 18.6875; // 0x41958000
const PQ_INV_M2_BITS: u32 = 0x3c4f_cdac; // ps_fxaa_p 0.012683
const PQ_INV_M1_BITS: u32 = 0x40c8_e06b; // ps_fxaa_p 6.277395
const PQ_OUT_SCALE: f32 = 125.0; // 0x42fa0000

/// DXGI format of an engine format id (entries of the renderer's table the swap-chain path uses).
pub fn dxgi_format(engine_format: u8) -> Option<u32> {
    Some(match engine_format {
        31 => 28, // R8G8B8A8_UNORM
        32 => 29, // R8G8B8A8_UNORM_SRGB
        36 => 87, // B8G8R8A8_UNORM
        37 => 91, // B8G8R8A8_UNORM_SRGB
        38 => 24, // R10G10B10A2_UNORM
        50 => 10, // R16G16B16A16_FLOAT
        _ => return None,
    })
}

/// The wgpu surface format of an engine format id.
pub fn wgpu_format(engine_format: u8) -> Option<wgpu::TextureFormat> {
    use wgpu::TextureFormat as F;
    Some(match engine_format {
        31 => F::Rgba8Unorm,
        32 => F::Rgba8UnormSrgb,
        36 => F::Bgra8Unorm,
        37 => F::Bgra8UnormSrgb,
        38 => F::Rgb10a2Unorm,
        50 => F::Rgba16Float,
        _ => return None,
    })
}

/// The wgpu surface colour space of an engine colour space (through [`DXGI_COLOUR_SPACE`]).
pub fn wgpu_colour_space(engine_colour_space: u8) -> Option<wgpu::SurfaceColorSpace> {
    match DXGI_COLOUR_SPACE.get(engine_colour_space as usize)? {
        0 => Some(wgpu::SurfaceColorSpace::Srgb),
        1 => Some(wgpu::SurfaceColorSpace::ExtendedSrgbLinear),
        12 => Some(wgpu::SurfaceColorSpace::Bt2100Pq),
        _ => None,
    }
}

/// Engine colour spaces that turn HDR on at start (the renderer tests `(cs - 2) & 0xfd == 0`).
pub fn hdr_colour_space(engine_colour_space: u8) -> bool {
    matches!(engine_colour_space, 2 | 4)
}

/// The display query the renderer reads at start: HDR flag, minimum and maximum luminance (nits).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayQuery {
    pub hdr: bool,
    pub min_nits: f32,
    pub max_nits: f32,
}

impl DisplayQuery {
    /// From wgpu's `Surface::display_hdr_info` (DX12: `IDXGIOutput6::GetDesc1`). `None` when the
    /// platform reports no HDR flag or no absolute luminance (then HDR stays off).
    pub fn from_wgpu(info: &wgpu::DisplayHdrInfo) -> Option<Self> {
        let hdr = info.coarse.and_then(|c| c.high_dynamic_range)?;
        let l = info.luminance?;
        Some(Self { hdr, min_nits: l.min_nits?, max_nits: l.max_nits? })
    }
}

/// A negotiated swap chain: the engine pair and the wgpu configuration fields it maps to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwapChoice {
    pub engine_format: u8,
    pub engine_colour_space: u8,
    pub format: wgpu::TextureFormat,
    pub color_space: wgpu::SurfaceColorSpace,
}

impl SwapChoice {
    /// The viewer's present SDR configuration: `Rgba8Unorm` with the default colour space (wgpu
    /// resolves it to sRGB for this format, the same as the original pair (R8G8B8A8_UNORM, 0)).
    pub const SDR_VIEWER: Self = Self {
        engine_format: ENGINE_FORMAT_RGBA8,
        engine_colour_space: 0,
        format: wgpu::TextureFormat::Rgba8Unorm,
        color_space: wgpu::SurfaceColorSpace::Auto,
    };

    pub fn hdr(&self) -> bool {
        hdr_colour_space(self.engine_colour_space)
    }
}

/// The original negotiation over wgpu: walk [`CANDIDATES`] and take the first pair the surface
/// supports. The HDR pair also needs the display in HDR (the original pair list) and `chain_ready`
/// (the viewer prerequisite: the display chain keeps linear scRGB to the swap chain). SDR pairs keep
/// the default colour space so today's configuration stays identical. With no match, the result is
/// [`SwapChoice::SDR_VIEWER`].
pub fn choose_swap_chain(caps: &wgpu::SurfaceCapabilities, display: Option<DisplayQuery>, chain_ready: bool) -> SwapChoice {
    for (engine_format, engine_colour_space) in CANDIDATES {
        let (Some(format), Some(space)) = (wgpu_format(engine_format), wgpu_colour_space(engine_colour_space)) else { continue };
        let hdr = hdr_colour_space(engine_colour_space);
        if hdr && !(chain_ready && display.is_some_and(|d| d.hdr)) {
            continue;
        }
        let Some(flag) = space.to_color_spaces() else { continue };
        if !caps.color_spaces(format).contains(flag) {
            continue;
        }
        let color_space = if hdr { space } else { wgpu::SurfaceColorSpace::Auto };
        return SwapChoice { engine_format, engine_colour_space, format, color_space };
    }
    SwapChoice::SDR_VIEWER
}

/// HDR state at start, as the renderer sets it: `Some` only when the display reports HDR and the
/// chosen colour space is 2 or 4. Paper white starts at 200, MaxLuminance at the display's maximum
/// and [52].y at the display's minimum. `stored` replaces the start values with stored settings
/// (paper white, max luminance, contrast) when present. The original copies the display maximum
/// unclamped; here it passes through the slider range like a stored value (the rows clamp it).
pub fn start(choice: &SwapChoice, display: Option<DisplayQuery>, stored: StoredHdr, anti_aliasing: u8, upscaler: bool) -> Option<HdrOutput> {
    let d = display.filter(|d| d.hdr)?;
    if !choice.hdr() {
        return None;
    }
    let display_max = if d.max_nits.is_finite() { d.max_nits.round().clamp(MAX_LUMINANCE_MIN as f32, MAX_LUMINANCE_MAX as f32) as i32 } else { MAX_LUMINANCE_MIN };
    Some(HdrOutput {
        paper_white: stored.paper_white.unwrap_or(PAPER_WHITE_START),
        max_luminance: stored.max_luminance.unwrap_or(display_max),
        contrast: stored.contrast.unwrap_or(HDR_CONTRAST_DEFAULT),
        display_min_luminance: if d.min_nits.is_finite() { d.min_nits.max(0.0) } else { 0.0 },
        anti_aliasing,
        upscaler,
    })
}

const _: () = assert!(PAPER_WHITE_START == PAPER_WHITE_DEFAULT);

/// Stored HDR settings (PaperWhiteNits, MaxLuminance, HDRContrast); `None` = not stored.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StoredHdr {
    pub paper_white: Option<i32>,
    pub max_luminance: Option<i32>,
    pub contrast: Option<i32>,
}

/// What the LUT writes in the HDR branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    /// Linear scRGB (1.0 = 80 nits): AA Off, SMAA, or an upscaler ([34].w != 1).
    LinearScRgb,
    /// ST.2084 of x / 125: FXAA ([34].w == 1); `ps_fxaa_p` decodes it at its end.
    PqForFxaa,
}

/// The LUT output encoding of an HDR state ([34].w as `write_hdr_rows` writes it).
pub fn lut_encoding(h: &HdrOutput) -> Encoding {
    if !h.upscaler && h.anti_aliasing == 1 { Encoding::PqForFxaa } else { Encoding::LinearScRgb }
}

/// ST.2084 encode as `ps_tonemap_p` / `cs_lut_combine_c` compute it (x in scRGB units).
/// Guards non-finite and non-positive values against NaN/Inf propagation.
pub fn pq_encode(x: f32) -> f32 {
    if !x.is_finite() {
        return if x.is_sign_positive() && x.is_infinite() { 1.0 } else { 0.0 };
    }
    if x <= 0.0 {
        return 0.0;
    }
    let p = ((x * PQ_IN_SCALE).abs().log2() * PQ_M1).exp2();
    let encoded = (((PQ_C2 * p + PQ_C1) / (PQ_C3 * p + 1.0)).log2() * PQ_M2).exp2();
    if encoded.is_finite() { encoded.clamp(0.0, 1.0) } else { 0.0 }
}

/// ST.2084 decode as the end of `ps_fxaa_p` computes it (result in scRGB units).
/// Guards non-finite and out-of-range `[0, 1]` values against division-by-zero / NaN.
pub fn pq_decode(e: f32) -> f32 {
    if !e.is_finite() || e <= 0.0 {
        return 0.0;
    }
    let e = e.min(1.0);
    let p = (e.abs().log2() * f32::from_bits(PQ_INV_M2_BITS)).exp2();
    let den = (-p).mul_add(PQ_C3, PQ_C2);
    if den <= 0.0 {
        return PQ_OUT_SCALE;
    }
    let num = (p - PQ_C1).max(0.0);
    if num <= 0.0 {
        return 0.0;
    }
    let decoded = ((num / den).abs().log2() * f32::from_bits(PQ_INV_M1_BITS)).exp2() * PQ_OUT_SCALE;
    if decoded.is_finite() { decoded.max(0.0) } else { PQ_OUT_SCALE }
}

/// The value the swap chain receives for a LUT output (per channel): unchanged for linear, the FXAA
/// end's decode for PQ.
pub fn presented(lut_out: [f32; 3], enc: Encoding) -> [f32; 3] {
    match enc {
        Encoding::LinearScRgb => lut_out,
        Encoding::PqForFxaa => lut_out.map(pq_decode),
    }
}

/// WGSL forms of the same stage for the display chain to include: `op4_pq_encode`, `op4_pq_decode`
/// and `op4_presented` (pq = 1 for the FXAA encoding).
pub const HDR_WGSL: &str = r#"
const OP4_PQ_IN: f32 = 0.008;
const OP4_PQ_M1: f32 = 0.1593017578125;
const OP4_PQ_M2: f32 = 78.84375;
const OP4_PQ_C1: f32 = 0.8359375;
const OP4_PQ_C2: f32 = 18.8515625;
const OP4_PQ_C3: f32 = 18.6875;
fn op4_pq_encode(x: vec3<f32>) -> vec3<f32> {
    let p = exp2(log2(abs(x * OP4_PQ_IN)) * OP4_PQ_M1);
    return exp2(log2((OP4_PQ_C2 * p + OP4_PQ_C1) / (OP4_PQ_C3 * p + 1.0)) * OP4_PQ_M2);
}
fn op4_pq_decode(e: vec3<f32>) -> vec3<f32> {
    let p = exp2(log2(abs(e)) * bitcast<f32>(0x3c4fcdacu));
    let den = fma(-p, vec3<f32>(OP4_PQ_C3), vec3<f32>(OP4_PQ_C2));
    let num = max(p - OP4_PQ_C1, vec3<f32>(0.0));
    return exp2(log2(abs(num / den)) * bitcast<f32>(0x40c8e06bu)) * 125.0;
}
fn op4_presented(lut: vec3<f32>, pq: u32) -> vec3<f32> {
    if pq == 1u { return op4_pq_decode(lut); }
    return lut;
}
"#;

// ------------------------------------------------------------ readiness interface -----

/// The frame format the display chain produces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presentation {
    /// `Rgba8Unorm`, display-referred SDR (today's chain).
    Sdr,
    /// `Rgba16Float`, linear scRGB (1.0 = 80 nits), for an FP16 scRGB swap chain.
    LinearScRgb,
}

impl Presentation {
    pub fn format(self) -> wgpu::TextureFormat {
        match self {
            Self::Sdr => wgpu::TextureFormat::Rgba8Unorm,
            Self::LinearScRgb => wgpu::TextureFormat::Rgba16Float,
        }
    }
    pub fn bytes_per_texel(self) -> u32 {
        match self {
            Self::Sdr => 4,
            Self::LinearScRgb => 8,
        }
    }
    /// The `chain_ready` argument of [`choose_swap_chain`].
    pub fn chain_ready(self) -> bool {
        self == Self::LinearScRgb
    }
}

static REQUEST: Mutex<Option<HdrOutput>> = Mutex::new(None);

/// ui side of the interface: request the linear chain with this HDR state (from [`start`]), or
/// withdraw it with `None`. A chain created after the call picks it up. The HDR values (paper white,
/// max luminance, contrast) may change live; the chain's LUT sync reads them every frame.
pub fn request_linear_present(hdr: Option<HdrOutput>) {
    *REQUEST.lock().unwrap_or_else(|e| e.into_inner()) = hdr;
}

/// The current request.
pub fn requested() -> Option<HdrOutput> {
    *REQUEST.lock().unwrap_or_else(|e| e.into_inner())
}

/// Host side of the readiness interface, for any window host: the viewer window (ui) or the
/// parity client through `world_frame` (video window). Step 1, before the world / display
/// chain is made: request the linear chain only when the host's HDR switch is on (`enabled`, a stored
/// option) and an HDR swap chain is possible at all (display in HDR, surface offers `Rgba16Float` +
/// `ExtendedSrgbLinear`). Stores the result with [`request_linear_present`] and returns it. `None`
/// withdraws any request, so the default is SDR.
pub fn host_request(enabled: bool, caps: &wgpu::SurfaceCapabilities, display: Option<DisplayQuery>, stored: StoredHdr, aa_setting: u8, upscaler: bool) -> Option<HdrOutput> {
    let hdr = host_hdr(enabled, caps, display, stored, aa_setting, upscaler);
    request_linear_present(hdr);
    hdr
}

/// [`host_request`] without storing the request.
pub fn host_hdr(enabled: bool, caps: &wgpu::SurfaceCapabilities, display: Option<DisplayQuery>, stored: StoredHdr, aa_setting: u8, upscaler: bool) -> Option<HdrOutput> {
    if !enabled {
        return None;
    }
    start(&choose_swap_chain(caps, display, true), display, stored, aa_setting, upscaler)
}

/// Step 2, after every chain build or rebuild (open, AA switch, SR on / off, resize): the swap chain
/// for what the chain answered (`MapDisplay::display_presentation()`, or the world host's
/// presentation). A `Sdr` answer always gives the SDR configuration. Present (copy) the frame only
/// when [`present_copy_ok`]`(frame.format(), choice.format)`; captures go through
/// `display_capture::ToRgba8`.
pub fn host_surface(caps: &wgpu::SurfaceCapabilities, display: Option<DisplayQuery>, presentation: Presentation) -> SwapChoice {
    choose_swap_chain(caps, display, presentation.chain_ready())
}

/// Why a window cannot show the world frame. The single-surface policy is one swap chain per window: the frame
/// reaches the swap image by a copy or by one full-screen draw ([`PresentRoute`]), never scaled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentRefusal {
    /// No candidate matched and the SDR fallback format is not offered by the surface either.
    Unsupported(wgpu::TextureFormat),
    /// The surface cannot be a copy destination (route [`PresentRoute::Copy`]).
    NoCopyDst,
    /// The surface cannot be a render target (the draw routes).
    NoRenderTarget,
    /// No route converts the frame format into the negotiated swap format ([`present_route`] is `None`).
    Format { frame: wgpu::TextureFormat, swap: wgpu::TextureFormat },
}

/// How the world frame reaches the swap image (`display_capture::FramePresenter` records it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentRoute {
    /// Same format: a texture copy. This is the SDR default, byte-identical to before.
    Copy,
    /// The same values drawn into a `Bgra8Unorm` swap: an `Rgba8Unorm` frame on a surface whose only SDR pair is the
    /// original's third candidate. Only the store order differs; no value changes.
    Reorder,
    /// A linear `Rgba16Float` frame on an SDR swap (`Rgba8Unorm` / `Bgra8Unorm`). It uses the capture exposure path of
    /// `display_capture` (x 80 / paper white, clipped, sRGB-encoded). This is AUTHORED, like the capture preview:
    /// the original has no linear chain on an SDR swap chain.
    Expose,
}

/// The route from the frame format to the swap format; `None` = unsupported (refuse, show the UI only).
pub fn present_route(frame: wgpu::TextureFormat, swap: wgpu::TextureFormat) -> Option<PresentRoute> {
    use wgpu::TextureFormat as F;
    match (frame, swap) {
        _ if present_copy_ok(frame, swap) => Some(PresentRoute::Copy),
        (F::Rgba8Unorm, F::Bgra8Unorm) => Some(PresentRoute::Reorder),
        (F::Rgba16Float, F::Rgba8Unorm | F::Bgra8Unorm) => Some(PresentRoute::Expose),
        _ => None,
    }
}

/// Step 2 for a window that shows a world frame (`world_frame::Present`): the swap chain from
/// [`host_surface`], at the frame's own extent, and whether the copy can work at all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PresentPlan {
    pub choice: SwapChoice,
    /// Swap-chain size = the world frame's output extent (`WorldOpenOptions::extent`). The renderer presents at one
    /// extent: on DX12 the swap chain keeps this size and DXGI scales it to the client area (the viewer's live window,
    /// ui). A window resize therefore keeps it. A Vulkan swap chain must match the window, so that window is fixed.
    pub extent: [u32; 2],
    /// `None`: show each frame whose size equals `extent` ([`present_extent_ok`]) by [`Self::route`].
    pub refusal: Option<PresentRefusal>,
    /// The route of a shown frame (`None` exactly when refused).
    pub route: Option<PresentRoute>,
}

/// [`host_surface`] plus the format and extent negotiation for the world frame copy. Read it after open and after
/// every chain rebuild. `frame_extent` is the open extent, not the window size.
pub fn host_present(caps: &wgpu::SurfaceCapabilities, display: Option<DisplayQuery>, presentation: Presentation, frame_extent: [u32; 2]) -> PresentPlan {
    let choice = host_surface(caps, display, presentation);
    let frame = presentation.format();
    let route = present_route(frame, choice.format);
    let refusal = if !caps.formats.contains(&choice.format) {
        Some(PresentRefusal::Unsupported(choice.format))
    } else if route.is_none() {
        Some(PresentRefusal::Format { frame, swap: choice.format })
    } else if route == Some(PresentRoute::Copy) && !caps.usages.contains(wgpu::TextureUsages::COPY_DST) {
        Some(PresentRefusal::NoCopyDst)
    } else if route != Some(PresentRoute::Copy) && !caps.usages.contains(wgpu::TextureUsages::RENDER_ATTACHMENT) {
        Some(PresentRefusal::NoRenderTarget)
    } else {
        None
    };
    PresentPlan { choice, extent: frame_extent, refusal, route: route.filter(|_| refusal.is_none()) }
}

/// Window side: the frame and the swap image have the same non-zero size (the copy takes the whole image).
pub fn present_extent_ok(frame: wgpu::Extent3d, swap: wgpu::Extent3d) -> bool {
    frame.width > 0
        && frame.height > 0
        && frame.depth_or_array_layers > 0
        && (frame.width, frame.height, frame.depth_or_array_layers)
            == (swap.width, swap.height, swap.depth_or_array_layers)
}

/// Whether the SMAA host (map_smaa, owner aa925) runs on a float colour: colour copies and the
/// morph target in the AA target's format, the neighbour colour RGBA8, CB10 [51].w from
/// [`smaa_hdr_flag`]. aa925 set it to true together with that path (9efe4cbcc); false would keep
/// every SMAA chain SDR.
pub const SMAA_LINEAR_HOSTED: bool = true;

/// Display side: the presentation a chain with this AA setting (the original [34].w values: 0 Off,
/// 1 FXAA, 2 SMAA 1x, 3 SMAA T2x) produces, plus a log reason. It is linear only with a request and a
/// supported path: AA Off, or SMAA when [`SMAA_LINEAR_HOSTED`].
pub fn presentation_for(aa_setting: u32) -> (Presentation, &'static str) {
    presentation_with(requested().is_some(), aa_setting, SMAA_LINEAR_HOSTED)
}

/// Whether a linear chain supports this AA setting (with the current SMAA host).
pub fn linear_aa_ok(aa_setting: u32) -> bool {
    presentation_with(true, aa_setting, SMAA_LINEAR_HOSTED).0.chain_ready()
}

fn presentation_with(requested: bool, aa_setting: u32, smaa_linear: bool) -> (Presentation, &'static str) {
    match (requested, aa_setting, smaa_linear) {
        (false, ..) => (Presentation::Sdr, "no linear request (SDR)"),
        (true, 0, _) => (Presentation::LinearScRgb, "linear scRGB: AA Off, Rgba16Float output, HDR LUT rows"),
        (true, 2 | 3, true) => (Presentation::LinearScRgb, "linear scRGB: SMAA on the original float colour (F360 R11G11B10), RGBA8 neighbour, [51].w = 1"),
        (true, 2 | 3, false) => (Presentation::Sdr, "linear requested, but the SMAA host colour is RGBA8 with [51].w = 0 (aa925 float path not in): SDR chain"),
        (true, ..) => (Presentation::Sdr, "linear requested, but this AA mode is not hosted (FXAA): SDR chain"),
    }
}

/// The HDR rows a chain with this presentation and AA setting writes: the request with [34].w = the
/// AA setting, as the original writes it. A linear chain never has FXAA (1), so the LUT writes linear
/// scRGB ([`Encoding::LinearScRgb`]).
pub fn chain_hdr(p: Presentation, aa_setting: u32) -> Option<HdrOutput> {
    match p {
        Presentation::Sdr => None,
        Presentation::LinearScRgb => requested().map(|h| HdrOutput { anti_aliasing: aa_setting.min(u8::MAX as u32) as u8, ..h }),
    }
}

/// The colour the SMAA host works on while the final stage runs after AA (`MapDisplay::aa_target`
/// is the tonemap target): RGBA8 on the SDR chain (host format, unchanged), the original F360 format
/// on a linear chain. With the final stage off the AA target is the display output
/// ([`Presentation::format`]).
pub fn smaa_colour_format(p: Presentation) -> wgpu::TextureFormat {
    match p {
        Presentation::Sdr => wgpu::TextureFormat::Rgba8Unorm,
        Presentation::LinearScRgb => wgpu::TextureFormat::Rg11b10Ufloat,
    }
}

/// SMAA host side: CB10 [51].w (the renderer's HDR byte) for an AA target of
/// this format. A float AA target exists only on a linear chain, so float = HDR = 1.
pub fn smaa_hdr_flag(aa_target: wgpu::TextureFormat) -> u32 {
    matches!(aa_target, wgpu::TextureFormat::Rg11b10Ufloat | wgpu::TextureFormat::Rgba16Float) as u32
}

/// The colour format the DLSS NR feature reads and writes (its colour input, its output and the
/// image views given to NGX).
pub const NR_COLOUR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Whether NR can take a display output of this format.
pub fn nr_supported(display_out: wgpu::TextureFormat) -> bool {
    display_out == NR_COLOUR_FORMAT
}

/// The per-frame NR gate for the present path: true = NR may evaluate this frame (always on an SDR
/// chain); false = hold NR and show the display output (linear FP16 chain). Prints one line when the
/// state changes.
pub fn nr_gate(display_out: wgpu::TextureFormat) -> bool {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    static HELD: AtomicBool = AtomicBool::new(false);
    let ok = nr_supported(display_out);
    if HELD.swap(!ok, Relaxed) == ok {
        println!(
            "perf OP4 NR gate: {}",
            if ok { "NR runs again (SDR display output)" } else { "NR held: the display output is linear Rgba16Float, NR takes RGBA8; the display output is shown" }
        );
    }
    ok
}

/// The format of the frame a mode shows: the NR output when NR is enabled and may run, else the display
/// output in the chain's presentation format.
pub fn shown_format(p: Presentation, nr_enabled: bool) -> wgpu::TextureFormat {
    if nr_enabled && nr_supported(p.format()) { NR_COLOUR_FORMAT } else { p.format() }
}

/// Window side: the shown frame can be copied into the swap image (a texture copy needs equal formats).
pub fn present_copy_ok(shown: wgpu::TextureFormat, swap: wgpu::TextureFormat) -> bool {
    shown == swap
}

/// IEEE half -> f32.
pub fn half_to_f32(h: u16) -> f32 {
    let s = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let e = (h >> 10 & 0x1f) as i32;
    let m = (h & 0x3ff) as f32;
    s * match e {
        0 => m * 2f32.powi(-24),
        31 => if m == 0.0 { f32::INFINITY } else { f32::NAN },
        _ => (1.0 + m / 1024.0) * 2f32.powi(e - 15),
    }
}

/// AUTHORED diagnostic for readbacks of a linear frame (PNG dumps): RGBA16F scRGB -> RGBA8 sRGB, with
/// paper white mapped to 1.0 and everything above clipped. It is not an original stage.
pub fn preview_srgb8(rgba16f: &[u8], paper_white: i32) -> Vec<u8> {
    let k = 80.0 / paper_white.max(1) as f32;
    let enc = |v: f32| {
        let v = if v.is_nan() { 0.0 } else { (v * k).clamp(0.0, 1.0) };
        let e = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
        (e * 255.0 + 0.5) as u8
    };
    rgba16f
        .chunks_exact(8)
        .flat_map(|t| {
            let c = |i: usize| half_to_f32(u16::from_le_bytes([t[i], t[i + 1]]));
            [enc(c(0)), enc(c(2)), enc(c(4)), 255]
        })
        .collect()
}

/// One status line for the start log.
pub fn describe(choice: &SwapChoice, display: Option<DisplayQuery>, chain_ready: bool) -> String {
    let d = match display {
        Some(d) => format!("display hdr={} min={:.4} max={:.0} nits", d.hdr, d.min_nits, d.max_nits),
        None => "display query: none".into(),
    };
    format!(
        "perf OP4 HDR: {} (swap chain {:?} {:?}, engine pair ({}, {}); {d}; chain ready={chain_ready})",
        if choice.hdr() { "ON" } else { "OFF" },
        choice.format, choice.color_space, choice.engine_format, choice.engine_colour_space,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(hdr_surface: bool) -> wgpu::SurfaceCapabilities {
        use wgpu::{SurfaceColorSpaces as S, TextureFormat as F};
        let mut list = vec![
            wgpu::SurfaceFormatCapabilities { format: F::Bgra8Unorm, color_spaces: S::SRGB },
            wgpu::SurfaceFormatCapabilities { format: F::Rgba8Unorm, color_spaces: S::SRGB },
        ];
        if hdr_surface {
            list.push(wgpu::SurfaceFormatCapabilities { format: F::Rgba16Float, color_spaces: S::EXTENDED_SRGB_LINEAR });
        }
        wgpu::SurfaceCapabilities { formats: list.iter().map(|c| c.format).collect(), format_capabilities: list, ..Default::default() }
    }
    const HDR: DisplayQuery = DisplayQuery { hdr: true, min_nits: 0.05, max_nits: 1015.0 };

    #[test]
    fn wgsl_validates() {
        let module = naga::front::wgsl::parse_str(HDR_WGSL).unwrap();
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&module).unwrap();
    }

    #[test]
    fn tables_match_the_renderer() {
        assert_eq!(CANDIDATES.map(|(f, _)| dxgi_format(f).unwrap()), [10, 28, 87]);
        assert_eq!(wgpu_colour_space(2), Some(wgpu::SurfaceColorSpace::ExtendedSrgbLinear));
        assert_eq!(wgpu_colour_space(4), Some(wgpu::SurfaceColorSpace::Bt2100Pq));
        assert_eq!(wgpu_colour_space(0), Some(wgpu::SurfaceColorSpace::Srgb));
        assert!(hdr_colour_space(2) && hdr_colour_space(4) && !hdr_colour_space(0) && !hdr_colour_space(1) && !hdr_colour_space(3));
        assert_eq!(f32::from_bits(0x3bcc_cccd), UI_HDR_SCALE);
        assert_eq!(PQ_M1.to_bits(), 0x3e23_2000);
        assert_eq!(PQ_IN_SCALE.to_bits(), 0x3c03_126f);
    }

    #[test]
    fn gate_keeps_the_viewer_sdr_until_every_prerequisite_is_present() {
        assert_eq!(choose_swap_chain(&caps(true), Some(HDR), false), SwapChoice::SDR_VIEWER, "chain not ready");
        assert_eq!(choose_swap_chain(&caps(true), None, true), SwapChoice::SDR_VIEWER, "no display query");
        assert_eq!(choose_swap_chain(&caps(true), Some(DisplayQuery { hdr: false, ..HDR }), true), SwapChoice::SDR_VIEWER, "display in SDR");
        assert_eq!(choose_swap_chain(&caps(false), Some(HDR), true), SwapChoice::SDR_VIEWER, "surface without scRGB");
        let on = choose_swap_chain(&caps(true), Some(HDR), true);
        assert_eq!((on.format, on.color_space, on.engine_colour_space), (wgpu::TextureFormat::Rgba16Float, wgpu::SurfaceColorSpace::ExtendedSrgbLinear, 2));
        assert!(start(&SwapChoice::SDR_VIEWER, Some(HDR), StoredHdr::default(), 0, false).is_none());
        assert!(start(&on, Some(DisplayQuery { hdr: false, ..HDR }), StoredHdr::default(), 0, false).is_none());
    }

    #[test]
    fn start_values_follow_the_renderer() {
        let on = choose_swap_chain(&caps(true), Some(HDR), true);
        let h = start(&on, Some(HDR), StoredHdr::default(), 2, false).unwrap();
        assert_eq!((h.paper_white, h.max_luminance, h.contrast, h.anti_aliasing), (200, 1015, HDR_CONTRAST_DEFAULT, 2));
        assert_eq!(h.display_min_luminance, 0.05);
        let s = start(&on, Some(HDR), StoredHdr { paper_white: Some(300), max_luminance: Some(800), contrast: Some(50) }, 1, false).unwrap();
        assert_eq!((s.paper_white, s.max_luminance, s.contrast), (300, 800, 50));
        assert_eq!(lut_encoding(&s), Encoding::PqForFxaa);
        assert_eq!(lut_encoding(&HdrOutput { upscaler: true, ..s }), Encoding::LinearScRgb);
        assert_eq!(lut_encoding(&h), Encoding::LinearScRgb);
    }

    #[test]
    fn readiness_needs_a_request_and_aa_off() {
        request_linear_present(None);
        assert_eq!(presentation_for(0).0, Presentation::Sdr);
        assert_eq!(chain_hdr(Presentation::LinearScRgb, 0), None);
        let on = choose_swap_chain(&caps(true), Some(HDR), true);
        let h = start(&on, Some(HDR), StoredHdr::default(), 3, false).unwrap();
        request_linear_present(Some(h));
        assert_eq!(presentation_for(3).0.chain_ready(), SMAA_LINEAR_HOSTED, "SMAA follows the SMAA host");
        let (p, _) = presentation_for(0);
        assert_eq!((p, p.format(), p.bytes_per_texel(), p.chain_ready()), (Presentation::LinearScRgb, wgpu::TextureFormat::Rgba16Float, 8, true));
        let rows = chain_hdr(p, 0).unwrap();
        assert_eq!((rows.anti_aliasing, rows.paper_white), (0, 200));
        assert_eq!(lut_encoding(&rows), Encoding::LinearScRgb);
        let smaa = chain_hdr(p, 3).unwrap();
        assert_eq!((smaa.anti_aliasing, lut_encoding(&smaa)), (3, Encoding::LinearScRgb), "[34].w = 3 still writes linear");
        request_linear_present(None);
        assert_eq!(Presentation::Sdr.format(), wgpu::TextureFormat::Rgba8Unorm);
    }

    #[test]
    fn smaa_on_a_linear_chain_needs_the_float_host() {
        for aa in [2, 3] {
            assert_eq!(presentation_with(true, aa, false).0, Presentation::Sdr);
            assert_eq!(presentation_with(true, aa, true).0, Presentation::LinearScRgb);
            assert_eq!(presentation_with(false, aa, true).0, Presentation::Sdr);
        }
        assert_eq!(presentation_with(true, 1, true).0, Presentation::Sdr, "FXAA is not hosted");
        assert_eq!(smaa_colour_format(Presentation::Sdr), wgpu::TextureFormat::Rgba8Unorm, "SDR SMAA colour unchanged");
        assert_eq!(smaa_colour_format(Presentation::LinearScRgb), wgpu::TextureFormat::Rg11b10Ufloat);
        assert_eq!((smaa_hdr_flag(wgpu::TextureFormat::Rgba8Unorm), smaa_hdr_flag(wgpu::TextureFormat::Rg11b10Ufloat), smaa_hdr_flag(wgpu::TextureFormat::Rgba16Float)), (0, 1, 1));
    }

    #[test]
    fn host_sequence_defaults_to_sdr() {
        // Tiny authored fixture: surface capabilities and display query only, no game data.
        let stored = StoredHdr::default();
        assert_eq!(host_hdr(false, &caps(true), Some(HDR), stored, 3, false), None, "HDR switch off: SDR");
        assert_eq!(host_hdr(true, &caps(false), Some(HDR), stored, 3, false), None, "no FP16 scRGB surface: SDR");
        assert_eq!(host_hdr(true, &caps(true), None, stored, 3, false), None, "no display query: SDR");
        assert_eq!(host_hdr(true, &caps(true), Some(DisplayQuery { hdr: false, ..HDR }), stored, 3, false), None, "SDR display");
        let h = host_hdr(true, &caps(true), Some(HDR), stored, 3, false).unwrap();
        assert_eq!((h.paper_white, h.max_luminance, h.anti_aliasing), (PAPER_WHITE_START, 1015, 3));
        assert_eq!(host_surface(&caps(true), Some(HDR), Presentation::Sdr), SwapChoice::SDR_VIEWER, "chain says Sdr: SDR swap chain");
        let linear = host_surface(&caps(true), Some(HDR), Presentation::LinearScRgb);
        assert_eq!((linear.format, linear.hdr()), (wgpu::TextureFormat::Rgba16Float, true));
        assert!(present_copy_ok(Presentation::LinearScRgb.format(), linear.format));
        assert!(!present_copy_ok(Presentation::Sdr.format(), linear.format));
    }

    #[test]
    fn world_present_plan_negotiates_format_and_extent() {
        // Tiny authored fixture: surface capabilities and display query only, no game data.
        use wgpu::{SurfaceColorSpaces as S, TextureFormat as F, TextureUsages as U};
        let with = |list: &[(F, S)], usages: U| wgpu::SurfaceCapabilities {
            formats: list.iter().map(|c| c.0).collect(),
            format_capabilities: list.iter().map(|&(format, color_spaces)| wgpu::SurfaceFormatCapabilities { format, color_spaces }).collect(),
            usages,
            ..Default::default()
        };
        let rt_copy = U::RENDER_ATTACHMENT | U::COPY_DST;
        let mut all = caps(true);
        all.usages = rt_copy;
        let ext = [3840, 2160];
        // SDR default: Rgba8Unorm at the open extent, copied, also on an HDR display and surface.
        let sdr = host_present(&all, Some(HDR), Presentation::Sdr, ext);
        assert_eq!((sdr.choice, sdr.extent, sdr.refusal, sdr.route), (SwapChoice::SDR_VIEWER, ext, None, Some(PresentRoute::Copy)));
        // Granted linear request: the FP16 scRGB pair, copied.
        let lin = host_present(&all, Some(HDR), Presentation::LinearScRgb, ext);
        assert_eq!((lin.choice.format, lin.choice.color_space, lin.refusal, lin.route), (F::Rgba16Float, wgpu::SurfaceColorSpace::ExtendedSrgbLinear, None, Some(PresentRoute::Copy)));
        // A linear chain with no display query (the client passes None today) gets the SDR pair: drawn with the exposure.
        let none = host_present(&all, None, Presentation::LinearScRgb, ext);
        assert_eq!((none.choice.format, none.refusal, none.route), (F::Rgba8Unorm, None, Some(PresentRoute::Expose)));
        // A surface that offers only Bgra8Unorm (the original's third candidate): drawn in that store order.
        let bgra_caps = with(&[(F::Bgra8Unorm, S::SRGB)], rt_copy);
        let bgra = host_present(&bgra_caps, None, Presentation::Sdr, ext);
        assert_eq!((bgra.choice.format, bgra.refusal, bgra.route), (F::Bgra8Unorm, None, Some(PresentRoute::Reorder)));
        assert_eq!(host_present(&bgra_caps, None, Presentation::LinearScRgb, ext).route, Some(PresentRoute::Expose));
        // A draw route needs a render target, not a copy destination; a copy needs the copy destination.
        let rt_only = |f| with(&[(f, S::SRGB)], U::RENDER_ATTACHMENT);
        assert_eq!(host_present(&rt_only(F::Bgra8Unorm), None, Presentation::Sdr, ext).route, Some(PresentRoute::Reorder));
        let no_dst = host_present(&rt_only(F::Rgba8Unorm), None, Presentation::Sdr, ext);
        assert_eq!((no_dst.refusal, no_dst.route), (Some(PresentRefusal::NoCopyDst), None));
        let no_rt = host_present(&with(&[(F::Bgra8Unorm, S::SRGB)], U::COPY_DST), None, Presentation::Sdr, ext);
        assert_eq!((no_rt.refusal, no_rt.route), (Some(PresentRefusal::NoRenderTarget), None));
        // No candidate at all: the SDR fallback is not offered either.
        let rgb10 = host_present(&with(&[(F::Rgb10a2Unorm, S::SRGB)], rt_copy), None, Presentation::Sdr, ext);
        assert_eq!((rgb10.refusal, rgb10.route), (Some(PresentRefusal::Unsupported(F::Rgba8Unorm)), None));
        // Extent: the swap chain stays at the frame extent; a window-sized swap image after a resize is refused.
        let e = |w, h| wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        assert!(present_extent_ok(e(3840, 2160), e(sdr.extent[0], sdr.extent[1])));
        assert!(!present_extent_ok(e(3840, 2160), e(2560, 1440)));
    }

    #[test]
    fn present_routes_cover_the_supported_surface_formats_only() {
        use wgpu::TextureFormat as F;
        use PresentRoute as R;
        for f in [F::Rgba8Unorm, F::Bgra8Unorm, F::Rgba16Float] {
            assert_eq!(present_route(f, f), Some(R::Copy), "{f:?}");
        }
        assert_eq!(present_route(F::Rgba8Unorm, F::Bgra8Unorm), Some(R::Reorder));
        assert_eq!(present_route(F::Rgba16Float, F::Rgba8Unorm), Some(R::Expose));
        assert_eq!(present_route(F::Rgba16Float, F::Bgra8Unorm), Some(R::Expose));
        // Refused: an SDR frame on the scRGB pair, sRGB-view swap formats (double encode), 10-bit / PQ swaps.
        for (frame, swap) in [(F::Rgba8Unorm, F::Rgba16Float), (F::Rgba8Unorm, F::Rgba8UnormSrgb), (F::Rgba8Unorm, F::Bgra8UnormSrgb), (F::Rgba8Unorm, F::Rgb10a2Unorm), (F::Rgba16Float, F::Rgb10a2Unorm)] {
            assert_eq!(present_route(frame, swap), None, "{frame:?} -> {swap:?}");
        }
        // Every candidate the negotiation can return has a route from the frame of its own presentation.
        for (engine_format, _) in CANDIDATES {
            let swap = wgpu_format(engine_format).unwrap();
            let p = if swap == Presentation::LinearScRgb.format() { Presentation::LinearScRgb } else { Presentation::Sdr };
            assert!(present_route(p.format(), swap).is_some(), "{swap:?}");
        }
    }

    #[test]
    fn nr_is_held_on_a_linear_chain() {
        assert!(nr_supported(Presentation::Sdr.format()));
        assert!(!nr_supported(Presentation::LinearScRgb.format()));
        assert_eq!(shown_format(Presentation::Sdr, true), wgpu::TextureFormat::Rgba8Unorm);
        assert_eq!(shown_format(Presentation::LinearScRgb, true), wgpu::TextureFormat::Rgba16Float);
        assert_eq!(shown_format(Presentation::LinearScRgb, false), wgpu::TextureFormat::Rgba16Float);
        for p in [Presentation::Sdr, Presentation::LinearScRgb] {
            for nr in [false, true] {
                assert!(present_copy_ok(shown_format(p, nr), p.format()));
            }
        }
        assert!(!present_copy_ok(wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Rgba16Float));
    }

    #[test]
    fn half_and_preview() {
        assert_eq!(half_to_f32(0x3c00), 1.0);
        assert_eq!(half_to_f32(0x4000), 2.0);
        assert_eq!(half_to_f32(0xbc00), -1.0);
        // 2.5 x 80 / 200 = 1.0 -> 255; 1.0 x 0.4 -> sRGB 0.665 -> 170; 0 -> 0
        let px: Vec<u8> = [0x4100u16, 0x3c00, 0, 0x3c00].iter().flat_map(|h| h.to_le_bytes()).collect();
        assert_eq!(preview_srgb8(&px, 200), vec![255, 170, 0, 255]);
    }

    #[test]
    fn fxaa_decode_inverts_the_lut_encode() {
        for x in [0.01f32, 0.5, 1.0, 2.5, 12.5, 60.0, 125.0] {
            let back = pq_decode(pq_encode(x));
            assert!((back - x).abs() <= x * 2e-3, "{x} -> {back}");
        }
        assert!((pq_encode(125.0) - 1.0).abs() < 1e-5, "10000 nits = PQ 1");
        assert_eq!(presented([0.3, 1.0, 7.0], Encoding::LinearScRgb), [0.3, 1.0, 7.0]);
    }

    #[test]
    fn zero_extent_and_non_finite_hdr_values_fail_closed_cleanly() {
        let e = |w, h| wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        assert!(!present_extent_ok(e(0, 0), e(0, 0)));
        assert!(!present_extent_ok(e(0, 1080), e(0, 1080)));
        assert!(!present_extent_ok(e(1920, 0), e(1920, 0)));
        assert!(present_extent_ok(e(1920, 1080), e(1920, 1080)));

        for bad in [f32::NAN, f32::NEG_INFINITY, -1.0, 0.0] {
            assert_eq!(pq_encode(bad), 0.0);
            assert_eq!(pq_decode(bad), 0.0);
        }
        assert_eq!(pq_encode(f32::INFINITY), 1.0);
        assert!(pq_decode(2.0).is_finite() && pq_decode(2.0) <= PQ_OUT_SCALE);
        assert!(pq_decode(f32::INFINITY).is_finite());

        // Half-float NaN (0x7e00), +Inf (0x7c00), -Inf (0xfc00) clamp safely in preview_srgb8.
        let special: Vec<u8> = [0x7e00u16, 0x7c00, 0xfc00, 0x3c00].iter().flat_map(|h| h.to_le_bytes()).collect();
        assert_eq!(preview_srgb8(&special, 200), vec![0, 255, 0, 255]);
    }
}
