//! Cross-platform `D2RES` / `d2res` cache and configuration directory resolution.
//!
//! Replaces Windows-only `%LOCALAPPDATA%\D2RVS` lookups with a unified per-OS layout while
//! preserving all explicit environment variable overrides (`D2R_PREPARED_DIR`, `D2R_GAME_FILES`,
//! `D2R_TRANSLATED`, `D2R_SHADER_CACHE_DIR`, `D2R_SETTINGS_DIR`, `D2R_CINEMA_CACHE`, etc.):
//!
//! - **Windows:**
//!   - Cache root: `%LOCALAPPDATA%\D2RES\cache` (fallback `<temp>\D2RES\cache`)
//!   - Config/app root: `%LOCALAPPDATA%\D2RES` (fallback `%USERPROFILE%\.d2res`)
//! - **macOS (`target_os = "macos"`):**
//!   - Cache root: `$HOME/Library/Caches/D2RES` (fallback `<temp>/D2RES/cache`)
//!   - Config/app root: `$HOME/Library/Application Support/D2RES`
//! - **Linux / Unix fallback:**
//!   - Cache root: `$XDG_CACHE_HOME/d2res`, else `$HOME/.cache/d2res` (fallback `<temp>/d2res/cache`)
//!   - Config/app root: `$XDG_CONFIG_HOME/d2res`, else `$HOME/.config/d2res`

use std::ffi::OsString;
use std::path::PathBuf;

/// Target OS family for deterministic cross-platform path resolution and unit testing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Windows,
    MacOs,
    Linux,
}

impl Platform {
    #[inline]
    pub const fn current() -> Self {
        if cfg!(target_os = "windows") {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }
}

fn non_empty_env(get_env: &dyn Fn(&str) -> Option<OsString>, key: &str) -> Option<PathBuf> {
    get_env(key).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Pure resolver for the D2RES cache root on `platform`.
pub fn resolve_cache_root(
    platform: Platform,
    get_env: &dyn Fn(&str) -> Option<OsString>,
    temp_dir: PathBuf,
) -> PathBuf {
    match platform {
        Platform::Windows => non_empty_env(get_env, "LOCALAPPDATA")
            .unwrap_or(temp_dir)
            .join("D2RES")
            .join("cache"),
        Platform::MacOs => match non_empty_env(get_env, "HOME") {
            Some(home) => home.join("Library").join("Caches").join("D2RES"),
            None => temp_dir.join("D2RES").join("cache"),
        },
        Platform::Linux => {
            if let Some(xdg) = non_empty_env(get_env, "XDG_CACHE_HOME") {
                xdg.join("d2res")
            } else if let Some(home) = non_empty_env(get_env, "HOME") {
                home.join(".cache").join("d2res")
            } else {
                temp_dir.join("d2res").join("cache")
            }
        }
    }
}

/// Pure resolver for the D2RES configuration / application data directory on `platform`.
pub fn resolve_config_root(
    platform: Platform,
    get_env: &dyn Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    match platform {
        Platform::Windows => non_empty_env(get_env, "LOCALAPPDATA")
            .map(|d| d.join("D2RES"))
            .or_else(|| non_empty_env(get_env, "USERPROFILE").map(|h| h.join(".d2res"))),
        Platform::MacOs => non_empty_env(get_env, "HOME")
            .map(|h| h.join("Library").join("Application Support").join("D2RES")),
        Platform::Linux => non_empty_env(get_env, "XDG_CONFIG_HOME")
            .map(|d| d.join("d2res"))
            .or_else(|| non_empty_env(get_env, "HOME").map(|h| h.join(".config").join("d2res"))),
    }
}

/// Host cache root (`%LOCALAPPDATA%\D2RES\cache`, `~/Library/Caches/D2RES`, or `$XDG_CACHE_HOME/d2res`).
pub fn cache_root() -> PathBuf {
    resolve_cache_root(Platform::current(), &|k| std::env::var_os(k), std::env::temp_dir())
}

/// Host config/application data root (`%LOCALAPPDATA%\D2RES`, `~/Library/Application Support/D2RES`,
/// or `$XDG_CONFIG_HOME/d2res`).
pub fn config_root() -> Option<PathBuf> {
    resolve_config_root(Platform::current(), &|k| std::env::var_os(k))
}

/// Default `prepared/` cache directory (`<cache_root>/prepared`; overridden by `D2R_PREPARED_DIR`).
pub fn prepared_cache_dir() -> PathBuf {
    cache_root().join("prepared")
}

/// Default `translated/` shader cache directory (`<cache_root>/translated`).
pub fn shader_cache_dir() -> PathBuf {
    cache_root().join("translated")
}

/// Default Bestiary `stage/` cache directory (`<cache_root>/stage`).
pub fn stage_cache_dir() -> PathBuf {
    cache_root().join("stage")
}

/// Default `media1300/` cinema cache directory (`<cache_root>/media1300`).
pub fn media_cache_dir() -> PathBuf {
    cache_root().join("media1300")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_of<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| OsString::from(v))
    }

