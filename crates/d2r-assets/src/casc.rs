//! Read original files from the installed D2R CASC storage.
//!
//! The storage is read by the pure-Rust `casc_reader` crate
//! (github.com/5andr0/casc-reader-rs, MIT). It authenticates the active build (`.build.info`, the build and CDN
//! configurations, ENCODING, the TVFS manifests), checks the structure of every read (with `D2R_CASC_VERIFY=1` also
//! every BLTE header, chunk and decoded file against its keys) and refuses a read once `.build.info` changed (by
//! default noticed from its metadata, `ContextCheck::Metadata`). This module keeps the engine's facade
//! ([`CascSource`], [`CascEntry`]) on top of it, so the callers did not change. The reader has one code path for
//! every platform.
use crate::source::{AssetBytes, AssetSource, resource_path};
use crate::{Error, Result};
use casc_reader::{ContextCheck, Limits, Options, Storage};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

#[derive(Clone, Debug)]
pub struct CascEntry {
    /// Lower-case storage path with `/` separators and without the `data:` prefix (`data/global/...`).
    pub path: String,
    pub size: u64,
    /// The content key of a single-span file; the key of the first span of a joined file.
    pub ckey: [u8; 16],
    /// Local availability hint (ENCODING and the local indices name the data of every span). A read still proves
    /// every key.
    pub available: bool,
}

pub const DEFAULT_GAME: &str = "C:/Program Files (x86)/Diablo II Resurrected";

/// The open storage and the catalogue keys, shared by every [`CascSource::share`] reader.
struct Shared {
    storage: Storage,
    /// path -> content key of the catalogue row ([`CascSource::read_raw_ckey`]), built on first use.
    keys: OnceLock<std::result::Result<HashMap<String, [u8; 16]>, String>>,
}

pub struct CascSource {
    shared: Arc<Shared>,
    pub max_bytes: u32,
}

/// The largest file [`CascSource::open_media`] admits (1 GiB; the largest installed movie is
/// 534 MB).
pub const MEDIA_BYTES: usize = 1 << 30;

/// An absent file keeps the facade's absence marker `not in the game storage` (the text of the catalogue checks in
/// `gamefiles.rs`). Callers withhold a declared but uninstalled component on that marker (`map_actor`: the
/// `special3_*` models of skeleton1 / doomknight3; `map_cows`: static NPCs without an animation archive).
/// casc-reader-rs words the same case `CASC file not found: <path>`, so without the marker those actors failed whole.
fn casc_error(what: impl std::fmt::Display, e: casc_reader::Error) -> Error {
    match e {
        casc_reader::Error::NotFound(_) => Error(format!("{what}: not in the game storage ({e})")),
        e => Error(format!("{what}: {e}")),
    }
}

#[cfg(test)]
mod casc_error_tests {
    #[test]
    fn absent_file_keeps_the_absence_marker() {
        let rel = "data/hd/character/enemy/skeleton1/special3_lit_lod0.model";
        let absent = super::casc_error(rel, casc_reader::Error::NotFound(rel.into())).0;
        assert!(absent.contains("not in the game storage"), "{absent}");
        assert!(absent.contains("CASC file not found"), "{absent}");
        let corrupt = super::casc_error(rel, casc_reader::Error::Corrupt("bad block".into())).0;
        assert!(!corrupt.contains("not in the game storage"), "{corrupt}");
    }
}

/// casc-reader-switch seam: the one place the facade streams a file out of the storage (the movies of
/// [`CascSource::extract_to`]): `Storage::stream_bounded` writes it in pieces of at most 1 MiB, nothing is held
/// whole. An error can follow partial output, so callers write to a temporary file and keep it only on `Ok`.
fn stream_bounded(storage: &Storage, rel: &str, max: usize, out: &mut dyn std::io::Write) -> casc_reader::Result<()> {
    storage.stream_bounded(rel, max, out).map(|_| ())
}

/// `D2R_CASC_VERIFY=1`: casc-reader checks every file body against its keys (BLTE encoding key, chunk MD5s, content
/// key); off by default, as the former native reader's switch of the same name. The structural
/// and open-time metadata checks always run.
pub const VERIFY_ENV: &str = "D2R_CASC_VERIFY";
/// `D2R_CASC_HANDLES=<n>`: archive files casc-reader keeps open between reads (`0`: every read opens its archive;
/// unset: the crate default, 64).
pub const HANDLES_ENV: &str = "D2R_CASC_HANDLES";
/// `D2R_CASC_CONTEXT=metadata|full|never`: how casc-reader notices a changed `.build.info` around each read
/// (unset: the crate default, `metadata`; `full` reads and hashes it after each read). For A/B measurements.
pub const CONTEXT_ENV: &str = "D2R_CASC_CONTEXT";

/// The reader options of a source: `limits`, the crate defaults, and the three switches above.
pub fn options(limits: Limits) -> Options {
    let mut o = Options::from(limits);
    o.verify = std::env::var_os(VERIFY_ENV).is_some_and(|v| v == "1");
    if let Some(n) = std::env::var(HANDLES_ENV).ok().and_then(|v| v.trim().parse().ok()) {
        o.archive_handles = n;
    }
    match std::env::var(CONTEXT_ENV).ok().map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("full") => o.context_check = ContextCheck::Full,
        Some("never") => o.context_check = ContextCheck::Never,
        Some("metadata") => o.context_check = ContextCheck::Metadata,
        _ => {}
    }
    o
}

impl CascSource {
    pub fn open(game: &Path) -> Result<Self> {
        Self::open_with(game, Limits::default())
    }

