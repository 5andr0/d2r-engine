//! The file backend: the only code of the options store that touches `std::fs`. HOST POLICY.
//!
//! Folder ([`settings_dir`]): `D2R_SETTINGS_DIR` when set, else the folder of the program's [`SettingsPlace`].
//! Each program names its own place once at its start ([`set_settings_place`], or [`init_settings`] with the
//! one-time move of older folders, [`crate::migrate`]); the engine names no program. A program that names
//! none keeps [`SettingsPlace::DEFAULT`], the cross-platform `D2RES`/`d2res` config directory:
//! - Windows: `%LOCALAPPDATA%\D2RES\options.json` (fallback `%USERPROFILE%\.d2res\options.json`)
//! - macOS:   `$HOME/Library/Application Support/D2RES/options.json`
//! - Linux:   `$XDG_CONFIG_HOME/d2res/options.json` (fallback `$HOME/.config/d2res/options.json`)
//!
//! A browser build would replace this module with a local-storage backend (one string per document
//! name); nothing else changes.
use crate::Backend;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Environment variable that moves the settings folder (holds and tests use their own folder).
pub const DIR_ENV: &str = "D2R_SETTINGS_DIR";

/// Target platform for pure cross-platform settings-dir resolution and unit tests.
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

/// Where a program keeps its settings folder. Each program names its own; the engine names none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsPlace {
    /// The per-OS config folder: Windows `%LOCALAPPDATA%\<name>` (fallback `%USERPROFILE%\.<lower>`), macOS
    /// `$HOME/Library/Application Support/<name>`, Linux `$XDG_CONFIG_HOME/<lower>` (fallback
    /// `$HOME/.config/<lower>`).
    PlatformConfig { name: &'static str, lower: &'static str },
    /// `<home>/<dot>` on every OS (`%USERPROFILE%` on Windows, `$HOME` elsewhere), e.g. `.d2r-client`.
    HomeDot(&'static str),
}

impl SettingsPlace {
    /// The place of a program that names none: the `D2RES`/`d2res` config folder of the 2026-12-04 layout.
    pub const DEFAULT: SettingsPlace = SettingsPlace::PlatformConfig { name: "D2RES", lower: "d2res" };

    /// The folder name used below the working folder when no home or config folder is known.
    pub fn fallback(self) -> PathBuf {
        match self {
            SettingsPlace::PlatformConfig { lower, .. } => PathBuf::from(format!(".{lower}")),
            SettingsPlace::HomeDot(dot) => PathBuf::from(dot),
        }
    }
}

static PLACE: OnceLock<SettingsPlace> = OnceLock::new();
/// The folder of this run after a failed move of older folders ([`init_settings`]): the older folder stays in use.
static SESSION_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Names this program's settings place. Call it first in `main`, before anything reads a setting. Fails when
/// the place was already fixed to another one (set before, or read before with the default).
pub fn set_settings_place(place: SettingsPlace) -> Result<(), String> {
    let got = *PLACE.get_or_init(|| place);
    if got == place { Ok(()) } else { Err(format!("the settings place is already {got:?}, not {place:?}")) }
}

/// This program's settings place ([`SettingsPlace::DEFAULT`] when it named none).
pub fn settings_place() -> SettingsPlace {
    *PLACE.get_or_init(|| SettingsPlace::DEFAULT)
}

/// Pure resolver for [`settings_dir`] on `platform` with the default place.
pub fn resolve_settings_dir(
    platform: Platform,
    get_env: &dyn Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    resolve_settings_dir_for(platform, SettingsPlace::DEFAULT, get_env)
}

