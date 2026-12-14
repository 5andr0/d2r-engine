//! Find the user's own signed NVIDIA DLSS Neural Rendering runtime (`nvngx_dlssnr.dll`).
//!
//! The viewer package does not ship the DLL. NGX loads it from a folder we hand over in
//! `NVSDK_NGX_FeatureCommonInfo::PathListInfo`; this module finds that folder. Nothing is ever
//! copied, renamed or loaded here: candidates are inspected as files (Authenticode signature and
//! version resource) and the chosen DLL's own folder is passed to NGX unchanged.
//!
//! Search order:
//! 1. `--nr-runtime <dir|dll>` (explicit; when it does not hold a valid DLL, NR is unavailable,
//!    no other location is tried),
//! 2. `D2R_DLSS_NR_RUNTIME` (explicit, same rule),
//! 3. the executable's folder,
//! 4. the 907 SDK cache `%USERPROFILE%\.cache\d2r-ngx-sdk\907\runtime`,
//!    (3 and 4: the first valid one wins),
//! 5. installed games and apps; among all valid ones the highest file version wins:
//!    Steam libraries (registry `InstallPath`/`SteamPath`, `steamapps\libraryfolders.vdf`, every
//!    `steamapps\common\*`), Epic manifests (`%ProgramData%\Epic\EpicGamesLauncher\Data\Manifests\*.item`),
//!    `InstallLocation` of the uninstall registry (Battle.net, EA, Ubisoft, ... and GOG), GOG's own
//!    `GOG.com\Games\*\path`, and NVIDIA's NGX model folder (`%ProgramData%\NVIDIA\NGX\models`; it
//!    only counts when it holds a file named `nvngx_dlssnr.dll`).
//!
//! The installed search runs in two phases.
//! - Phase A, known locations: the known relative paths of games that ship the DLL (in every
//!   installed root), NVIDIA's NGX model folder and the display driver's own store
//!   (`%SystemRoot%\System32\DriverStore\FileRepository\nv_disp*`). When any of them holds a valid
//!   DLL, the search stops there; no folder walk.
//! - Phase B, full walk (fallback): only when phase A finds nothing, when a full walk is requested
//!   (`D2R_NR_RESCAN=1`, `D2R_NR_FULL_WALK=1`) or when the viewer needs more candidates because every
//!   known one was refused by NGX (out of date). Each installed root is searched to a bounded depth
//!   with a bounded number of folders (no drive scan, junctions and symlinks are not followed); the
//!   roots are walked on parallel threads and the result does not depend on their timing. The
//!   report names the slowest roots.
//!
//! Every valid DLL found is a candidate (highest file version first). The installed search
//! result is cached in `%LOCALAPPDATA%\D2RVS\cache\ngx-runtime.json`; the cache is used while the set
//! of installed roots (and driver store folders) is unchanged and the selected file keeps its path,
//! size and modification time. The same file remembers NGX's verdict per display driver
//! ([`record_create`]): the runtime that worked is tried first next time; one NGX refused as out of
//! date with this driver is not tried again until the driver or the file changes.
//!
//! A candidate must carry a valid Authenticode signature (WinVerifyTrust, no revocation network
//! lookups) whose signer subject is `NVIDIA Corporation`. PE/ABI compatibility with our NGX loader
//! is not judged here: NGX Init/Capability/CreateFeature report it.
//!
//! Test overrides (never set by the viewer): `D2R_NR_TEST_STEAM_ROOT=<dir>` replaces every source
//! after the explicit ones by that single Steam root (exe folder, SDK cache, registry, Epic, GOG and
//! NGX are skipped); `D2R_NR_RUNTIME_CACHE=<file>` moves the cache file; `D2R_NR_RESCAN=1` ignores
//! the cache; `D2R_NR_FULL_WALK=1` walks every root even when a known location holds a valid DLL.
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};

pub const DLL: &str = "nvngx_dlssnr.dll";
/// Required Authenticode signer subject (simple display name of the signing certificate).
pub const SIGNER: &str = "NVIDIA Corporation";
const CACHE_SCHEMA: u64 = 1;
/// Folder depth below an installed game root (Hogwarts Legacy's copy is 8 folders deep).
const GAME_DEPTH: usize = 10;
const NGX_DEPTH: usize = 6;
const ROOT_DIR_BUDGET: usize = 25_000;
const TOTAL_DIR_BUDGET: usize = 400_000;
const MAX_CONFIG_BYTES: u64 = 4 << 20;
/// Parallel walker threads (folder enumeration is I/O bound).
const WALK_THREADS: usize = 8;
/// `NVSDK_NGX_Result_FAIL_OutOfDate` = `NVSDK_NGX_Result_Fail | 12` (`nvsdk_ngx_defs.h`, SDK 310.9):
/// "the feature or application was compiled with a newer Driver or feature library than is
/// currently installed".
pub const NGX_OUT_OF_DATE: u32 = 0xBAD0_000C;
pub const NGX_SUCCESS: u32 = 0x1;
/// `NVSDK_NGX_Result_FAIL_FeatureNotSupported` = `Fail | 1`: "not supported by the current system,
/// hardware, and/or graphics API".
pub const NGX_NOT_SUPPORTED: u32 = 0xBAD0_0001;
/// `NVSDK_NGX_Result_FAIL_UnableToInitializeFeature` = `Fail | 11`: "could not be initialized, likely
/// because the library for that feature could not be found".
pub const NGX_UNABLE_TO_INITIALIZE: u32 = 0xBAD0_000B;

/// NGX result `code` in words a user understands (SDK 310.9 header meanings); `None` for codes
/// without a plain explanation here.
pub fn ngx_result_words(code: u32) -> Option<&'static str> {
    Some(match code {
        NGX_SUCCESS => "success",
        NGX_NOT_SUPPORTED => "NGX FeatureNotSupported: not supported by the current system, hardware and/or graphics API",
        NGX_UNABLE_TO_INITIALIZE => "the DLSS Neural Rendering file could not be used (NGX could not initialize the feature)",
        NGX_OUT_OF_DATE => "the NVIDIA display driver is too old for this DLSS Neural Rendering file",
        0xBAD0_0002 => "graphics platform error",
        0xBAD0_0005 => "invalid parameter",
        0xBAD0_0007 => "NGX was not initialized",
        _ => return None,
    })
}

