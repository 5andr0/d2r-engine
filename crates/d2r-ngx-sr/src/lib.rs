//! Optional Windows D3D12 owner for DLSS Super Resolution (NGX feature 1, the game's own
//! `nvngx_dlss.dll`: the user's own signed copy in the exe folder or the installed game folder) on a wgpu device.
//!
//! This is the original game's DLSS path:
//! raw NGX, feature SuperSampling, create flags IsHDR | MVLowRes | MVJittered | DepthInverted,
//! modes Quality / Balanced / Performance / Ultra Quality, 32-phase Halton(2,3) jitter passed as
//! (jx, -jy), MV scale -(renderW, renderH), exposure texture bound, pre-exposure 0 (-> 1.0).
//! It is independent of DLSS Neural Rendering (crate d2r-ngx-nr, feature 18).
//!
//! Interop: the NGX create / evaluate commands are recorded into own D3D12 command lists and
//! executed on wgpu's `ID3D12CommandQueue` between two wgpu submits. Every raw barrier returns
//! each texture to the state wgpu's tracker holds for it (`SrState`), so no wgpu state is
//! invalidated. The caller submits its wgpu work that writes the inputs BEFORE `evaluate` and
//! submits work that reads the output AFTER it.
use std::fmt;

#[derive(Debug)]
pub enum SrError {
    /// NGX SDK not built in (no D2R_NGX_SDK), non-DX12 backend, or SR not available.
    Unavailable(String),
    Ngx { call: &'static str, code: u32 },
    Backend(String),
}
impl fmt::Display for SrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SrError::Unavailable(s) => write!(f, "DLSS SR unavailable: {s}"),
            SrError::Ngx { call, code } => write!(f, "NGX {call} failed: 0x{code:08X}"),
            SrError::Backend(s) => write!(f, "DLSS SR backend: {s}"),
        }
    }
}
impl std::error::Error for SrError {}
pub type Result<T> = std::result::Result<T, SrError>;

