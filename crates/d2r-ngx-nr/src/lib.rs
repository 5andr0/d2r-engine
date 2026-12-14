//! 907/911: optional Windows D3D12 / Vulkan owner for DLSS Neural Rendering ("DLSS 5", NGX feature 18,
//! `nvngx_dlssnr.dll`) applied to wgpu frames.
//!
//! This ports the retained, working C++ path (artifacts/dlss-integration183/src/ngx_nr165.h,
//! the 165/179/183 hosts) and the human-preferred 188 presets. It is NOT Super Resolution
//! and NOT Frame Generation; it never requests those features.
//!
//! Interop (911, see context.rs): every NGX call runs on a dedicated recorder thread; the
//! evaluation is recorded in advance and runs in queue order between the frame's input and
//! readback segments: D3D12 = own command list executed on wgpu's `ID3D12CommandQueue`
//! between two wgpu submits; Vulkan = raw-encoded wgpu command buffer inside one wgpu submit. All NR resources are wgpu textures; every legacy
//! barrier recorded here returns each resource to exactly the state wgpu's tracker holds
//! for it (COPY_DEST / COPY_SOURCE / UNORDERED_ACCESS / RENDER_TARGET), so no wgpu state
//! is invalidated. No CPU readback/upload is introduced on the frame path.
use std::fmt;
#[cfg(not(all(windows, ngx_sdk)))]
use std::path::Path;

#[derive(Debug)]
pub enum NrError {
    /// NGX SDK not built in (no D2R_NGX_SDK), non-DX12 backend, or feature not available.
    Unavailable(String),
    Ngx { call: &'static str, code: u32 },
    Backend(String),
    /// A15: NGX's requirements query (`NVSDK_NGX_D3D12_GetFeatureRequirements`, called before Init) set
    /// `AdapterUnsupported` for this runtime on this graphics card: NGX's own verdict, not a viewer rule. Init and
    /// CreateFeature were not called. `min_arch` is the NvAPI NV_GPU_ARCHITECTURE_ID NGX names as the minimum.
    Unsupported { feature_supported: u32, min_arch: u32, min_os: String },
}
impl fmt::Display for NrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NrError::Unavailable(s) => write!(f, "DLSS NR unavailable: {s}"),
            NrError::Ngx { call, code } => write!(f, "NGX {call} failed: 0x{code:08X}"),
            NrError::Backend(s) => write!(f, "DLSS NR backend: {s}"),
            NrError::Unsupported { feature_supported, min_arch, .. } => write!(
                f,
                "NGX reports DLSS NR as not supported on this graphics card ({}; FeatureSupported=0x{feature_supported:X}); this runtime needs GPU architecture {} or newer",
                runtime_search::support_words(*feature_supported),
                runtime_search::gpu_arch_text(*min_arch)
            ),
        }
    }
}
impl std::error::Error for NrError {}
pub type Result<T> = std::result::Result<T, NrError>;

/// NR controls. Names follow the official `NVSDK_NGX_Parameter_DLSSNR_*` parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct NrSettings {
    /// DLSSNR.Hint.Render.Preset (the "network" of 188).
    pub preset: i32,
    /// DLSSNR.Style (the "appearance style" of 188).
    pub style: u32,
    pub intensity: f32,
    pub local_tone: f32,
    pub local_structure: f32,
    pub skin_structure: f32,
    pub auto_mask: i32,
    /// Bind the host depth (R32F copy) and a zero RG16F motion texture as guides (165 path).
    /// When false, DLSSNR.Depth and DLSSNR.MVec are null (188/183 "guides absent").
    pub guides: bool,
    /// With guides: write the original-encoding motion vectors (camera reprojection of the
    /// host depth: (cur - prev) UV, y down, MVecScale = -(W, H), as the original game feeds
    /// DLSS) instead of the zero motion texture. See `MotionInput`.
    pub motion: bool,
    pub depth_inverted: bool,
    /// DLSSNR.Reset=1 on every evaluation (the proven still behaviour). When false only
    /// the first evaluation resets: temporal behaviour is UNVALIDATED (no original motion
    /// vectors in the Rust pipeline yet).
    pub reset_every_frame: bool,
}