/// Pure resolver for [`settings_dir`] on `platform` for `place` (`D2R_SETTINGS_DIR` first).
pub fn resolve_settings_dir_for(
    platform: Platform,
    place: SettingsPlace,
    get_env: &dyn Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    let var = |k: &str| get_env(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(d) = var(DIR_ENV) {
        return Some(d);
    }
    resolve_place_dir(platform, place, get_env)
}

/// Pure resolver of the folder of `place` on `platform`, without the `D2R_SETTINGS_DIR` override.
pub fn resolve_place_dir(
    platform: Platform,
    place: SettingsPlace,
    get_env: &dyn Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    let var = |k: &str| get_env(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    match (place, platform) {
        (SettingsPlace::HomeDot(dot), Platform::Windows) => var("USERPROFILE").map(|h| h.join(dot)),
        (SettingsPlace::HomeDot(dot), _) => var("HOME").map(|h| h.join(dot)),
        (SettingsPlace::PlatformConfig { name, lower }, Platform::Windows) => var("LOCALAPPDATA")
            .map(|d| d.join(name))
            .or_else(|| var("USERPROFILE").map(|h| h.join(format!(".{lower}")))),
        (SettingsPlace::PlatformConfig { name, .. }, Platform::MacOs) => {
            var("HOME").map(|h| h.join("Library").join("Application Support").join(name))
        }
        (SettingsPlace::PlatformConfig { lower, .. }, Platform::Linux) => var("XDG_CONFIG_HOME")
            .map(|d| d.join(lower))
            .or_else(|| var("HOME").map(|h| h.join(".config").join(lower))),
    }
}

/// The folder of `place` on this host, without the `D2R_SETTINGS_DIR` override (older places for the move).
pub fn place_dir(place: SettingsPlace) -> Option<PathBuf> {
    resolve_place_dir(Platform::current(), place, &|k| std::env::var_os(k))
}

/// The settings folder (see the module doc). `None` only when no home/config folder is known.
pub fn settings_dir() -> Option<PathBuf> {
    let moved = std::env::var_os(DIR_ENV).is_some_and(|d| !d.is_empty());
    match SESSION_DIR.get() {
        Some(d) if !moved => Some(d.clone()),
        _ => resolve_settings_dir_for(Platform::current(), settings_place(), &|k| std::env::var_os(k)),
    }
}

/// Names this program's settings place and moves its older settings folders into it once
/// ([`crate::migrate::migrate`]). Not moved when `D2R_SETTINGS_DIR` sets the folder. When the move fails,
/// nothing is lost: the new folder is not made, and this run keeps using the first whole older folder (the
/// next start tries again). Returns the log lines; the caller prints them.
pub fn init_settings(place: SettingsPlace, legacy: &[crate::migrate::Legacy], program: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Err(e) = set_settings_place(place) {
        out.push(format!("settings: {e}"));
        return out;
    }
    if std::env::var_os(DIR_ENV).is_some_and(|d| !d.is_empty()) {
        return out;
    }
    let Some(new) = settings_dir() else {
        out.push("settings: no home folder; older settings are not moved".into());
        return out;
    };
    let m = crate::migrate::migrate(&new, legacy, program);
    out.extend(m.log.iter().map(|l| format!("settings: {l}")));
    if let crate::migrate::Outcome::Failed { fallback: Some(dir), .. } = &m.outcome {
        if SESSION_DIR.set(dir.clone()).is_ok() {
            out.push(format!("settings: this run keeps using {}", dir.display()));
        }
    }
    out
}

fn home_dir() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var).filter(|h| !h.is_empty()).map(PathBuf::from)
}

/// Folder of the previous `<home>/.d2rvs` settings (carried over once on first run).
pub fn legacy_home_dir() -> Option<PathBuf> {
    home_dir().map(|h| h.join(".d2rvs"))
}

/// Folder of the zip -47 settings (`%LOCALAPPDATA%\D2RVS\settings`, Windows only).
pub fn legacy_dir() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    std::env::var_os("LOCALAPPDATA").filter(|d| !d.is_empty()).map(|d| PathBuf::from(d).join("D2RVS").join("settings"))
}

/// Documents of the zip -47 folder and the names they take in the new folder.
pub const LEGACY_NAMES: &[(&str, &str)] = &[("options1192.json", crate::DOC), ("keybindings1192.json", "keybindings.json")];
/// Documents of the previous `<home>/.d2rvs` folder and the names they keep in the `D2RES` folder.
pub const LEGACY_HOME_NAMES: &[(&str, &str)] = &[(crate::DOC, crate::DOC), ("keybindings.json", "keybindings.json")];

/// Whole documents as files `<dir>/<name>`.
#[derive(Clone, Debug)]
pub struct FileBackend {
    pub dir: PathBuf,
}

impl FileBackend {
    pub fn new(dir: impl Into<PathBuf>) -> FileBackend {
        FileBackend { dir: dir.into() }
    }

