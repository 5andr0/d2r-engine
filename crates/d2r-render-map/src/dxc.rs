//! DXC identity and the single-DLL policy shared by precision and terrain.
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

type Result<T> = std::result::Result<T, String>;

/// Layout revision of [`DllIdentity::key`], a field of the prepared terrain DXIL key: bump it on
/// any change of the fields or their format (old entries then miss once and are rebuilt).
pub const DLL_IDENTITY_REVISION: &str = "dll-identity-v1";

/// What identifies a compiler DLL without reading its contents: the file version of its version
/// resource (VS_FIXEDFILEINFO dwFileVersionMS/LS), its byte size and its last-write time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DllIdentity {
    pub version: [u16; 4],
    pub size: u64,
    pub modified_ns: u128,
}

impl DllIdentity {
    /// `dll-identity-v1:<a.b.c.d>:<size>:<mtime ns since the Unix epoch>`.
    pub fn key(&self) -> String {
        let [a, b, c, d] = self.version;
        format!("{DLL_IDENTITY_REVISION}:{a}.{b}.{c}.{d}:{}:{}", self.size, self.modified_ns)
    }
    /// File version only. The compiler API version can differ.
    pub fn major_minor(&self) -> (u32, u32) {
        (u32::from(self.version[0]), u32::from(self.version[1]))
    }
}

/// [`DllIdentity`] of the file at `path`: file-system metadata plus its version resource.
pub fn dll_identity(path: &Path) -> Result<DllIdentity> {
    let m = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let modified_ns = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let version = file_version_resource(path).ok_or_else(|| format!("{}: no file version resource", path.display()))?;
    Ok(DllIdentity {
        version,
        size: m.len(),
        modified_ns,
    })
}

/// File version of the root VS_FIXEDFILEINFO, read with version.dll (`GetFileVersionInfoW` maps
/// only the resource section; the DLL is not loaded for execution and not read whole).
#[cfg(windows)]
fn file_version_resource(path: &Path) -> Option<[u16; 4]> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "version")]
    unsafe extern "system" {
        fn GetFileVersionInfoSizeW(name: *const u16, handle: *mut u32) -> u32;
        fn GetFileVersionInfoW(name: *const u16, handle: u32, len: u32, data: *mut core::ffi::c_void) -> i32;
        fn VerQueryValueW(block: *const core::ffi::c_void, sub_block: *const u16, out: *mut *mut core::ffi::c_void, len: *mut u32) -> i32;
    }
    let name: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut handle = 0u32;
    // SAFETY: `name` is NUL-terminated UTF-16; `handle` is a valid out pointer.
    let size = unsafe { GetFileVersionInfoSizeW(name.as_ptr(), &mut handle) };
    if size == 0 {
        return None;
    }
    let mut block = vec![0u32; (size as usize).div_ceil(4)];
    // SAFETY: `block` holds at least `size` bytes.
    if unsafe { GetFileVersionInfoW(name.as_ptr(), 0, size, block.as_mut_ptr().cast()) } == 0 {
        return None;
    }
    let root = [u16::from(b'\\'), 0];
    let (mut info, mut len) = (core::ptr::null_mut::<core::ffi::c_void>(), 0u32);
    // SAFETY: `block` is the version block GetFileVersionInfoW filled; `root` is NUL-terminated.
    if unsafe { VerQueryValueW(block.as_ptr().cast(), root.as_ptr(), &mut info, &mut len) } == 0 || info.is_null() || len < 16 {
        return None;
    }
    // SAFETY: VerQueryValueW returned a DWORD-aligned VS_FIXEDFILEINFO of `len` (>= 16) bytes inside `block`:
    // dwSignature, dwStrucVersion, dwFileVersionMS, dwFileVersionLS.
    let f = unsafe { core::slice::from_raw_parts(info.cast::<u32>(), 4) };
    if f[0] != 0xFEEF_04BD {
        return None;
    }
    Some([(f[2] >> 16) as u16, f[2] as u16, (f[3] >> 16) as u16, f[3] as u16])
}

/// Off Windows there is no version.dll: the first VS_FIXEDFILEINFO of the file (no SDK DXC there in practice).
#[cfg(not(windows))]
fn file_version_resource(path: &Path) -> Option<[u16; 4]> {
    let b = std::fs::read(path).ok()?;
    let at = b.windows(4).position(|w| w == [0xBD, 0x04, 0xEF, 0xFE])?;
    let ms = u32::from_le_bytes(b.get(at + 8..at + 12)?.try_into().ok()?);
    let ls = u32::from_le_bytes(b.get(at + 12..at + 16)?.try_into().ok()?);
    Some([(ms >> 16) as u16, ms as u16, (ls >> 16) as u16, ls as u16])
}