/// NGX refused the snippet (`nvngx_<feature>.dll`) of `feature` for the GPU architecture: (architecture
/// the file needs, architecture of the GPU), from the NGX callback log. NGX logs each feature's checks
/// after a line naming it (`Feature <name>, ...`), and the refusal as
/// `NGXValidateSnippetMetaData: error: snippet is using newer GPU arch <need> > <have>` (hex).
pub fn arch_refusal(callback_log: &str, feature: &str) -> Option<(u32, u32)> {
    let mut current = String::new();
    for line in callback_log.lines() {
        if let Some(at) = line.find("Feature ") {
            let name: String = line[at + 8..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            // "... is disqualified. Feature is not available." names no feature.
            if !name.is_empty() && name != "is" {
                current = name;
            }
        }
        let Some(at) = line.find("snippet is using newer GPU arch ") else { continue };
        if !current.eq_ignore_ascii_case(feature) {
            continue;
        }
        let rest = &line[at + "snippet is using newer GPU arch ".len()..];
        let mut parts = rest.split('>').map(|p| p.trim().trim_start_matches("0x").trim_start_matches("0X"));
        let (Some(need), Some(have)) = (parts.next(), parts.next()) else { continue };
        let have: String = have.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
        if let (Ok(n), Ok(h)) = (u32::from_str_radix(need, 16), u32::from_str_radix(&have, 16)) {
            return Some((n, h));
        }
    }
    None
}

/// A15: `NVSDK_NGX_Feature_Support_Result` bits of `NVSDK_NGX_FeatureRequirement::FeatureSupported` (nvsdk_ngx_defs.h,
/// checked in build.rs); 0 = supported.
pub const NGX_SUPPORT_CHECK_NOT_PRESENT: u32 = 1;
pub const NGX_SUPPORT_DRIVER_UNSUPPORTED: u32 = 2;
pub const NGX_SUPPORT_ADAPTER_UNSUPPORTED: u32 = 4;
pub const NGX_SUPPORT_OS_BELOW_MINIMUM: u32 = 8;
pub const NGX_SUPPORT_NOT_IMPLEMENTED: u32 = 16;

/// A15: the `FeatureSupported` bits in words ("supported" for 0).
pub fn support_words(bits: u32) -> String {
    if bits == 0 {
        return "supported".into();
    }
    let mut w: Vec<String> = [
        (NGX_SUPPORT_CHECK_NOT_PRESENT, "no support check present"),
        (NGX_SUPPORT_DRIVER_UNSUPPORTED, "driver version unsupported"),
        (NGX_SUPPORT_ADAPTER_UNSUPPORTED, "graphics card unsupported"),
        (NGX_SUPPORT_OS_BELOW_MINIMUM, "OS version below the minimum"),
        (NGX_SUPPORT_NOT_IMPLEMENTED, "not implemented"),
    ]
    .iter()
    .filter(|(b, _)| bits & b != 0)
    .map(|(_, s)| s.to_string())
    .collect();
    let known = NGX_SUPPORT_CHECK_NOT_PRESENT | NGX_SUPPORT_DRIVER_UNSUPPORTED | NGX_SUPPORT_ADAPTER_UNSUPPORTED | NGX_SUPPORT_OS_BELOW_MINIMUM | NGX_SUPPORT_NOT_IMPLEMENTED;
    if bits & !known != 0 {
        w.push(format!("other bits 0x{:X}", bits & !known));
    }
    w.join(", ")
}

/// A15: names of NvAPI `NV_GPU_ARCHITECTURE_ID` values (NVAPI reference, `_NV_GPU_ARCHITECTURE_ID`); only the values
/// confirmed there for the DLSS NR cases (the RTX 3090 reports 0x170, the RTX 5080 0x1B0).
pub fn gpu_arch_name(id: u32) -> Option<&'static str> {
    Some(match id {
        0x170 => "Ampere, GA100 family",
        0x190 => "Ada, AD100 family",
        0x1B0 => "Blackwell, GB200 family",
        _ => return None,
    })
}

/// A15: an architecture id for messages: `0x1B0 (Blackwell, GB200 family)`, `0x0` for "not reported".
pub fn gpu_arch_text(id: u32) -> String {
    match (id, gpu_arch_name(id)) {
        (0, _) => "not reported".into(),
        (_, Some(n)) => format!("0x{id:X} ({n})"),
        (_, None) => format!("0x{id:X}"),
    }
}

/// A15: NGX's answer to the pre-Init requirements query (`NVSDK_NGX_D3D12_GetFeatureRequirements`) for DLSSNR with one
/// runtime folder; the NR owner writes it to `nr.log` as [`Requirements::log_line`].
#[derive(Clone, Debug, PartialEq)]
pub struct Requirements {
    /// The query's NGX result; the other fields are valid only for `NGX_SUCCESS` (header rule).
    pub result: u32,
    pub feature_supported: u32,
    pub min_arch: u32,
    pub min_os: String,
}

const REQUIREMENTS_PREFIX: &str = "requirements DLSSNR result=";

impl Requirements {
    pub fn log_line(&self) -> String {
        format!(
            "{REQUIREMENTS_PREFIX}0x{:08X} FeatureSupported=0x{:X} MinHWArchitecture=0x{:X} MinOSVersion={}",
            self.result, self.feature_supported, self.min_arch, self.min_os
        )
    }
    /// NGX's own verdict that this graphics card cannot run the feature with this runtime.
    pub fn adapter_unsupported(&self) -> bool {
        self.result == NGX_SUCCESS && self.feature_supported & NGX_SUPPORT_ADAPTER_UNSUPPORTED != 0
    }
    /// The query's line in the viewer's `nr.log` (the last one written).
    pub fn from_log(nr_log: &str) -> Option<Self> {
        let line = nr_log.lines().rev().find_map(|l| l.trim_start().strip_prefix(REQUIREMENTS_PREFIX))?;
        let hex = |k: &str| -> Option<u32> {
            let v = line.split_whitespace().find_map(|w| w.strip_prefix(k))?;
            u32::from_str_radix(v.trim_start_matches("0x"), 16).ok()
        };
        let result = u32::from_str_radix(line.split_whitespace().next()?.trim_start_matches("0x"), 16).ok()?;
        Some(Requirements {
            result,
            feature_supported: hex("FeatureSupported=")?,
            min_arch: hex("MinHWArchitecture=")?,
            min_os: line.split_once("MinOSVersion=").map(|(_, v)| v.trim().to_string()).unwrap_or_default(),
        })
    }
}

/// `DLSSNR.FeatureInitResult` from the viewer's `nr.log` (`query DLSSNR.FeatureInitResult=<i32>`).
pub fn feature_init_result(nr_log: &str) -> Option<u32> {
    let v = nr_log.lines().find_map(|l| l.trim().strip_prefix("query DLSSNR.FeatureInitResult="))?;
    let v: i64 = v.split_whitespace().next()?.parse().ok()?;
    Some(v as i32 as u32)
}
/// Relative paths of installed games known to ship the DLL (checked before the bounded walk).
const KNOWN: &[&str] = &[
    "Engine/Plugins/Runtime/Nvidia/StreamlineCore/Binaries/ThirdParty/Win64", // Hogwarts Legacy
    "data/streamline",                                                       // NBA 2K27
    "win64",                                                                 // War Thunder
    "Engine/Binaries/Win64r/Streamline",                                     // Where Winds Meet
];

/// File version from the PE version resource (`VS_FIXEDFILEINFO`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct FileVersion(pub [u16; 4]);
impl fmt::Display for FileVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d] = self.0;
        write!(f, "{a}.{b}.{c}.{d}")
    }
}
impl std::str::FromStr for FileVersion {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let p: Vec<u16> = s.split(['.', ',']).map(|x| x.trim().parse::<u16>().map_err(|e| format!("version {s:?}: {e}"))).collect::<Result<_, _>>()?;
        match p.as_slice() {
            [a, b, c, d] => Ok(Self([*a, *b, *c, *d])),
            _ => Err(format!("version {s:?}: expected a.b.c.d")),
        }
    }
}