impl NrSettings {
    /// Human-preferred 188 look (a): network 1, style 0; intensity 1, tone 1, structure 1,
    /// skin -1, autoMask 0, guides absent (registry dlss_sorceress_presets188.humanPreference).
    pub fn preferred_a() -> Self {
        Self { preset: 1, style: 0, intensity: 1.0, local_tone: 1.0, local_structure: 1.0, skin_structure: -1.0, auto_mask: 0, guides: false, motion: false, depth_inverted: true, reset_every_frame: true }
    }
    /// Human-preferred 188 look (b): network 0, style 0, same controls.
    pub fn preferred_b() -> Self {
        Self { preset: 0, ..Self::preferred_a() }
    }
    /// 165/179 showcase defaults (ngx_nr165.h): preset 2, style 0, intensity 1, tone .3,
    /// structure .7, skin .5, autoMask 1, host depth + zero motion vectors.
    pub fn showcase(depth_inverted: bool) -> Self {
        Self { preset: 2, style: 0, intensity: 1.0, local_tone: 0.3, local_structure: 0.7, skin_structure: 0.5, auto_mask: 1, guides: true, motion: false, depth_inverted, reset_every_frame: true }
    }
    pub fn by_name(name: &str, depth_inverted: bool) -> Option<Self> {
        match name {
            "188a" => Some(Self { depth_inverted, ..Self::preferred_a() }),
            "188b" => Some(Self { depth_inverted, ..Self::preferred_b() }),
            "165" => Some(Self::showcase(depth_inverted)),
            // 188a controls with host depth + original-encoding motion vectors (907 temporal path).
            "188a-mv" => Some(Self { guides: true, motion: true, depth_inverted, ..Self::preferred_a() }),
            _ => None,
        }
    }
    pub fn describe(&self) -> String {
        format!(
            "feature=18 DLSSNR (no SR/FG) preset={} style={} intensity={} tone={} structure={} skin={} automask={} guides={} depthInverted={} resetEveryFrame={}",
            self.preset, self.style, self.intensity, self.local_tone, self.local_structure, self.skin_structure, self.auto_mask,
            match (self.guides, self.motion) { (false, _) => "absent", (true, false) => "depthR32F+zeroMVecRG16F", (true, true) => "depthR32F+originalEncodingMVecRG16F(scale -W,-H)" }, self.depth_inverted as i32, self.reset_every_frame
        )
    }
}

/// The values of `DLSSNR.Hint.Render.Preset` (a CreateFeature parameter) as the
/// official `nvsdk_ngx_defs_dlssnr.h` declares them (`NVSDK_NGX_DLSSNR_Hint_Render_Preset_*`;
/// build.rs asserts every line against the pinned header when the SDK is built in). "Default lets
/// the SDK pick the preset"; a lettered preset pins a specific model. Which letters a given runtime
/// accepts is the runtime's answer at CreateFeature, not claimed here.
pub const NR_RENDER_PRESETS: [(&str, i32); 8] = [("DEFAULT", 0), ("A", 1), ("B", 2), ("C", 3), ("D", 4), ("E", 5), ("F", 6), ("G", 7)];
/// `DLSSNR.Style` values (an evaluation parameter, `unsigned int`; the header has no
/// enum). Range and names from the retained official RTX Remix integration
/// (artifacts/dlss-face175/official-source/rtx_dlss_neural_rendering.h: "0: Model A, 1: Model B,
/// 2: Model C").
pub const NR_STYLES: [(&str, u32); 3] = [("MODEL A", 0), ("MODEL B", 1), ("MODEL C", 2)];

/// Answer of one feature re-creation with NGX kept initialised
/// (`NrContext::begin_recreate`). Port of the retained official RTX Remix sequence
/// (`NGXNeuralRenderingContext::initialize`: wait for idle, `releaseNGXFeature`, create) without an
/// NGX Shutdown + Init in between. Times are measured on the recorder thread.
#[derive(Debug)]
pub struct Recreated {
    /// The new settings' CreateFeature.
    pub result: Result<()>,
    /// After a refusal: CreateFeature with the previous settings (None when the new ones were accepted).
    pub restore: Option<Result<()>>,
    /// Every executed evaluation finished on the GPU (Remix: waitForIdle).
    pub wait_ms: f64,
    /// NVSDK_NGX_D3D12_ReleaseFeature.
    pub release_ms: f64,
    /// CreateFeature recorded, executed and waited for.
    pub create_ms: f64,
    /// The restoring CreateFeature (0 without one).
    pub restore_ms: f64,
}

/// Dynamic search for the user's signed `nvngx_dlssnr.dll` (CPU only; builds without the SDK).
pub mod runtime_search;
/// dlsskeys step 3: one NGX owner per D3D12 device for DLSS SR and DLSS NR (CPU only; builds without the SDK).
pub mod owner;

#[cfg(all(windows, ngx_sdk))]
mod ffi;
#[cfg(all(windows, ngx_sdk))]
pub mod consts {
    include!(concat!(env!("OUT_DIR"), "/ngx_consts.rs"));
}
#[cfg(all(windows, ngx_sdk))]
mod context;
#[cfg(all(windows, ngx_sdk))]
mod dx12;
#[cfg(all(windows, ngx_sdk))]
mod vk;
#[cfg(all(windows, ngx_sdk))]
pub use context::{NrContext, NrTimings};
/// 911: instance / device extensions NGX feature 18 needs on a Vulkan adapter (official
/// discovery API), for hosts that create the Vulkan device themselves.
#[cfg(all(windows, ngx_sdk))]
pub fn vulkan_required_extensions(adapter: &wgpu::Adapter, runtime_dir: &std::path::Path) -> Result<(Vec<String>, Vec<String>)> {
    let hal = unsafe { adapter.as_hal::<wgpu::hal::api::Vulkan>() }.ok_or_else(|| NrError::Unavailable("adapter is not Vulkan".into()))?;
    vk::required_extensions(hal.shared_instance().raw_instance().handle(), hal.raw_physical_device(), runtime_dir)
}
/// A15: NGX's requirements for feature 18 with `runtime_dir` on a Vulkan adapter, before the device exists
/// (`NVSDK_NGX_VULKAN_GetFeatureRequirements`). `Ok(None)` when turned off (`D2R_NR_REQUIREMENTS=0`). A host that
/// gets [`runtime_search::Requirements::adapter_unsupported`] leaves NR off instead of adding the NGX extensions.
#[cfg(all(windows, ngx_sdk))]
pub fn vulkan_feature_requirements(adapter: &wgpu::Adapter, runtime_dir: &std::path::Path) -> Result<Option<runtime_search::Requirements>> {
    let hal = unsafe { adapter.as_hal::<wgpu::hal::api::Vulkan>() }.ok_or_else(|| NrError::Unavailable("adapter is not Vulkan".into()))?;
    Ok(vk::feature_requirements(hal.shared_instance().raw_instance().handle(), hal.raw_physical_device(), runtime_dir))
}