pub const SDK_DXC_VERSION: &str = "10.0.26100.0";
pub const DXC: &str = "C:/Program Files (x86)/Windows Kits/10/bin/10.0.26100.0/x64/dxcompiler.dll";
pub const DXC_SHA256: &str = "78b5e21a91707b4a567ef281a519c52a45b709561202f54c5ad79c5a315847ed";
const REDIST_COMPILER: &str = "b855ee494c60a5dd0638d4574bc4d728c87fac5d415b9be3122058b5adefda77";
// Microsoft DirectXShaderCompiler v1.10.2611, dxc_2026_11_26.zip, bin/x64/dxcompiler.dll.
const RELEASE_COMPILER: &str = "518cca724267f5d89e1ab5610b70cdcb29311ed65bb9f20ce956f451e7245238";

/// An explicit path takes precedence even if absent. Likewise a malformed
/// adjacent file (including a dangling link) must never select the SDK instead.
fn select_path(exe_dir: &Path, dir: Option<&Path>, file: Option<&Path>, sdk: &Path) -> Result<PathBuf> {
    let absolute = |p: &Path| std::path::absolute(p).map_err(|e| format!("{}: {e}", p.display()));
    let name = "dxcompiler.dll";
    let path = if let Some(dir) = dir {
        if dir.as_os_str().is_empty() {
            return Err("D2R_DXC_DIR is empty".into());
        }
        let compiler = absolute(&dir.join(name))?;
        if let Some(file) = file {
            if absolute(file)? != compiler {
                return Err("D2R_SDK_DXC conflicts with D2R_DXC_DIR".into());
            }
        }
        compiler
    } else if let Some(file) = file {
        if !file.file_name().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case(name)) {
            return Err("D2R_SDK_DXC must name dxcompiler.dll".into());
        }
        absolute(file)?
    } else {
        let local = exe_dir.join(name);
        match std::fs::symlink_metadata(&local) {
            Ok(_) => local,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => sdk.to_owned(),
            Err(e) => return Err(format!("{}: {e}", local.display())),
        }
    };
    if path.to_str().is_none() {
        return Err("DXC path cannot be represented in wgpu options".into());
    }
    Ok(path)
}

pub(crate) fn selected_path() -> Result<PathBuf> {
    static SELECTED: OnceLock<Result<PathBuf>> = OnceLock::new();
    SELECTED.get_or_init(resolve).clone()
}

fn resolve() -> Result<PathBuf> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = std::env::var_os("D2R_DXC_DIR").map(PathBuf::from);
    let file = std::env::var_os("D2R_SDK_DXC").map(PathBuf::from);
    let sdk = std::env::var_os("ProgramFiles(x86)").map_or_else(
        || PathBuf::from(DXC),
        |root| {
            PathBuf::from(root)
                .join("Windows Kits/10/bin")
                .join(SDK_DXC_VERSION)
                .join("x64/dxcompiler.dll")
        },
    );
    select_path(
        exe.parent().ok_or("DXC executable folder unavailable")?,
        dir.as_deref(),
        file.as_deref(),
        &sdk,
    )
}

pub(crate) struct QualifiedCompiler {
    pub path: PathBuf,
    id: DllIdentity,
    digest: &'static str,
    pub api: (u32, u32),
}

impl QualifiedCompiler {
    fn qualify(path: PathBuf, id: DllIdentity, hash: &str) -> Result<Self> {
        // SDK tools and Redist have identical version and length but different signatures.
        // The standalone compiler reports API 1.10. This wgpu version targets at most SM 6.9.
        let (digest, api) = match (id.version, id.size, hash) {
            ([1, 8, 2502, 11], 14_316_920, DXC_SHA256) => (DXC_SHA256, (1, 8)),
            ([1, 8, 2502, 11], 14_316_920, REDIST_COMPILER) => (REDIST_COMPILER, (1, 8)),
            ([1, 10, 2611, 19], 22_462_304, RELEASE_COMPILER) => (RELEASE_COMPILER, (1, 10)),
            _ => return Err(format!("{} is not a pinned DXC compiler", path.display())),
        };
        Ok(Self { path, id, digest, api })
    }

    fn load(path: PathBuf) -> Result<Self> {
        if !path.is_file() {
            return Err(format!("DXC compiler {} absent", path.display()));
        }
        let id = dll_identity(&path)?;
        if !matches!(id.size, 14_316_920 | 22_462_304) {
            return Err(format!("unexpected DXC length for {}", path.display()));
        }
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let compiler = Self::qualify(path, id, &crate::precise_stage::bytes_sha256(&bytes))?;
        println!("906 DXC {} (internal validator, SHA-256 {})", compiler.path.display(), compiler.digest);
        Ok(compiler)
    }