/// Signature/version check of one candidate file. The viewer uses [`SystemInspector`]; CPU tests
/// inject fakes for unsigned fixture files.
pub trait Inspector {
    /// `Ok((version, signer))` only for a file with a valid Authenticode signature by [`SIGNER`].
    fn inspect(&self, dll: &Path) -> Result<(FileVersion, String), String>;
}

/// The raw checks for other runtime searches (SR 1162 applies its own signer rule).
pub use sys::{authenticode_signer, file_version};

/// WinVerifyTrust + signer subject + version resource (Windows); never loads the file.
pub struct SystemInspector;
impl Inspector for SystemInspector {
    fn inspect(&self, dll: &Path) -> Result<(FileVersion, String), String> {
        let signer = sys::authenticode_signer(dll)?;
        if signer != SIGNER {
            return Err(format!("signed by {signer:?}, not {SIGNER:?}"));
        }
        Ok((sys::file_version(dll)?, signer))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    /// The DLL itself; NGX gets its parent folder.
    pub path: PathBuf,
    pub source: String,
    pub version: FileVersion,
    pub signer: String,
    pub size: u64,
    pub mtime: u64,
}
impl Candidate {
    pub fn folder(&self) -> &Path {
        self.path.parent().unwrap_or(Path::new("."))
    }
    fn to_json(&self) -> Value {
        json!({"path": self.path, "source": self.source, "version": self.version.to_string(), "signer": self.signer, "size": self.size, "mtime": self.mtime})
    }
    fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            path: PathBuf::from(v["path"].as_str()?),
            source: v["source"].as_str()?.into(),
            version: v["version"].as_str()?.parse().ok()?,
            signer: v["signer"].as_str()?.into(),
            size: v["size"].as_u64()?,
            mtime: v["mtime"].as_u64()?,
        })
    }
}

/// Where to look. [`Sources::system`] reads the machine; tests build their own.
#[derive(Clone, Debug, Default)]
pub struct Sources {
    pub explicit: Option<(PathBuf, String)>,
    pub exe_dir: Option<PathBuf>,
    pub sdk_cache: Option<PathBuf>,
    pub steam_roots: Vec<PathBuf>,
    pub epic_manifests: Option<PathBuf>,
    /// (display name, install folder) from the uninstall registry and GOG.
    pub installed: Vec<(String, PathBuf)>,
    pub ngx_models: Option<PathBuf>,
    /// The display driver's store folders (`FileRepository\nv_disp*`), checked for
    /// the DLL directly (phase A, no walk).
    pub driver_store: Vec<PathBuf>,
    pub cache_file: Option<PathBuf>,
    pub rescan: bool,
    /// Walk every installed root even when a known location holds a valid DLL (phase B always).
    pub full_walk: bool,
    /// Skip the explicit, exe-folder and SDK-cache sources (the viewer's widening search after
    /// every known candidate was refused).
    pub installed_only: bool,
}

impl Sources {
    /// The viewer's sources: `explicit` is `--nr-runtime`.
    pub fn system(explicit: Option<PathBuf>) -> Self {
        let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        let explicit = explicit.map(|p| (p, "--nr-runtime".to_string())).or_else(|| var("D2R_DLSS_NR_RUNTIME").map(|p| (p, "D2R_DLSS_NR_RUNTIME".into())));
        let rescan = std::env::var("D2R_NR_RESCAN").is_ok_and(|v| v == "1");
        let full_walk = rescan || std::env::var("D2R_NR_FULL_WALK").is_ok_and(|v| v == "1");
        let cache_file = var("D2R_NR_RUNTIME_CACHE").or_else(|| var("LOCALAPPDATA").map(|l| l.join(r"D2RES\cache\ngx-runtime.json")));
        if let Some(root) = var("D2R_NR_TEST_STEAM_ROOT") {
            return Self { explicit, steam_roots: vec![root], cache_file, rescan, full_walk, ..Self::default() };
        }
        let program_data = var("ProgramData").unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
        Self {
            explicit,
            exe_dir: std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)),
            sdk_cache: var("USERPROFILE").map(|u| u.join(r".cache\d2r-ngx-sdk\907\runtime")),
            steam_roots: sys::steam_roots(),
            epic_manifests: Some(program_data.join(r"Epic\EpicGamesLauncher\Data\Manifests")),
            installed: sys::installed_apps(),
            ngx_models: Some(program_data.join(r"NVIDIA\NGX\models")),
            driver_store: sys::driver_store_dirs(),
            cache_file,
            rescan,
            full_walk,
            installed_only: false,
        }
    }
}

/// Outcome of [`search`].
#[derive(Debug, Default)]
pub struct Report {
    pub selected: Option<Candidate>,
    /// Every valid DLL of this search, highest file version first (`selected` is
    /// the first). The viewer falls back along this list when NGX refuses one as out of date.
    pub candidates: Vec<Candidate>,
    /// "known locations", "full walk", "cached (<walk>)" or "not needed" (explicit/exe/SDK).
    pub walk: String,
    /// The slowest walked roots: (root, folders, ms), slowest first (at most 8).
    pub slow_roots: Vec<(String, usize, f64)>,
    /// Driver store folders checked for the DLL (phase A).
    pub driver_store_checked: usize,
    /// Candidate files that were found but refused, with the reason.
    pub rejected: Vec<(PathBuf, String, String)>,
    /// Set when an explicit location was given and holds no valid DLL (no fallback).
    pub explicit_error: Option<String>,
    pub installed_roots: usize,
    pub dirs_visited: usize,
    pub budget_exhausted: Vec<String>,
    /// "hit", "miss (<why>)", "off" or "written"/"write failed: ..".
    pub cache: String,
    pub ms: f64,
}

impl Report {
    /// The single status line the viewer prints.
    pub fn line(&self) -> String {
        match (&self.selected, &self.explicit_error) {
            (Some(c), _) => format!("921 DLSS NR runtime: {} version {} (found in {})", c.path.display(), c.version, c.source),
            (None, Some(e)) => format!("921 DLSS NR runtime: none ({e})"),
            (None, None) => format!("921 DLSS NR runtime: none ({} not found: --nr-runtime, D2R_DLSS_NR_RUNTIME, exe folder, SDK cache and {} installed roots searched)", DLL, self.installed_roots),
        }
    }
    pub fn to_json(&self) -> Value {
        json!({
            "selected": self.selected.as_ref().map(Candidate::to_json),
            "candidates": self.candidates.iter().map(Candidate::to_json).collect::<Vec<_>>(),
            "rejected": self.rejected.iter().map(|(p, s, why)| json!({"path": p, "source": s, "reason": why})).collect::<Vec<_>>(),
            "explicit_error": self.explicit_error,
            "installed_roots": self.installed_roots,
            "dirs_visited": self.dirs_visited,
            "walk": self.walk,
            "slow_roots": self.slow_roots.iter().map(|(r, n, ms)| json!({"root": r, "folders": n, "ms": ms})).collect::<Vec<_>>(),
            "driver_store_checked": self.driver_store_checked,
            "budget_exhausted": self.budget_exhausted,
            "cache": self.cache,
            "ms": self.ms,
        })
    }