/// The original SR menu maps 2 to Quality, 3 to Balanced, 4 to Performance and 6 to Ultra Quality.
/// Ultra Performance is selected by size alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SrMode {
    Quality,
    Balanced,
    Performance,
    UltraPerformance,
    UltraQuality,
}
impl SrMode {
    pub const ALL: [SrMode; 5] = [SrMode::Quality, SrMode::Balanced, SrMode::Performance, SrMode::UltraPerformance, SrMode::UltraQuality];
    pub fn from_name(s: &str) -> Option<Self> {
        Some(match s.to_ascii_lowercase().as_str() {
            "quality" | "q" => SrMode::Quality,
            "balanced" | "b" => SrMode::Balanced,
            "performance" | "perf" | "p" => SrMode::Performance,
            "ultraperformance" | "ultra-performance" | "up" => SrMode::UltraPerformance,
            "ultraquality" | "ultra-quality" | "uq" => SrMode::UltraQuality,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            SrMode::Quality => "quality",
            SrMode::Balanced => "balanced",
            SrMode::Performance => "performance",
            SrMode::UltraPerformance => "ultra-performance",
            SrMode::UltraQuality => "ultra-quality",
        }
    }
}

/// Halton radical inverse.
pub fn halton(mut index: u32, base: u32) -> f32 {
    let (mut f, mut r) = (1.0f64, 0.0f64);
    while index > 0 {
        f /= base as f64;
        r += f * (index % base) as f64;
        index /= base;
    }
    r as f32
}

/// The original 32-phase DLSS jitter table in render pixels, (x, y) pairs (STATIC). The values are Halton(n+1, 2) - 0.5
/// and Halton(n+1, 3) - 0.5 rounded to 5 decimals (max
/// difference 5.0e-6, CPU test below); the stored bits are used, not the formula.
pub const ORIGINAL_JITTER_BITS: [u32; 64] = [
    0x00000000, 0xBE2AAB8A, 0xBE800000, 0x3E2AAB8A, 0x3E800000, 0xBEC71C97, 0xBEC00000, 0xBD6392E2,
    0x3E000000, 0x3E8E392E, 0xBE000000, 0xBE8E392E, 0x3EC00000, 0x3D6392E2, 0xBEE00000, 0x3EC71C97,
    0x3D800000, 0xBEED0918, 0xBE400000, 0xBE04BDBA, 0x3EA00000, 0x3E5096BC, 0xBEA00000, 0xBEB425AF,
    0x3E400000, 0xBC97B741, 0xBD800000, 0x3EA12EC7, 0x3EE00000, 0xBE76848C, 0xBEF00000, 0x3DBD9FD3,
    0x3D000000, 0x3EDA137F, 0xBE600000, 0xBEDA137F, 0x3E900000, 0xBDBD9FD3, 0xBEB00000, 0x3E76848C,
    0x3E200000, 0xBEA12EC7, 0xBDC00000, 0x3C97B741, 0x3ED00000, 0x3EB425AF, 0xBED00000, 0xBE5096BC,
    0x3DC00000, 0x3E04BDBA, 0xBE200000, 0x3EED0918, 0x3EB00000, 0xBEF9AD43, 0xBE900000, 0xBE1E0610,
    0x3E600000, 0x3E374E66, 0xBD000000, 0xBEC0C9DA, 0x3EF00000, 0xBD30FCF8, 0xBEF800A8, 0x3E948A9C,
];

/// DLSS jitter uses `table[frame & 31]`. The original passes (jx, -jy) to NGX.
/// Whether frame n uses index n or n-1 is UNRESOLVED.
pub fn halton_jitter(frame: u64) -> (f32, f32) {
    let i = (frame & 31) as usize;
    (f32::from_bits(ORIGINAL_JITTER_BITS[2 * i]), f32::from_bits(ORIGINAL_JITTER_BITS[2 * i + 1]))
}

/// The original creates SR with IsHDR | MVLowRes | MVJittered | DepthInverted (= 0xF).
/// It leaves AutoExposure unset.
pub const ORIGINAL_CREATE_FLAGS: i32 = 0xF;

/// Result of the official optimal-settings query (NGX_DLSS_GET_OPTIMAL_SETTINGS logic).
#[derive(Clone, Debug)]
pub struct Optimal {
    pub mode: SrMode,
    pub out_w: u32,
    pub out_h: u32,
    pub render_w: u32,
    pub render_h: u32,
    pub min_w: u32,
    pub min_h: u32,
    pub max_w: u32,
    pub max_h: u32,
    pub sharpness: f32,
    pub result: u32,
}
impl Optimal {
    pub fn line(&self) -> String {
        format!(
            "optimal {} {}x{} -> render {}x{} (min {}x{}, max {}x{}) sharpness {} result=0x{:X}",
            self.mode.name(), self.out_w, self.out_h, self.render_w, self.render_h, self.min_w, self.min_h, self.max_w, self.max_h, self.sharpness, self.result
        )
    }
}

/// Feature creation parameters.
#[derive(Clone, Copy, Debug)]
pub struct CreateSpec {
    pub render_w: u32,
    pub render_h: u32,
    pub out_w: u32,
    pub out_h: u32,
    pub mode: SrMode,
    pub flags: i32,
}

/// Per-evaluation parameters.
#[derive(Clone, Copy, Debug)]
pub struct EvalInput {
    /// Jitter in render pixels as passed to NGX (the original passes (jx, -jy)).
    pub jitter: (f32, f32),
    /// MV scale (the original: -(renderW, renderH) on (cur - prev) UV vectors).
    pub mv_scale: (f32, f32),
    pub reset: bool,
    pub sharpness: f32,
    /// Render subrect actually used this frame (<= created render size).
    pub render_w: u32,
    pub render_h: u32,
    /// DLSS.Pre.Exposure (original leaves 0 -> the helper passes 1.0).
    pub pre_exposure: f32,
}

/// The wgpu tracker state of an SR texture at the point where the NGX list runs; every raw
/// barrier returns the texture to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SrState {
    CopyDst,
    CopySrc,
    /// STORAGE (UAV).
    Storage,
    RenderTarget,
    /// TEXTURE_BINDING (pixel + non-pixel shader resource).
    Resource,
}