    fn check_identity(&self, current: &DllIdentity) -> Result<()> {
        if current != &self.id {
            return Err(format!("{} changed after DXC qualification", self.path.display()));
        }
        Ok(())
    }

    pub fn terrain_key(&self) -> String {
        // Keep even equal-metadata SDK builds and old paired runs distinct.
        format!("internal:{}:{}", self.digest, self.id.key())
    }
}

/// All DX12 consumers share one qualification, including a terrain-first startup.
/// On subsequent calls compare version, size and write time without rehashing.
pub(crate) fn qualified() -> Result<&'static QualifiedCompiler> {
    static COMPILER: OnceLock<Result<QualifiedCompiler>> = OnceLock::new();
    let compiler = COMPILER
        .get_or_init(|| QualifiedCompiler::load(selected_path()?))
        .as_ref()
        .map_err(Clone::clone)?;
    compiler.check_identity(&dll_identity(&compiler.path)?)?;
    Ok(compiler)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_missing_adjacent_compiler_allows_sdk_fallback() {
        let root = std::env::temp_dir().join(format!(
            "d2r-dxc-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let sdk = root.join("sdk/dxcompiler.dll");
        let local = root.join("dxcompiler.dll");
        let dir = root.join("override");
        let file = dir.join("dxcompiler.dll");
        let select = |dir: Option<&Path>, file: Option<&Path>| select_path(&root, dir, file, &sdk);
        assert_eq!(select(None, None).unwrap(), sdk);
        std::fs::write(&local, b"not a compiler").unwrap();
        assert_eq!(select(None, None).unwrap(), local);
        assert!(QualifiedCompiler::load(local.clone()).is_err());
        // A legacy validator neither qualifies a bad compiler nor changes selection.
        let extra = root.join("dxil.dll");
        std::fs::write(&extra, b"ignored").unwrap();
        assert_eq!(select(None, None).unwrap(), local);
        assert!(QualifiedCompiler::load(select(None, None).unwrap()).is_err());
        assert_eq!(select(Some(&dir), None).unwrap(), file);
        assert_eq!(select(None, Some(&file)).unwrap(), file);
        assert_eq!(select(Some(&dir), Some(&file)).unwrap(), file);
        assert!(QualifiedCompiler::load(select(Some(&dir), None).unwrap()).is_err());
        assert!(select(Some(Path::new("")), None).is_err());
        assert!(select(None, Some(&extra)).is_err());
        assert!(select(Some(&dir), Some(&local)).is_err());
        std::fs::remove_file(local).unwrap();
        assert_eq!(select(None, None).unwrap(), sdk);
        std::fs::remove_file(extra).unwrap();
        std::fs::remove_dir(root).unwrap();
    }

    #[test]
    fn exact_compiler_pins_and_terrain_api_versions() {
        let sdk = DllIdentity {
            version: [1, 8, 2502, 11],
            size: 14_316_920,
            modified_ns: 7,
        };
        let release = DllIdentity {
            version: [1, 10, 2611, 19],
            size: 22_462_304,
            modified_ns: 7,
        };
        let qualify = |id: &DllIdentity, hash: &str| QualifiedCompiler::qualify("dxcompiler.dll".into(), id.clone(), hash);
        let tools = qualify(&sdk, DXC_SHA256).unwrap();
        let redist = qualify(&sdk, REDIST_COMPILER).unwrap();
        let standalone = qualify(&release, RELEASE_COMPILER).unwrap();
        assert_eq!(tools.api, (1, 8));
        assert_eq!(redist.api, (1, 8));
        assert_eq!(standalone.api, (1, 10));
        assert_ne!(redist.terrain_key(), tools.terrain_key());
        assert_ne!(redist.terrain_key(), standalone.terrain_key());
        assert_ne!(redist.terrain_key(), sdk.key());
        assert!(qualify(&sdk, RELEASE_COMPILER).is_err());
        assert!(qualify(&release, DXC_SHA256).is_err());
        assert!(qualify(&release, REDIST_COMPILER).is_err());
        assert!(qualify(&sdk, "").is_err());
        assert!(qualify(&sdk, &"0".repeat(64)).is_err());
        let mut changed = release.clone();
        assert!(standalone.check_identity(&changed).is_ok());
        changed.modified_ns += 1;
        assert!(standalone.check_identity(&changed).is_err());
        changed = release.clone();
        changed.size += 1;
        assert!(standalone.check_identity(&changed).is_err());
        assert!(qualify(&changed, RELEASE_COMPILER).is_err());
        changed = release;
        changed.version[3] = 28;
        assert!(standalone.check_identity(&changed).is_err());
        assert!(qualify(&changed, RELEASE_COMPILER).is_err());
    }
}