    /// The search-cost line (B11 item 3): what the time went into.
    pub fn cost_line(&self) -> String {
        let slow: Vec<String> = self.slow_roots.iter().take(3).map(|(r, n, ms)| format!("{r} {n} folders {ms:.0} ms")).collect();
        format!(
            "921 DLSS NR runtime search: {} installed roots, {} folders, walk {}, {} candidate(s), cache {}, {:.0} ms{}",
            self.installed_roots,
            self.dirs_visited,
            self.walk,
            self.candidates.len(),
            self.cache,
            self.ms,
            if slow.is_empty() { String::new() } else { format!("; slowest roots: {}", slow.join(", ")) }
        )
    }
}

fn metadata(path: &Path) -> Option<(u64, u64)> {
    let m = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    let mtime = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs();
    Some((m.len(), mtime))
}

/// Signature verdicts of earlier runs (path, size, mtime -> version, signer): verifying the
/// 266 MB runtime takes ~1.4 s, so an unchanged file is not hashed again.
#[derive(Default)]
struct Verified(Vec<Candidate>);
impl Verified {
    fn load(cache: Option<&Value>) -> Self {
        Self(cache.and_then(|v| v["verified"].as_array()).map(|a| a.iter().filter_map(Candidate::from_json).collect()).unwrap_or_default())
    }
    fn get(&self, path: &Path, size: u64, mtime: u64) -> Option<&Candidate> {
        self.0.iter().find(|c| key(&c.path) == key(path) && c.size == size && c.mtime == mtime)
    }
    fn put(&mut self, c: &Candidate) {
        self.0.retain(|o| key(&o.path) != key(&c.path));
        self.0.push(c.clone());
    }
}

fn check(path: &Path, source: &str, insp: &dyn Inspector, rep: &mut Report, verified: &mut Verified) -> Option<Candidate> {
    let Some((size, mtime)) = metadata(path) else {
        rep.rejected.push((path.into(), source.into(), "not a readable file".into()));
        return None;
    };
    if let Some(c) = verified.get(path, size, mtime) {
        return Some(Candidate { source: source.into(), ..c.clone() });
    }
    match insp.inspect(path) {
        Ok((version, signer)) => {
            let c = Candidate { path: path.into(), source: source.into(), version, signer, size, mtime };
            verified.put(&c);
            Some(c)
        }
        Err(why) => {
            rep.rejected.push((path.into(), source.into(), why));
            None
        }
    }
}

/// A directory or the DLL itself.
fn dll_in(p: &Path) -> PathBuf {
    if p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(DLL)) { p.into() } else { p.join(DLL) }
}

/// Runs the search (see the module documentation).
pub fn search(src: &Sources, insp: &dyn Inspector) -> Report {
    let t0 = Instant::now();
    let mut rep = Report { cache: "off".into(), walk: "not needed".into(), ..Report::default() };
    let cache: Option<Value> = if src.rescan {
        None
    } else {
        src.cache_file.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice::<Value>(&b).ok()).filter(|v| v["schema"].as_u64() == Some(CACHE_SCHEMA))
    };
    let mut verified = Verified::load(cache.as_ref());
    // (fingerprint, candidates, folders visited, walk) when the installed roots were searched this run.
    let mut installed: Option<(String, Vec<Candidate>, usize, String)> = None;
    'search: {
        if !src.installed_only {
            if let Some((p, source)) = &src.explicit {
                let dll = dll_in(p);
                match check(&dll, source, insp, &mut rep, &mut verified) {
                    Some(c) => rep.selected = Some(c),
                    None => rep.explicit_error = Some(format!("{source} {}: {}", p.display(), rep.rejected.last().map(|r| r.2.as_str()).unwrap_or("rejected"))),
                }
                rep.candidates = rep.selected.iter().cloned().collect();
                break 'search;
            }
            for (dir, source) in [(&src.exe_dir, "exe folder"), (&src.sdk_cache, "907 SDK cache")] {
                if let Some(dll) = dir.as_ref().map(|d| d.join(DLL)).filter(|d| d.is_file()) {
                    if let Some(c) = check(&dll, source, insp, &mut rep, &mut verified) {
                        rep.candidates = vec![c.clone()];
                        rep.selected = Some(c);
                        break 'search;
                    }
                }
            }
        }
        let roots = installed_roots(src);
        rep.installed_roots = roots.len();
        let fingerprint = fingerprint(&roots, &src.driver_store);
        if src.cache_file.is_some() {
            rep.cache = match (&cache, src.rescan) {
                (_, true) => "miss (rescan requested)".into(),
                (None, _) => "miss (no cache file)".into(),
                (Some(v), _) => match cached_selection(v, &fingerprint, src.full_walk) {
                    Ok((sel, cands, walk)) => {
                        let tag = |c: Candidate| Candidate { source: format!("{}, cached", c.source), ..c };
                        rep.selected = sel.map(tag);
                        rep.candidates = cands.into_iter().map(tag).collect();
                        rep.walk = format!("cached ({walk})");
                        rep.cache = "hit".into();
                        break 'search;
                    }
                    Err(why) => format!("miss ({why})"),
                },
            };
        }
        // Phase A: known relative paths, NVIDIA's NGX model folder (small, walked) and the driver store.
        let mut found: Vec<(PathBuf, String)> = Vec::new();
        let mut known_hit = vec![false; roots.len()];
        for (i, r) in roots.iter().enumerate() {
            if r.walk_in_phase_a {
                let t = Instant::now();
                let (h, visited, exhausted) = walk(&r.dir, r.depth, ROOT_DIR_BUDGET);
                rep.dirs_visited += visited;
                rep.slow_roots.push((r.dir.display().to_string(), visited, t.elapsed().as_secs_f64() * 1e3));
                if exhausted {
                    rep.budget_exhausted.push(r.dir.display().to_string());
                }
                known_hit[i] = true; // never walked again in phase B
                found.extend(h.into_iter().map(|h| (h, r.source.clone())));
                continue;
            }
            let hits: Vec<PathBuf> = KNOWN.iter().map(|k| r.dir.join(k).join(DLL)).filter(|d| d.is_file()).collect();
            known_hit[i] = !hits.is_empty();
            found.extend(hits.into_iter().map(|h| (h, r.source.clone())));
        }
        for d in &src.driver_store {
            rep.driver_store_checked += 1;
            let dll = d.join(DLL);
            if dll.is_file() {
                found.push((dll, format!("NVIDIA driver store {}", d.display())));
            }
        }
        let mut cands = validate(found, insp, &mut rep, &mut verified);
        let walk_kind = if cands.is_empty() || src.full_walk {
            // Phase B: every root without a known hit, walked in parallel (fallback).
            let to_walk: Vec<&Root> = roots.iter().zip(&known_hit).filter(|(_, k)| !**k).map(|(r, _)| r).collect();
            let mut found: Vec<(PathBuf, String)> = Vec::new();
            for (r, (hits, visited, exhausted, ms)) in to_walk.iter().zip(walk_roots(&to_walk)) {
                rep.dirs_visited += visited;
                rep.slow_roots.push((r.dir.display().to_string(), visited, ms));
                if exhausted {
                    rep.budget_exhausted.push(r.dir.display().to_string());
                }
                found.extend(hits.into_iter().map(|h| (h, r.source.clone())));
            }
            cands.extend(validate(found, insp, &mut rep, &mut verified));
            "full walk"
        } else {
            "known locations"
        };
        sort_candidates(&mut cands);
        rep.slow_roots.sort_by(|a, b| b.2.total_cmp(&a.2));
        rep.slow_roots.truncate(8);
        rep.selected = cands.first().cloned();
        rep.candidates = cands.clone();
        rep.walk = walk_kind.into();
        installed = Some((fingerprint, cands, rep.dirs_visited, walk_kind.into()));
    }
    if let Some(file) = &src.cache_file {
        let mut body = cache.clone().unwrap_or_else(|| json!({}));
        body["schema"] = json!(CACHE_SCHEMA);
        body["verified"] = json!(verified.0.iter().map(Candidate::to_json).collect::<Vec<_>>());
        if let Some((fp, cands, dirs, walk)) = &installed {
            body["fingerprint"] = json!(fp);
            body["selected"] = json!(cands.first().map(Candidate::to_json));
            body["candidates"] = json!(cands.iter().map(Candidate::to_json).collect::<Vec<_>>());
            body["walk"] = json!(walk);
            body["rejected"] = rep.to_json()["rejected"].clone();
            body["roots"] = json!(rep.installed_roots);
            body["dirs_visited"] = json!(dirs);
        }
        if cache.as_ref() != Some(&body) {
            let write = file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(file, serde_json::to_vec_pretty(&body).unwrap_or_default()));
            rep.cache = match write {
                Ok(()) => format!("{}; written", rep.cache),
                Err(e) => format!("{}; write failed: {e}", rep.cache),
            };
        }
    }
    rep.ms = t0.elapsed().as_secs_f64() * 1e3;
    // dlsskeys step 3: the device's one NGX Init names this folder too (DLSS SR may initialise first).
    if let Some(c) = &rep.selected {
        crate::owner::register_dirs(&[c.folder().to_path_buf()]);
    }
    rep
}