/// Camera matrices for the motion-vector pass, row-vector convention (clip = v * M), as
/// the original game and the map host store them: current inverse view-projection and the
/// previous frame's view-projection.
#[derive(Clone, Copy, Debug)]
pub struct MotionInput {
    pub inv_view_proj: [f32; 16],
    pub prev_view_proj: [f32; 16],
}

/// 911 per-evaluation CPU timings (see the SDK build for field meanings).
#[cfg(not(all(windows, ngx_sdk)))]
#[derive(Clone, Debug, Default)]
pub struct NrTimings {
    pub record_ms: Vec<f64>,
    pub wait_ms: Vec<f64>,
    pub submit_ms: Vec<f64>,
    pub encode_ms: Vec<f64>,
    pub submit_parts_ms: Vec<[f64; 3]>,
    pub frame_gpu_ms: Vec<(u64, f64)>,
}

/// Stub owner when the official NGX SDK is not built in.
#[cfg(not(all(windows, ngx_sdk)))]
pub struct NrContext {
    _never: std::convert::Infallible,
}
#[cfg(not(all(windows, ngx_sdk)))]
impl NrContext {
    pub fn new(_: &wgpu::Device, _: &wgpu::Queue, _: u32, _: u32, _: NrSettings, _: &Path, _: &Path) -> Result<Self> {
        Err(NrError::Unavailable("built without D2R_NGX_SDK (tools/ngx-nr/fetch_ngx_sdk.py) or not windows-msvc".into()))
    }
    pub fn encode_inputs(&mut self, _: &mut wgpu::CommandEncoder, _: &wgpu::Texture, _: Option<&wgpu::TextureView>, _: Option<MotionInput>) {
        match self._never {}
    }
    pub fn submit_frame<I: IntoIterator<Item = wgpu::CommandBuffer>>(&mut self, _: &wgpu::Queue, _: I, _: Option<wgpu::CommandBuffer>) -> Result<()> {
        match self._never {}
    }
    pub fn evaluate(&mut self, _: &wgpu::Queue) -> Result<()> {
        match self._never {}
    }
    pub fn input(&self) -> &wgpu::Texture {
        match self._never {}
    }
    pub fn motion_attachment(&self) -> Option<&wgpu::TextureView> {
        match self._never {}
    }
    pub fn output(&self) -> &wgpu::Texture {
        match self._never {}
    }
    pub fn report(&self) -> String {
        match self._never {}
    }
    pub fn gpu_ms(&self) -> Vec<f64> {
        match self._never {}
    }
    pub fn timings(&self) -> NrTimings {
        match self._never {}
    }
    pub fn backend(&self) -> &'static str {
        match self._never {}
    }
    pub fn evaluations(&self) -> u64 {
        match self._never {}
    }
    pub fn settings(&self) -> &NrSettings {
        match self._never {}
    }
    pub fn begin_recreate(&mut self, _: NrSettings) -> Result<()> {
        match self._never {}
    }
    pub fn poll_recreate(&mut self) -> Option<Recreated> {
        match self._never {}
    }
    pub fn recreating(&self) -> bool {
        match self._never {}
    }

    pub fn reset_history(&mut self) {
        match self._never {}
    }
}

/// Stub: no NGX loader built in.
#[cfg(not(all(windows, ngx_sdk)))]
pub fn vulkan_required_extensions(_: &wgpu::Adapter, _: &Path) -> Result<(Vec<String>, Vec<String>)> {
    Err(NrError::Unavailable("built without D2R_NGX_SDK (tools/ngx-nr/fetch_ngx_sdk.py) or not windows-msvc".into()))
}

/// Stub: no NGX loader built in.
#[cfg(not(all(windows, ngx_sdk)))]
pub fn vulkan_feature_requirements(_: &wgpu::Adapter, _: &Path) -> Result<Option<runtime_search::Requirements>> {
    Err(NrError::Unavailable("built without D2R_NGX_SDK (tools/ngx-nr/fetch_ngx_sdk.py) or not windows-msvc".into()))
}

/// True when this build carries the official NGX loader.
pub const fn built_with_ngx() -> bool {
    cfg!(all(windows, ngx_sdk))
}