    /// The installed movies (`data/hd/global/video/*.webm`, 158 to 534 MB; `d2intro.webm` is the
    /// largest) exceed the default limits (128 MiB encoded span, 512 MiB output). This source admits one file of up
    /// to [`MEDIA_BYTES`] encoded and decoded, with the read work raised by the same input plus output; every
    /// other limit is the default's.
    pub fn open_media(game: &Path) -> Result<Self> {
        let mut limits = Limits::default();
        limits.encoded_span = MEDIA_BYTES;
        limits.output = MEDIA_BYTES;
        limits.work += 2 * MEDIA_BYTES;
        Self::open_with(game, limits)
    }

    fn open_with(game: &Path, limits: Limits) -> Result<Self> {
        let storage = Storage::open_with(game, options(limits)).map_err(|e| casc_error(game.display(), e))?;
        let max_bytes = u32::try_from(limits.output).unwrap_or(u32::MAX);
        Ok(Self { shared: Arc::new(Shared { storage, keys: OnceLock::new() }), max_bytes })
    }

    pub fn locate_game() -> PathBuf {
        std::env::var_os("D2R_GAME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(DEFAULT_GAME))
    }

    pub fn locate() -> Result<Self> {
        Self::open(&Self::locate_game())
    }

    /// Every file of the `data` namespace, sorted by path.
    pub fn list(&mut self) -> Result<Vec<CascEntry>> {
        let list = self.shared.storage.list("").map_err(|e| casc_error("CASC catalogue", e))?;
        Ok(list
            .into_iter()
            .map(|e| CascEntry { path: e.path, size: e.size, ckey: e.content_key, available: e.available })
            .collect())
    }

    /// The canonical installation root the storage was opened from.
    pub fn game(&self) -> &Path {
        self.shared.storage.root()
    }

    /// The `Version` column of the active build.
    pub fn version(&self) -> &str {
        self.shared.storage.version()
    }

    /// Writes file `name` to `out` through [`stream_bounded`] and returns its content key (one
    /// entry: the catalogue key of the file). Write to a temporary file and keep it only on `Ok`.
    pub fn extract_to(&mut self, name: &str, out: &mut dyn std::io::Write) -> Result<Vec<[u8; 16]>> {
        let rel = resource_path(name)?;
        let rel = rel.to_str().ok_or_else(|| Error("CASC resource path is not UTF-8".into()))?;
        stream_bounded(&self.shared.storage, rel, self.max_bytes as usize, out).map_err(|e| casc_error(rel, e))?;
        Ok(self.keys()?.get(&rel.to_ascii_lowercase()).copied().into_iter().collect())
    }

    /// The SHA-256 of the installation's `.build.info` (the storage opens only with this build), a
    /// cheap key for caches of extracted files: a patch rewrites `.build.info`.
    pub fn build_key(game: &Path) -> Result<[u8; 32]> {
        casc_reader::build_info_sha256(game).map_err(|e| casc_error(game.display(), e))
    }

    /// A second reader on the same open storage. The storage takes `&self` for reads, so readers on
    /// different threads do not wait for each other.
    pub fn share(&self) -> CascSource {
        CascSource { shared: self.shared.clone(), max_bytes: self.max_bytes }
    }

    /// Builds the catalogue key table [`Self::read_raw_ckey`] needs now (GameFiles
    /// calls it on its background storage open, so the first read does not pay for it).
    pub fn prepare_keys(&self) -> Result<()> {
        self.keys().map(|_| ())
    }

    fn keys(&self) -> Result<&HashMap<String, [u8; 16]>> {
        self.shared
            .keys
            .get_or_init(|| {
                let list = self.shared.storage.list("").map_err(|e| format!("CASC catalogue: {e}"))?;
                Ok(list.into_iter().map(|e| (e.path, e.content_key)).collect())
            })
            .as_ref()
            .map_err(|e| Error(e.clone()))
    }

    /// loadperf Report 90: [`Self::read_raw`] plus the content key of the catalogue row of `name` (`Some` when
    /// the catalogue lists the path). The read resolves the path's spans through TVFS, ENCODING and the local index of
    /// the opened build, so the bytes are the ones that build places for that row; with `D2R_CASC_VERIFY=1` every span
    /// is also hashed against its content key (off by default, as the former native reader's switch).
    pub fn read_raw_ckey(&mut self, name: &str) -> Result<(Vec<u8>, Option<[u8; 16]>)> {
        let rel = resource_path(name)?;
        let rel = rel.to_str().ok_or_else(|| Error("CASC resource path is not UTF-8".into()))?;
        let bytes = self.shared.storage.read_bounded(rel, self.max_bytes as usize).map_err(|e| casc_error(rel, e))?;
        let key = self.keys()?.get(&rel.to_ascii_lowercase()).copied();
        Ok((bytes, key))
    }

    pub fn read_raw(&mut self, name: &str) -> Result<Vec<u8>> {
        let rel = resource_path(name)?;
        let rel = rel.to_str().ok_or_else(|| Error("CASC resource path is not UTF-8".into()))?;
        self.shared.storage.read_bounded(rel, self.max_bytes as usize).map_err(|e| casc_error(rel, e))
    }
}

impl AssetSource for CascSource {
    fn read(&mut self, name: &str) -> Result<AssetBytes> {
        let rel = resource_path(name)?.to_string_lossy().replace('\\', "/");
        let data = self.read_raw(&rel)?;
        Ok(AssetBytes::new(rel, data))
    }
}