/// Valid candidates among `found` (each path once).
fn validate(found: Vec<(PathBuf, String)>, insp: &dyn Inspector, rep: &mut Report, verified: &mut Verified) -> Vec<Candidate> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (dll, source) in found {
        if seen.insert(key(&dll)) {
            if let Some(c) = check(&dll, &source, insp, rep, verified) {
                out.push(c);
            }
        }
    }
    out
}

/// Highest file version first; equal versions keep their discovery order; one entry per path.
fn sort_candidates(c: &mut Vec<Candidate>) {
    let mut seen = BTreeSet::new();
    c.retain(|x| seen.insert(key(&x.path)));
    c.sort_by(|a, b| b.version.cmp(&a.version));
}

/// Walks `roots` on up to [`WALK_THREADS`] threads: per root (hits, folders, budget exhausted, ms),
/// in the order of `roots`. Hits do not depend on thread timing unless the total budget runs out.
fn walk_roots(roots: &[&Root]) -> Vec<(Vec<PathBuf>, usize, bool, f64)> {
    let next = AtomicUsize::new(0);
    let total = AtomicUsize::new(0);
    let out: Mutex<Vec<(Vec<PathBuf>, usize, bool, f64)>> = Mutex::new(vec![Default::default(); roots.len()]);
    std::thread::scope(|s| {
        for _ in 0..WALK_THREADS.min(roots.len()) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                let Some(r) = roots.get(i) else { break };
                let t = Instant::now();
                let budget = ROOT_DIR_BUDGET.min(TOTAL_DIR_BUDGET.saturating_sub(total.load(Ordering::SeqCst)));
                let (h, visited, exhausted) = walk(&r.dir, r.depth, budget);
                total.fetch_add(visited, Ordering::SeqCst);
                let ms = t.elapsed().as_secs_f64() * 1e3;
                if let Ok(mut o) = out.lock() {
                    o[i] = (h, visited, exhausted, ms);
                }
            });
        }
    });
    out.into_inner().unwrap_or_else(|p| p.into_inner())
}

/// Cached installed-search result (selected, candidates, walk), valid for this set of roots while
/// the selected file is unchanged. A cached known-locations result does not answer a full walk.
fn cached_selection(v: &Value, fingerprint: &str, full_walk: bool) -> Result<(Option<Candidate>, Vec<Candidate>, String), String> {
    if v["fingerprint"].is_null() {
        return Err("no installed search cached".into());
    }
    if v["fingerprint"].as_str() != Some(fingerprint) {
        return Err("installed roots changed".into());
    }
    // Caches written before nrfallback always walked everything.
    let walk = v["walk"].as_str().unwrap_or("full walk").to_string();
    if full_walk && walk != "full walk" {
        return Err("full walk requested".into());
    }
    if v["selected"].is_null() {
        return Ok((None, vec![], walk));
    }
    let c = Candidate::from_json(&v["selected"]).ok_or("cache entry malformed")?;
    match metadata(&c.path) {
        Some((size, mtime)) if size == c.size && mtime == c.mtime => {}
        Some(_) => return Err(format!("{} changed (size or mtime)", c.path.display())),
        None => return Err(format!("{} gone", c.path.display())),
    }
    let unchanged = |x: &Candidate| metadata(&x.path).is_some_and(|(s, m)| s == x.size && m == x.mtime);
    let mut cands: Vec<Candidate> = v["candidates"].as_array().map(|a| a.iter().filter_map(Candidate::from_json).filter(unchanged).collect()).unwrap_or_default();
    if !cands.iter().any(|x| key(&x.path) == key(&c.path)) {
        cands.insert(0, c.clone());
    }
    sort_candidates(&mut cands);
    Ok((Some(c), cands, walk))
}

/// Stable FNV-1a 64 of the sorted root list and driver store folders.
fn fingerprint(roots: &[Root], driver_store: &[PathBuf]) -> String {
    let mut keys: Vec<String> = roots.iter().map(|r| key(&r.dir)).chain(driver_store.iter().map(|d| format!("driver store {}", key(d)))).collect();
    keys.sort();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in keys.join("\n").bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
    format!("{h:016x}/{}", keys.len())
}

/// NGX's CreateFeature verdict for one runtime file under one display driver
/// (cache key "create_results").
#[derive(Clone, Debug, PartialEq)]
pub struct CreateResult {
    pub path: PathBuf,
    pub size: u64,
    pub mtime: u64,
    /// The adapter's driver version string (wgpu `AdapterInfo::driver`, e.g. `32.0.16.1088`).
    pub driver: String,
    pub code: u32,
    /// B12: NGX refused the file for this graphics card (its callback log): the adapter
    /// ([`adapter_key`]), the GPU architecture the file needs and the one the card reports.
    pub arch: Option<ArchVerdict>,
}

/// B12: NGX's GPU-architecture refusal of one file on one adapter (remembered with the driver).
#[derive(Clone, Debug, PartialEq)]
pub struct ArchVerdict {
    pub adapter: String,
    pub need: u32,
    pub have: u32,
}