/// Textures for one evaluation, each with its wgpu tracker state.
pub struct SrTextures<'a> {
    pub color: (&'a wgpu::Texture, SrState),
    pub depth: (&'a wgpu::Texture, SrState),
    pub mvec: (&'a wgpu::Texture, SrState),
    pub exposure: Option<(&'a wgpu::Texture, SrState)>,
    pub output: (&'a wgpu::Texture, SrState),
}

#[cfg(all(windows, ngx_sdk))]
mod ffi;
#[cfg(all(windows, ngx_sdk))]
pub mod consts {
    include!(concat!(env!("OUT_DIR"), "/ngx_sr_consts.rs"));
}
#[cfg(all(windows, ngx_sdk))]
mod dx12;
#[cfg(all(windows, ngx_sdk))]
pub use dx12::{loaded_runtime, preflight, Preflight, SrFeature, SrNgx};

/// Stub owner when the official NGX SDK is not built in.
#[cfg(not(all(windows, ngx_sdk)))]
pub struct SrNgx {
    _never: std::convert::Infallible,
}
#[cfg(not(all(windows, ngx_sdk)))]
pub struct SrFeature {
    _never: std::convert::Infallible,
}
#[cfg(not(all(windows, ngx_sdk)))]
impl SrNgx {
    pub fn new(_: &wgpu::Device, _: &wgpu::Queue, _: &[std::path::PathBuf], _: &std::path::Path) -> Result<Self> {
        Err(SrError::Unavailable("built without D2R_NGX_SDK (or not windows-msvc)".into()))
    }
}
#[cfg(not(all(windows, ngx_sdk)))]
#[allow(clippy::unused_self)]
impl SrNgx {
    pub fn second_init_code(&self, _: &[std::path::PathBuf], _: &std::path::Path) -> u32 {
        match self._never {}
    }
    pub fn take_log(&mut self) -> Vec<String> {
        match self._never {}
    }
    pub fn capability(&self) -> Vec<String> {
        match self._never {}
    }
    pub fn available(&self) -> bool {
        match self._never {}
    }
    pub fn optimal(&self, _: SrMode, _: u32, _: u32) -> Optimal {
        match self._never {}
    }
    pub fn create(&mut self, _: CreateSpec) -> Result<SrFeature> {
        match self._never {}
    }
    pub fn evaluate(&mut self, _: &SrFeature, _: &SrTextures, _: &EvalInput) -> Result<u64> {
        match self._never {}
    }
    pub fn take_gpu_ms(&mut self) -> Vec<f64> {
        match self._never {}
    }
    pub fn drain_gpu_ms(&mut self) -> Vec<f64> {
        match self._never {}
    }
    pub fn release(&mut self, _: SrFeature) -> u32 {
        match self._never {}
    }
}
#[cfg(not(all(windows, ngx_sdk)))]
#[derive(Clone, Debug)]
pub struct Preflight {
    pub adapter: String,
    pub log: Vec<String>,
    pub capability: Vec<String>,
    pub available: bool,
    pub optimal: Option<Optimal>,
}
#[cfg(not(all(windows, ngx_sdk)))]
pub fn preflight(_: &[std::path::PathBuf], _: &std::path::Path, _: SrMode, _: (u32, u32)) -> Result<Preflight> {
    Err(SrError::Unavailable("built without D2R_NGX_SDK (or not windows-msvc)".into()))
}
#[cfg(not(all(windows, ngx_sdk)))]
pub fn loaded_runtime() -> Option<(String, String)> {
    None
}

/// SR runtime file name (NGX feature 1). Never copied into the repository or a package.
pub const SR_DLL: &str = "nvngx_dlss.dll";

/// Where the SR runtime search looks (1162 runtime search, same order as the NR runtime search
/// `d2r_ngx_nr::runtime_search`: explicit, exe folder, then installed locations). The 907 SDK cache
/// of the NR search is NOT a source here: the default is the game's own runtime (original asset rule).
#[derive(Clone, Debug, Default)]
pub struct SrSources {
    /// `D2R_DLSS_SR_RUNTIME` (folder or the DLL): no fallback when it holds no valid DLL.
    pub explicit: Option<(std::path::PathBuf, String)>,
    /// The folder of the running exe (alpha users put their own signed DLL here).
    pub exe_dir: Option<std::path::PathBuf>,
    /// `D2R_GAME_DIR`, then the default install folder.
    pub game_dirs: Vec<(std::path::PathBuf, String)>,
}

impl SrSources {
    pub fn system() -> Self {
        let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(std::path::PathBuf::from);
        let mut game_dirs = Vec::new();
        if let Some(d) = var("D2R_GAME_DIR") {
            game_dirs.push((d, "D2R_GAME_DIR".to_string()));
        }
        game_dirs.push((std::path::PathBuf::from(GAME_INSTALL_DIR), "game install folder".to_string()));
        Self {
            explicit: var("D2R_DLSS_SR_RUNTIME").map(|p| (p, "D2R_DLSS_SR_RUNTIME".to_string())),
            exe_dir: std::env::current_exe().ok().and_then(|e| e.parent().map(std::path::Path::to_path_buf)),
            game_dirs,
        }
    }
}

/// Default install folder of the game.
pub const GAME_INSTALL_DIR: &str = r"C:\Program Files (x86)\Diablo II Resurrected";

/// Outcome of [`find_runtime`].
#[derive(Clone, Debug, Default)]
pub struct SrRuntimeReport {
    /// (DLL path, source, file version).
    pub selected: Option<(std::path::PathBuf, String, String)>,
    /// Files found but refused: (path, source, reason).
    pub rejected: Vec<(std::path::PathBuf, String, String)>,
    pub explicit_error: Option<String>,
}

impl SrRuntimeReport {
    /// The folder NGX gets (PathListInfo).
    pub fn folder(&self) -> Option<std::path::PathBuf> {
        self.selected.as_ref().and_then(|(p, _, _)| p.parent().map(std::path::Path::to_path_buf))
    }
    /// The console line ("found in exe folder" etc.).
    pub fn line(&self) -> String {
        match (&self.selected, &self.explicit_error) {
            (Some((p, src, v)), _) => format!("1162 DLSS SR runtime: {} version {v} (found in {src})", p.display()),
            (None, Some(e)) => format!("1162 DLSS SR runtime: none ({e})"),
            (None, None) => format!("1162 DLSS SR runtime: none ({SR_DLL} not found: D2R_DLSS_SR_RUNTIME, exe folder, D2R_GAME_DIR and the game install folder searched)"),
        }
    }
}

/// Finds a signed NVIDIA `nvngx_dlss.dll` (Authenticode, signer per the given inspector, checked as a
/// file, never loaded here): the explicit location only if given, else the exe folder, else the
/// game folders; the first valid file wins.
pub fn find_runtime(src: &SrSources, insp: &dyn d2r_ngx_nr::runtime_search::Inspector) -> SrRuntimeReport {
    let mut rep = SrRuntimeReport::default();
    let check = |dll: std::path::PathBuf, source: &str, rep: &mut SrRuntimeReport| -> bool {
        if !dll.is_file() {
            return false;
        }
        match insp.inspect(&dll) {
            Ok((v, _)) => {
                rep.selected = Some((dll, source.to_string(), v.to_string()));
                true
            }
            Err(why) => {
                rep.rejected.push((dll, source.to_string(), why));
                false
            }
        }
    };
    if let Some((p, source)) = &src.explicit {
        let dll = if p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(SR_DLL)) { p.clone() } else { p.join(SR_DLL) };
        if !check(dll, source, &mut rep) {
            let why = rep.rejected.last().map(|r| r.2.clone()).unwrap_or_else(|| format!("no {SR_DLL}"));
            rep.explicit_error = Some(format!("{source} {}: {why}", p.display()));
        }
        return rep;
    }
    let dirs = src.exe_dir.iter().map(|d| (d.clone(), "exe folder".to_string())).chain(src.game_dirs.iter().cloned());
    for (dir, source) in dirs {
        if check(dir.join(SR_DLL), &source, &mut rep) {
            break;
        }
    }
    rep
}

/// SR inspector: a valid Authenticode signature (WinVerifyTrust, the NR search's check) whose signer
/// subject equals "NVIDIA Corporation" ignoring ASCII case. HOST POLICY: the game's own 2.3.5.0 runtime is
/// signed by "Nvidia Corporation" (DigiCert SHA2 Assured ID Code Signing CA, 2021 certificate; host
/// test `game_runtime_is_nvidia_signed`), which the NR rule (exact case) refuses.
pub struct SrInspector;
impl d2r_ngx_nr::runtime_search::Inspector for SrInspector {
    fn inspect(&self, dll: &std::path::Path) -> std::result::Result<(d2r_ngx_nr::runtime_search::FileVersion, String), String> {
        use d2r_ngx_nr::runtime_search as rs;
        let signer = rs::authenticode_signer(dll)?;
        if !signer.eq_ignore_ascii_case(rs::SIGNER) {
            return Err(format!("signed by {signer:?}, not {:?}", rs::SIGNER));
        }
        Ok((rs::file_version(dll)?, signer))
    }
}

/// The SR runtime of this machine: [`find_runtime`] with the system sources and [`SrInspector`].
pub fn system_runtime() -> SrRuntimeReport {
    let rep = find_runtime(&SrSources::system(), &SrInspector);
    // dlsskeys step 3: the device's one NGX Init names this folder too (DLSS NR may initialise first).
    if let Some(d) = rep.folder() {
        d2r_ngx_nr::owner::register_dirs(&[d]);
    }
    rep
}

/// The selected runtime folder, if any (probe).
pub fn game_runtime_dir() -> Option<std::path::PathBuf> {
    system_runtime().folder()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn halton_first_phases_match_reference_table() {
        // First two reference table entries: (0, -0.1667), (-0.25, 0.1667).
        let (x0, y0) = halton_jitter(0);
        let (x1, y1) = halton_jitter(1);
        assert!(x0.abs() < 1e-6 && (y0 + 0.16667).abs() < 1e-4, "{x0} {y0}");
        assert!((x1 + 0.25).abs() < 1e-6 && (y1 - 0.16667).abs() < 1e-4, "{x1} {y1}");
        assert_eq!(halton_jitter(32), halton_jitter(0));
        for f in 0..32u64 {
            let (x, y) = halton_jitter(f);
            let i = f as u32 + 1;
            assert!((x - (halton(i, 2) - 0.5)).abs() < 6e-6 && (y - (halton(i, 3) - 0.5)).abs() < 6e-6, "phase {f}: {x} {y}");
        }
    }
    struct Fake;
    impl d2r_ngx_nr::runtime_search::Inspector for Fake {
        fn inspect(&self, dll: &std::path::Path) -> std::result::Result<(d2r_ngx_nr::runtime_search::FileVersion, String), String> {
            let s = std::fs::read_to_string(dll).map_err(|e| e.to_string())?;
            match s.split_once(' ') {
                Some(("NVIDIA", v)) => Ok((v.trim().parse()?, d2r_ngx_nr::runtime_search::SIGNER.into())),
                _ => Err("no valid Authenticode signature (fixture)".into()),
            }
        }
    }
    fn tmp(name: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("d2r-sr-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }
    fn put(p: &std::path::Path, body: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }
    #[test]
    fn runtime_exe_folder_precedes_game_folder_unsigned_skipped() {
        let t = tmp("order");
        let (exe, game) = (t.join("bin"), t.join("game"));
        put(&game.join(SR_DLL), "NVIDIA 2.3.5.0");
        let src = SrSources { exe_dir: Some(exe.clone()), game_dirs: vec![(game.clone(), "game install folder".into())], ..SrSources::default() };
        // No DLL in the exe folder: the game's own runtime.
        let rep = find_runtime(&src, &Fake);
        assert_eq!(rep.selected.as_ref().unwrap().1, "game install folder");
        assert_eq!(rep.folder().unwrap(), game);
        // A signed copy in the exe folder wins, and the console line names the source.
        put(&exe.join(SR_DLL), "NVIDIA 310.9.16.0");
        let rep = find_runtime(&src, &Fake);
        assert_eq!(rep.selected.as_ref().unwrap().1, "exe folder");
        assert!(rep.line().contains("version 310.9.16.0 (found in exe folder)"), "{}", rep.line());
        // An unsigned exe-folder copy is refused (reason kept) and the game folder is next.
        put(&exe.join(SR_DLL), "MZ not signed");
        let rep = find_runtime(&src, &Fake);
        assert_eq!(rep.selected.as_ref().unwrap().1, "game install folder");
        assert_eq!(rep.rejected.len(), 1);
        assert!(rep.rejected[0].1 == "exe folder" && rep.rejected[0].2.contains("no valid Authenticode"), "{:?}", rep.rejected);
        // Explicit location: no fallback.
        let rep = find_runtime(&SrSources { explicit: Some((exe.clone(), "D2R_DLSS_SR_RUNTIME".into())), ..src.clone() }, &Fake);
        assert!(rep.selected.is_none() && rep.line().contains("none (D2R_DLSS_SR_RUNTIME "), "{}", rep.line());
        let _ = std::fs::remove_dir_all(&t);
    }
    /// Verify the game's signed SR runtime with the real Windows inspector.
    #[cfg(windows)]
    #[test]
    #[ignore = "requires D2R_SR_TEST_SIGNED_RUNTIME pointing to the absolute path of NVIDIA-signed nvngx_dlss.dll 2.3.5.0"]
    fn game_runtime_is_nvidia_signed() {
        let dll = std::env::var_os("D2R_SR_TEST_SIGNED_RUNTIME")
            .map(std::path::PathBuf::from)
            .expect("set D2R_SR_TEST_SIGNED_RUNTIME to the absolute path of nvngx_dlss.dll");
        assert!(dll.is_absolute() && dll.is_file(), "D2R_SR_TEST_SIGNED_RUNTIME must name an existing file by absolute path");
        assert!(dll.file_name().is_some_and(|name| name.eq_ignore_ascii_case(SR_DLL)), "expected {SR_DLL}");
        let r = d2r_ngx_nr::runtime_search::Inspector::inspect(&SrInspector, &dll);
        assert!(r.is_ok(), "{r:?}");
        let (version, signer) = r.unwrap();
        assert!(signer.eq_ignore_ascii_case(d2r_ngx_nr::runtime_search::SIGNER), "unexpected signer {signer:?}");
        assert_eq!(version.to_string(), "2.3.5.0");
        println!("host game runtime: {dll:?} version {version} signer {signer:?}");
    }
    #[test]
    fn mode_names_round_trip() {
        for m in SrMode::ALL {
            assert_eq!(SrMode::from_name(m.name()), Some(m));
        }
    }
}