    /// The viewer's backend: [`settings_dir`] (falls back to the working folder without a home folder).
    pub fn user() -> FileBackend {
        FileBackend::new(settings_dir().unwrap_or_else(|| settings_place().fallback()))
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// Copies legacy documents once into this folder when the new document is missing; the old
    /// files stay where they are. Not done when `D2R_SETTINGS_DIR` moved the folder. Returns one line
    /// per carried document.
    pub fn carry_over(&mut self) -> Vec<String> {
        if std::env::var_os(DIR_ENV).is_some_and(|d| !d.is_empty()) {
            return Vec::new();
        }
        let mut out = Vec::new();
        if let Some(old_home) = legacy_home_dir() {
            out.extend(self.carry_over_pairs(&old_home, LEGACY_HOME_NAMES));
        }
        if let Some(old) = legacy_dir() {
            out.extend(self.carry_over_from(&old));
        }
        out
    }

    pub fn carry_over_from(&mut self, old: &Path) -> Vec<String> {
        self.carry_over_pairs(old, LEGACY_NAMES)
    }

    fn carry_over_pairs(&mut self, old: &Path, pairs: &[(&str, &str)]) -> Vec<String> {
        let mut out = Vec::new();
        if old == self.dir {
            return out;
        }
        for (from, to) in pairs {
            if self.path(to).exists() {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(old.join(from)) else { continue };
            match self.write(to, &text) {
                Ok(()) => out.push(format!("{} carried over to {}", old.join(from).display(), self.path(to).display())),
                Err(e) => out.push(format!("{} not carried over: {e}", old.join(from).display())),
            }
        }
        out
    }
}

impl Backend for FileBackend {
    fn read(&self, name: &str) -> Result<Option<String>, String> {
        let p = self.path(name);
        match std::fs::read(&p) {
            Ok(b) => String::from_utf8(b).map(Some).map_err(|_| format!("{} is not UTF-8", p.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{}: {e}", p.display())),
        }
    }

    /// Temporary file in the same folder, then rename over the document (a crash leaves either the old
    /// or the new document, never half of one).
    fn write(&mut self, name: &str, text: &str) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        let p = self.path(name);
        let tmp = self.path(&format!("{name}.tmp"));
        std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &p).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("{}: {e}", p.display())
        })
    }

    fn describe(&self) -> String {
        self.dir.display().to_string()
    }
}

#[cfg(test)]
mod path_tests {
    use super::*;

    fn env_of(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<OsString> {
        move |k| pairs.iter().find(|(ek, _)| *ek == k).map(|(_, v)| OsString::from(v))
    }

    #[test]
    fn resolves_windows_macos_and_linux_settings_dir() {
        let win = env_of(&[("LOCALAPPDATA", r"C:\Users\Default\AppData\Local"), ("USERPROFILE", r"C:\Users\Default")]);
        assert_eq!(
            resolve_settings_dir(Platform::Windows, &win),
            Some(PathBuf::from(r"C:\Users\Default\AppData\Local").join("D2RES"))
        );

        let win_fb = env_of(&[("USERPROFILE", r"C:\Users\Default")]);
        assert_eq!(
            resolve_settings_dir(Platform::Windows, &win_fb),
            Some(PathBuf::from(r"C:\Users\Default").join(".d2res"))
        );

        let mac = env_of(&[("HOME", "/Users/user")]);
        assert_eq!(
            resolve_settings_dir(Platform::MacOs, &mac),
            Some(PathBuf::from("/Users/user").join("Library").join("Application Support").join("D2RES"))
        );

        let linux_xdg = env_of(&[("XDG_CONFIG_HOME", "/srv/cfg"), ("HOME", "/home/user")]);
        assert_eq!(
            resolve_settings_dir(Platform::Linux, &linux_xdg),
            Some(PathBuf::from("/srv/cfg").join("d2res"))
        );

        let linux_home = env_of(&[("HOME", "/home/user")]);
        assert_eq!(
            resolve_settings_dir(Platform::Linux, &linux_home),
            Some(PathBuf::from("/home/user").join(".config").join("d2res"))
        );

        let override_env = env_of(&[("D2R_SETTINGS_DIR", "/custom/settings"), ("HOME", "/home/user")]);
        assert_eq!(
            resolve_settings_dir(Platform::Linux, &override_env),
            Some(PathBuf::from("/custom/settings"))
        );
    }
}