/// B12: the adapter part of an architecture verdict's key (`vendor:device name`, from wgpu
/// `AdapterInfo`).
pub fn adapter_key(vendor: u32, device: u32, name: &str) -> String {
    format!("{vendor:04x}:{device:04x} {}", name.trim())
}

/// The remembered CreateFeature verdicts of `cache_file` (empty when there is none).
pub fn create_results(cache_file: &Path) -> Vec<CreateResult> {
    let Some(v) = std::fs::read(cache_file).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return vec![] };
    v["create_results"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|r| {
                    Some(CreateResult {
                        path: PathBuf::from(r["path"].as_str()?),
                        size: r["size"].as_u64()?,
                        mtime: r["mtime"].as_u64()?,
                        driver: r["driver"].as_str()?.into(),
                        code: u32::try_from(r["code"].as_u64()?).ok()?,
                        arch: r["arch"].as_object().and_then(|a| {
                            Some(ArchVerdict {
                                adapter: a.get("adapter")?.as_str()?.into(),
                                need: u32::try_from(a.get("need")?.as_u64()?).ok()?,
                                have: u32::try_from(a.get("have")?.as_u64()?).ok()?,
                            })
                        }),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Remembers NGX's CreateFeature result for `c` under `driver` (replaces an earlier verdict for the
/// same file and driver; other keys of the cache file are kept).
pub fn record_create(cache_file: &Path, c: &Candidate, driver: &str, code: u32) -> Result<(), String> {
    record_create_arch(cache_file, c, driver, code, None)
}

/// [`record_create`] with NGX's GPU-architecture refusal (B12): later starts on the same adapter
/// and driver skip the file without calling Create.
pub fn record_create_arch(cache_file: &Path, c: &Candidate, driver: &str, code: u32, arch: Option<&ArchVerdict>) -> Result<(), String> {
    let mut body = std::fs::read(cache_file).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).filter(Value::is_object).unwrap_or_else(|| json!({"schema": CACHE_SCHEMA}));
    let mut rows: Vec<Value> = body["create_results"].as_array().cloned().unwrap_or_default();
    rows.retain(|r| !(r["path"].as_str().is_some_and(|p| key(Path::new(p)) == key(&c.path)) && r["driver"].as_str() == Some(driver)));
    let mut row = json!({"path": c.path, "size": c.size, "mtime": c.mtime, "version": c.version.to_string(), "driver": driver, "code": code});
    if let Some(a) = arch {
        row["arch"] = json!({"adapter": a.adapter, "need": a.need, "have": a.have});
    }
    rows.push(row);
    body["create_results"] = json!(rows);
    cache_file.parent().map_or(Ok(()), std::fs::create_dir_all).map_err(|e| e.to_string())?;
    std::fs::write(cache_file, serde_json::to_vec_pretty(&body).unwrap_or_default()).map_err(|e| e.to_string())
}

/// The order in which the viewer hands candidates to NGX under `driver`, and the candidates it
/// skips. `cands` is highest version first. The runtime that worked before with this driver comes
/// first; one NGX refused as out of date with this driver (same file) is skipped, and so is one NGX
/// refused for the GPU architecture of this adapter with this driver (B12; the verdict is returned).
pub fn try_order(cands: &[Candidate], results: &[CreateResult], driver: &str, adapter: &str) -> (Vec<Candidate>, Vec<(Candidate, u32, Option<ArchVerdict>)>) {
    let verdict = |c: &Candidate| results.iter().rev().find(|r| key(&r.path) == key(&c.path) && r.size == c.size && r.mtime == c.mtime && r.driver == driver);
    let (mut order, mut rest, mut skipped) = (Vec::new(), Vec::new(), Vec::new());
    for c in cands {
        match verdict(c) {
            Some(r) if r.arch.as_ref().is_some_and(|a| a.adapter == adapter) => skipped.push((c.clone(), r.code, r.arch.clone())),
            Some(r) if r.code == NGX_SUCCESS => order.push(c.clone()),
            Some(r) if r.code == NGX_OUT_OF_DATE => skipped.push((c.clone(), NGX_OUT_OF_DATE, None)),
            _ => rest.push(c.clone()),
        }
    }
    order.extend(rest);
    (order, skipped)
}

/// After NGX refused version `failed` as out of date: the remaining candidates, lower versions
/// first (next lower first), then any higher ones.
pub fn after_out_of_date(rest: Vec<Candidate>, failed: FileVersion) -> Vec<Candidate> {
    let (mut lower, mut higher): (Vec<Candidate>, Vec<Candidate>) = rest.into_iter().partition(|c| c.version < failed);
    lower.sort_by(|a, b| b.version.cmp(&a.version));
    higher.sort_by(|a, b| b.version.cmp(&a.version));
    lower.extend(higher);
    lower
}

/// NVIDIA's public driver version from the Windows display driver version (`32.0.16.1088` ->
/// `610.88`: the last digit of the third field and the four digits of the fourth).
pub fn nvidia_driver_version(windows_version: &str) -> Option<String> {
    let p: Vec<u32> = windows_version.trim().split('.').map(|x| x.parse::<u32>().ok()).collect::<Option<_>>()?;
    let [_, _, c, d] = p.as_slice() else { return None };
    if *d > 9999 {
        return None;
    }
    let n = (c % 10) * 10000 + d;
    Some(format!("{}.{:02}", n / 100, n % 100))
}

fn key(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

#[derive(Debug)]
struct Root {
    dir: PathBuf,
    source: String,
    depth: usize,
    /// NVIDIA's NGX model folder: small, walked in phase A.
    walk_in_phase_a: bool,
}

/// Install folders too broad to walk (whole drives, system and user folders, launcher roots).
fn too_broad(dir: &Path) -> bool {
    let k = key(dir);
    let parts: Vec<&str> = k.split('\\').filter(|s| !s.is_empty()).collect();
    if parts.len() <= 1 {
        return true;
    }
    let tail = parts[1..].join("\\");
    let broad = ["windows", "program files", "program files (x86)", "programdata", "users", "program files\\common files", "program files (x86)\\common files"];
    broad.contains(&tail.as_str()) || (parts.len() == 3 && parts[1] == "users")
}

fn installed_roots(src: &Sources) -> Vec<Root> {
    let mut roots: Vec<Root> = Vec::new();
    let mut steam_libs: Vec<PathBuf> = Vec::new();
    for s in &src.steam_roots {
        steam_libs.push(s.clone());
        for vdf in [s.join(r"steamapps\libraryfolders.vdf"), s.join(r"config\libraryfolders.vdf")] {
            if let Ok(text) = read_small(&vdf) {
                steam_libs.extend(vdf_library_paths(&text).into_iter().map(PathBuf::from));
            }
        }
    }
    let mut seen_libs = BTreeSet::new();
    for lib in steam_libs {
        if !seen_libs.insert(key(&lib)) {
            continue;
        }
        let common = lib.join(r"steamapps\common");
        let Ok(rd) = std::fs::read_dir(&common) else { continue };
        let mut games: Vec<PathBuf> = rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect();
        games.sort();
        for g in games {
            let name = g.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            roots.push(Root { source: format!("Steam library {} ({name})", lib.display()), dir: g, depth: GAME_DEPTH, walk_in_phase_a: false });
        }
    }
    if let Some(dir) = &src.epic_manifests {
        if let Ok(rd) = std::fs::read_dir(dir) {
            let mut items: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("item"))).collect();
            items.sort();
            for item in items {
                let Ok(text) = read_small(&item) else { continue };
                let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
                if let Some(loc) = v["InstallLocation"].as_str().filter(|s| !s.is_empty()) {
                    let name = v["DisplayName"].as_str().unwrap_or("?");
                    roots.push(Root { dir: PathBuf::from(loc), source: format!("Epic manifest {} ({name})", item.display()), depth: GAME_DEPTH, walk_in_phase_a: false });
                }
            }
        }
    }
    for (name, dir) in &src.installed {
        roots.push(Root { dir: dir.clone(), source: format!("installed app {name}"), depth: GAME_DEPTH, walk_in_phase_a: false });
    }
    if let Some(ngx) = &src.ngx_models {
        roots.push(Root { dir: ngx.clone(), source: "NVIDIA NGX models".into(), depth: NGX_DEPTH, walk_in_phase_a: true });
    }
    // Existing, not too broad, unique; a root inside an earlier root is covered by it, and a
    // root that contains another root (e.g. the Steam folder itself) is dropped.
    let mut out: Vec<Root> = Vec::new();
    for r in roots {
        if !r.dir.is_dir() || too_broad(&r.dir) {
            continue;
        }
        let k = key(&r.dir);
        let inside = |a: &str, b: &str| a == b || a.starts_with(&format!("{b}\\"));
        if out.iter().any(|o| inside(&k, &key(&o.dir))) {
            continue;
        }
        let contains_other = out.iter().any(|o| inside(&key(&o.dir), &k));
        if contains_other && !r.source.starts_with("NVIDIA NGX") {
            continue;
        }
        out.push(r);
    }
    out
}

fn read_small(p: &Path) -> Result<String, String> {
    let m = std::fs::metadata(p).map_err(|e| e.to_string())?;
    if m.len() > MAX_CONFIG_BYTES {
        return Err("too large".into());
    }
    let b = std::fs::read(p).map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&b).trim_start_matches('\u{feff}').to_string())
}