    #[test]
    fn resolves_windows_macos_and_linux_d2res_paths() {
        let tmp = PathBuf::from("/tmp");

        // Windows
        let win_env = env_of(&[("LOCALAPPDATA", r"C:\Users\Default\AppData\Local"), ("USERPROFILE", r"C:\Users\Default")]);
        assert_eq!(
            resolve_cache_root(Platform::Windows, &win_env, tmp.clone()),
            PathBuf::from(r"C:\Users\Default\AppData\Local").join("D2RES").join("cache")
        );
        assert_eq!(
            resolve_config_root(Platform::Windows, &win_env),
            Some(PathBuf::from(r"C:\Users\Default\AppData\Local").join("D2RES"))
        );
        // Windows fallback without LOCALAPPDATA
        let win_no_local = env_of(&[("USERPROFILE", r"C:\Users\Default")]);
        assert_eq!(
            resolve_cache_root(Platform::Windows, &win_no_local, tmp.clone()),
            tmp.join("D2RES").join("cache")
        );
        assert_eq!(
            resolve_config_root(Platform::Windows, &win_no_local),
            Some(PathBuf::from(r"C:\Users\Default").join(".d2res"))
        );

        // macOS
        let mac_env = env_of(&[("HOME", "/Users/user")]);
        assert_eq!(
            resolve_cache_root(Platform::MacOs, &mac_env, tmp.clone()),
            PathBuf::from("/Users/user").join("Library").join("Caches").join("D2RES")
        );
        assert_eq!(
            resolve_config_root(Platform::MacOs, &mac_env),
            Some(PathBuf::from("/Users/user").join("Library").join("Application Support").join("D2RES"))
        );

        // Linux with explicit XDG vars
        let xdg_env = env_of(&[
            ("HOME", "/home/user"),
            ("XDG_CACHE_HOME", "/var/cache/user"),
            ("XDG_CONFIG_HOME", "/etc/user"),
        ]);
        assert_eq!(
            resolve_cache_root(Platform::Linux, &xdg_env, tmp.clone()),
            PathBuf::from("/var/cache/user").join("d2res")
        );
        assert_eq!(
            resolve_config_root(Platform::Linux, &xdg_env),
            Some(PathBuf::from("/etc/user").join("d2res"))
        );

        // Linux fallback to $HOME/.cache/d2res and $HOME/.config/d2res (empty XDG ignored)
        let linux_home = env_of(&[("HOME", "/home/user"), ("XDG_CACHE_HOME", ""), ("XDG_CONFIG_HOME", "")]);
        assert_eq!(
            resolve_cache_root(Platform::Linux, &linux_home, tmp.clone()),
            PathBuf::from("/home/user").join(".cache").join("d2res")
        );
        assert_eq!(
            resolve_config_root(Platform::Linux, &linux_home),
            Some(PathBuf::from("/home/user").join(".config").join("d2res"))
        );
    }
}