/// Library folders of a Steam `libraryfolders.vdf`: `"path" "<dir>"` entries (current format)
/// and numeric keys with a folder value (old format).
pub fn vdf_library_paths(text: &str) -> Vec<String> {
    let mut tokens: Vec<Option<String>> = Vec::new(); // None = brace
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' => {
                let mut s = String::new();
                while let Some(c) = it.next() {
                    match c {
                        '\\' => match it.next() {
                            Some('n') => s.push('\n'),
                            Some('t') => s.push('\t'),
                            Some(o) => s.push(o),
                            None => break,
                        },
                        '"' => break,
                        o => s.push(o),
                    }
                }
                tokens.push(Some(s));
            }
            '{' | '}' => tokens.push(None),
            '/' if it.peek() == Some(&'/') => {
                for c in it.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for w in tokens.windows(2) {
        if let [Some(k), Some(v)] = w {
            let old = k.chars().all(|c| c.is_ascii_digit()) && v.len() > 2 && v.as_bytes()[1] == b':';
            if k.eq_ignore_ascii_case("path") || old {
                out.push(v.clone());
            }
        }
    }
    out
}

/// Bounded breadth-first search for the DLL: (hits, folders visited, budget exhausted).
fn walk(root: &Path, max_depth: usize, budget: usize) -> (Vec<PathBuf>, usize, bool) {
    let mut hits = Vec::new();
    let mut queue = std::collections::VecDeque::from([(root.to_path_buf(), 0usize)]);
    let mut visited = 0usize;
    while let Some((dir, depth)) = queue.pop_front() {
        if visited >= budget {
            return (hits, visited, true);
        }
        visited += 1;
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut subdirs = Vec::new();
        for e in rd.flatten() {
            let Ok(t) = e.file_type() else { continue };
            if t.is_symlink() {
                continue; // symlinks and junctions are not followed
            }
            if t.is_file() && e.file_name().to_string_lossy().eq_ignore_ascii_case(DLL) {
                hits.push(e.path());
            } else if t.is_dir() && depth < max_depth {
                subdirs.push(e.path());
            }
        }
        subdirs.sort();
        queue.extend(subdirs.into_iter().map(|d| (d, depth + 1)));
    }
    (hits, visited, false)
}

#[cfg(windows)]
mod sys {
    use super::FileVersion;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use windows::core::{GUID, PCWSTR, PWSTR};
    use windows::Win32::Foundation::{ERROR_SUCCESS, HANDLE, HWND, INVALID_HANDLE_VALUE};
    use windows::Win32::Security::Cryptography::{CertGetNameStringW, CERT_NAME_SIMPLE_DISPLAY_TYPE};
    use windows::Win32::Security::WinTrust::*;
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO};
    use windows::Win32::System::Registry::*;

    fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
        s.encode_wide().chain(Some(0)).collect()
    }

    /// Signer subject of a file with a valid Authenticode signature (WinVerifyTrust,
    /// WINTRUST_ACTION_GENERIC_VERIFY_V2, no UI, no revocation network lookups).
    pub fn authenticode_signer(path: &Path) -> Result<String, String> {
        let pw = wide(path.as_os_str());
        let mut file = WINTRUST_FILE_INFO { cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32, pcwszFilePath: PCWSTR(pw.as_ptr()), ..Default::default() };
        let mut data = WINTRUST_DATA {
            cbStruct: size_of::<WINTRUST_DATA>() as u32,
            dwUIChoice: WTD_UI_NONE,
            fdwRevocationChecks: WTD_REVOKE_NONE,
            dwUnionChoice: WTD_CHOICE_FILE,
            Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
            dwStateAction: WTD_STATEACTION_VERIFY,
            dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_DISABLE_MD2_MD4,
            ..Default::default()
        };
        let mut action: GUID = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        let hwnd = HWND(INVALID_HANDLE_VALUE.0);
        // SAFETY: data/file/pw outlive both calls; the state is closed below.
        let status = unsafe { WinVerifyTrust(hwnd, &mut action, (&mut data as *mut WINTRUST_DATA).cast()) };
        let result = if status != 0 {
            Err(format!("no valid Authenticode signature (WinVerifyTrust 0x{:08X})", status as u32))
        } else {
            // SAFETY: the state data is valid until WTD_STATEACTION_CLOSE.
            unsafe {
                let prov = WTHelperProvDataFromStateData(data.hWVTStateData);
                let sgnr = if prov.is_null() { std::ptr::null_mut() } else { WTHelperGetProvSignerFromChain(prov, 0, false, 0) };
                if sgnr.is_null() || (*sgnr).csCertChain == 0 || (*sgnr).pasCertChain.is_null() {
                    Err("signature valid but no signer certificate".to_string())
                } else {
                    let cert = (*(*sgnr).pasCertChain).pCert;
                    let mut buf = [0u16; 512];
                    let n = CertGetNameStringW(cert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, Some(&mut buf)) as usize;
                    Ok(String::from_utf16_lossy(&buf[..n.saturating_sub(1)]))
                }
            }
        };
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        // SAFETY: closes the state opened above.
        unsafe { WinVerifyTrust(hwnd, &mut action, (&mut data as *mut WINTRUST_DATA).cast()) };
        let _ = HANDLE::default();
        result
    }

    pub fn file_version(path: &Path) -> Result<FileVersion, String> {
        let pw = wide(path.as_os_str());
        // SAFETY: buffer sized by GetFileVersionInfoSizeW; VerQueryValueW points into it.
        unsafe {
            let n = GetFileVersionInfoSizeW(PCWSTR(pw.as_ptr()), None);
            if n == 0 {
                return Err("no version resource".into());
            }
            let mut buf = vec![0u8; n as usize];
            GetFileVersionInfoW(PCWSTR(pw.as_ptr()), None, n, buf.as_mut_ptr().cast()).map_err(|e| format!("GetFileVersionInfoW: {e}"))?;
            let mut p = std::ptr::null_mut();
            let mut len = 0u32;
            let root = wide(std::ffi::OsStr::new("\\"));
            if !VerQueryValueW(buf.as_ptr().cast(), PCWSTR(root.as_ptr()), &mut p, &mut len).as_bool() || (len as usize) < size_of::<VS_FIXEDFILEINFO>() {
                return Err("no fixed file info".into());
            }
            let f = &*(p as *const VS_FIXEDFILEINFO);
            if f.dwSignature != 0xFEEF04BD {
                return Err("bad fixed file info signature".into());
            }
            Ok(FileVersion([(f.dwFileVersionMS >> 16) as u16, f.dwFileVersionMS as u16, (f.dwFileVersionLS >> 16) as u16, f.dwFileVersionLS as u16]))
        }
    }

    fn reg_string(root: HKEY, subkey: &str, value: &str, view: REG_ROUTINE_FLAGS) -> Option<String> {
        let (sk, v) = (wide(subkey.as_ref()), wide(value.as_ref()));
        let mut buf = vec![0u16; 2048];
        let mut bytes = (buf.len() * 2) as u32;
        // SAFETY: bounded output buffer, REG_SZ only.
        let r = unsafe { RegGetValueW(root, PCWSTR(sk.as_ptr()), PCWSTR(v.as_ptr()), RRF_RT_REG_SZ | view, None, Some(buf.as_mut_ptr().cast()), Some(&mut bytes)) };
        if r != ERROR_SUCCESS {
            return None;
        }
        let n = (bytes as usize / 2).saturating_sub(1).min(buf.len());
        buf.truncate(n);
        Some(String::from_utf16_lossy(&buf)).filter(|s| !s.trim().is_empty())
    }

    fn subkeys(root: HKEY, subkey: &str, sam: REG_SAM_FLAGS) -> Vec<String> {
        let sk = wide(subkey.as_ref());
        let mut h = HKEY::default();
        // SAFETY: the key is closed below; names are bounded.
        unsafe {
            if RegOpenKeyExW(root, PCWSTR(sk.as_ptr()), None, KEY_READ | sam, &mut h) != ERROR_SUCCESS {
                return vec![];
            }
            let mut out = Vec::new();
            for i in 0..8192u32 {
                let mut name = [0u16; 512];
                let mut n = name.len() as u32;
                if RegEnumKeyExW(h, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, None, None, None) != ERROR_SUCCESS {
                    break;
                }
                out.push(String::from_utf16_lossy(&name[..n as usize]));
            }
            let _ = RegCloseKey(h);
            out
        }
    }

    pub fn steam_roots() -> Vec<PathBuf> {
        let mut out = Vec::new();
        for (root, sub, val, view) in [
            (HKEY_LOCAL_MACHINE, r"SOFTWARE\Valve\Steam", "InstallPath", RRF_SUBKEY_WOW6432KEY),
            (HKEY_LOCAL_MACHINE, r"SOFTWARE\Valve\Steam", "InstallPath", RRF_SUBKEY_WOW6464KEY),
            (HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath", REG_ROUTINE_FLAGS(0)),
        ] {
            if let Some(p) = reg_string(root, sub, val, view) {
                out.push(PathBuf::from(p.replace('/', "\\")));
            }
        }
        out
    }

    /// The display driver's store folders (`FileRepository\nv_disp*`).
    pub fn driver_store_dirs() -> Vec<PathBuf> {
        let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows")).join(r"System32\DriverStore\FileRepository");
        let Ok(rd) = std::fs::read_dir(&root) else { return vec![] };
        let mut out: Vec<PathBuf> = rd
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && e.file_name().to_string_lossy().to_lowercase().starts_with("nv_disp"))
            .map(|e| e.path())
            .collect();
        out.sort();
        out
    }

    /// (name, folder) of uninstall-registry entries with an InstallLocation, and GOG games.
    pub fn installed_apps() -> Vec<(String, PathBuf)> {
        let mut out = Vec::new();
        let un = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
        for (root, sam, view) in [
            (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY, RRF_SUBKEY_WOW6464KEY),
            (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY, RRF_SUBKEY_WOW6432KEY),
            (HKEY_CURRENT_USER, REG_SAM_FLAGS(0), REG_ROUTINE_FLAGS(0)),
        ] {
            for k in subkeys(root, un, sam) {
                let sub = format!(r"{un}\{k}");
                if let Some(loc) = reg_string(root, &sub, "InstallLocation", view) {
                    let name = reg_string(root, &sub, "DisplayName", view).unwrap_or(k);
                    out.push((name, PathBuf::from(loc.trim().trim_matches('"'))));
                }
            }
        }
        let gog = r"SOFTWARE\GOG.com\Games";
        for k in subkeys(HKEY_LOCAL_MACHINE, gog, KEY_WOW64_32KEY) {
            let sub = format!(r"{gog}\{k}");
            if let Some(p) = reg_string(HKEY_LOCAL_MACHINE, &sub, "path", RRF_SUBKEY_WOW6432KEY) {
                let name = reg_string(HKEY_LOCAL_MACHINE, &sub, "gameName", RRF_SUBKEY_WOW6432KEY).unwrap_or(k);
                out.push((format!("{name} (GOG)"), PathBuf::from(p)));
            }
        }
        out
    }
}

#[cfg(not(windows))]
mod sys {
    use super::FileVersion;
    use std::path::{Path, PathBuf};
    pub fn authenticode_signer(_: &Path) -> Result<String, String> {
        Err("Authenticode verification needs Windows".into())
    }
    pub fn file_version(_: &Path) -> Result<FileVersion, String> {
        Err("version resources need Windows".into())
    }
    pub fn steam_roots() -> Vec<PathBuf> {
        vec![]
    }
    pub fn installed_apps() -> Vec<(String, PathBuf)> {
        vec![]
    }
    pub fn driver_store_dirs() -> Vec<PathBuf> {
        vec![]
    }
}

#[cfg(test)]
#[path = "runtime_search_tests.rs"]
mod tests;
