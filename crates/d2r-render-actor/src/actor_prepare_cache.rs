//! The controlled preparations of the player hair, skin and
//! armour programs (`prepare_controlled_graphics` / `prepare_controlled_compute`, the
//! in-process Iridia translation of `ActorHairPrograms::prepare` and `SkinPrograms::prepare`)
//! kept on disk, like the particle pairs of `map_particles::pair_cache`. The first start
//! translates and stores; later starts load the stored preparation.
//!
//! `D2R_STARTUP=0` (diagnostic) turns it off with the prewarm.
//!
//! Directory: the one given to [`enable`], else `actor` beside the particle pair cache when
//! the process turned that on (the viewer does), else off. Off = always translate (tests and
//! tools, unless a test points its own thread at a directory).
//!
//! Key = SHA-256 over [`VERSION`], the Iridia converter identity (`lift::converter_identity`:
//! adapter and compute revisions, patched crate directories, consumed build identity or the
//! translator source identity (start; before: the executable's SHA-256)), the kind, the profile, the source identities (resource and DXBC
//! digests), the caller contracts (the fragment one after the null-image projection), the sealed
//! null-image fixture rows, the draw contract and the target. Entry `<key>.json` = a 64-byte field,
//! then the serialized preparation; written to a temporary file and renamed. Anything refused
//! translates again and rewrites the entry. The cache has the trust of the executable's folder.
//!
//! deps 1209 (user rule 2026-12-09: no hashing of data at load time or at runtime; the risk of
//! a damaged file on disk is accepted): a load computes no SHA-256 and no zstd content checksum, and
//! never runs `validate_artifact`. Validation is a store-time step (cache build time): only a
//! preparation that passed it is stored, and it is stored marked: a bundle entry with a
//! `validated:<key>` record holding its body length, a loose entry with [`STORE_MARK`] in
//! the 64-byte field. A load accepts only a marked entry that parses and whose profile and source
//! identities compare equal (structure only); an unmarked entry (written before 1209) is a miss and
//! is translated and stored again, marked. Writers still emit the bundle digest and the frame
//! checksum (cache build time) for readers before 1209.

use d2r_shader_iridia::{PreparedGraphics, PreparedShader, SourceShader};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::RwLock;
use std::io::Read as _;
use structured_zstd::decoding::{ContentChecksum, StreamingDecoder};
use structured_zstd::encoding::{CompressionLevel, StreamingEncoder};

/// Bump when the stored bytes change for the same inputs and converter identity.
pub const VERSION: u32 = 1;

const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];
const BUNDLE_FILE: &str = "bundle1204.zstb";
const BUNDLE_MAGIC: &[u8; 8] = b"D2A1121\0";
/// Bundle record `validated:<key>` = entry `<key>` passed its validation when
/// it was stored; the value is that entry's body length (u64 LE), so a body another build wrote
/// over it later is validated again. Readers before 1209 never look such a record up.
const VALIDATED_PREFIX: &str = "validated:";

/// A loose entry validated when it was stored carries these 64 bytes in place of
/// the hex digest field (never hex, so never a digest; readers before 1209 see a mismatch and translate).
pub const STORE_MARK: &[u8; 64] = b"actor entry validated when stored...............................";

/// Test only: the writer's frame carries the XXH64 checksum flag (frame header
/// descriptor bit 2) and a content size equal to `plain_len`. Loads never consult it.
#[cfg(test)]
fn zstd_content_checked(compressed: &[u8], plain_len: usize) -> bool {
    if compressed.len() < 6 || compressed[..4] != ZSTD_MAGIC || compressed[4] & 0x04 == 0 {
        return false;
    }
    // Guarded like every structured-zstd call (root 1209); the header was parsed by the decode already.
    let size = std::panic::catch_unwind(|| structured_zstd::decoding::read_frame_content_size(compressed));
    matches!(size, Ok(Ok(structured_zstd::decoding::FrameContentSize::Known(n))) if n == plain_len as u64)
}

/// One zstd frame of `plain` with the content size and the XXH64 content checksum in
/// it, so a reader verifies the content while decoding. None when the encoder fails or panics (root
/// A codec panic never takes the client down).
fn zstd_checked_frame(plain: &[u8], level: i32) -> Option<Vec<u8>> {
    use std::io::Write;
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Option<Vec<u8>> {
        let mut enc = StreamingEncoder::new(Vec::new(), CompressionLevel::from_level(level));
        enc.set_pledged_content_size(plain.len() as u64).ok()?;
        enc.set_content_checksum(true).ok()?;
        enc.write_all(plain).ok()?;
        enc.finish().ok()
    }))
    .ok()
    .flatten()
}

/// Compress `actor` cached preparations with Zstd level 5 (`D2R_ACTOR_COMPRESS=0`: raw JSON).
/// Transparently reads both Zstd-compressed entries (magic `28 B5 2F FD`) and legacy uncompressed `[hex64 || json]` entries.
pub fn actor_compress_on() -> bool {
    std::env::var("D2R_ACTOR_COMPRESS").map_or(true, |v| v.trim() != "0")
}

/// loadperf Report 72: pack all `actor` preparations into a single solid Zstd-5 file
/// `actor/bundle.zstb` instead of loose `<sha>.json` files (`D2R_ACTOR_BUNDLE=0`:
/// loose files, as before). Always falls back to reading legacy `<sha>.json` files on bundle miss.
pub fn actor_bundle_on() -> bool {
    #[cfg(test)]
    if let Some(v) = TEST_BUNDLE.with(|c| c.get()) {
        return v;
    }
    std::env::var("D2R_ACTOR_BUNDLE").map_or(true, |v| v.trim() != "0")
}

#[cfg(test)]
thread_local! {
    static TEST_BUNDLE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[derive(Default)]
struct BundleMem {
    stamp: Option<(u64, std::time::SystemTime)>,
    entries: std::collections::BTreeMap<String, Vec<u8>>,
}

fn bundle_cache() -> &'static std::sync::Mutex<std::collections::HashMap<PathBuf, BundleMem>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<PathBuf, BundleMem>>> = std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Release the decompressed in-memory actor preparation bundles. Later lookups reload
/// the compressed archive from disk on demand.
pub fn release_memory() -> usize {
    let mut cache = bundle_cache().lock().unwrap_or_else(|p| p.into_inner());
    let freed: usize = cache
        .values()
        .map(|st| st.entries.iter().map(|(k, v)| k.len() + v.len()).sum::<usize>())
        .sum();
    cache.clear();
    cache.shrink_to_fit();
    freed
}

fn bundle_stamp(path: &Path) -> Option<(u64, std::time::SystemTime)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()?))
}

fn decode_bundle(raw: &[u8]) -> Option<std::collections::BTreeMap<String, Vec<u8>>> {
    let mut plain = Vec::new();
    // A decoder panic on a damaged bundle is a miss, not a crash (root 1209).
    let decoded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut frames = StreamingDecoder::new(raw);
        frames.decoder_mut().set_content_checksum(ContentChecksum::None);
        frames.read_to_end(&mut plain).map(drop)
    }));
    if decoded.is_err() {
        eprintln!("actor: zstd decoder panicked on the bundle; treated as a miss");
    }
    decoded.ok()?.ok()?;
    // No checksum pass above and no SHA-256 of the 64-byte digest field here (written
    // at cache build time, never compared on load); the structure checks below stay.
    let body = plain.get(64..)?;
    if body.len() < 12 || &body[..8] != BUNDLE_MAGIC {
        return None;
    }
    let count = u32::from_le_bytes(body[8..12].try_into().ok()?) as usize;
    let mut at = 12usize;
    let mut map = std::collections::BTreeMap::new();
    for _ in 0..count {
        let klen = u32::from_le_bytes(body.get(at..at + 4)?.try_into().ok()?) as usize;
        at += 4;
        let key = std::str::from_utf8(body.get(at..at + klen)?).ok()?.to_owned();
        at += klen;
        let vlen = u32::from_le_bytes(body.get(at..at + 4)?.try_into().ok()?) as usize;
        at += 4;
        let val = body.get(at..at + vlen)?.to_vec();
        at += vlen;
        map.insert(key, val);
    }
    if at != body.len() {
        return None;
    }
    Some(map)
}

fn encode_bundle(map: &std::collections::BTreeMap<String, Vec<u8>>) -> Option<Vec<u8>> {
    let cap = 12 + map.iter().map(|(k, v)| 8 + k.len() + v.len()).sum::<usize>();
    let mut body = Vec::with_capacity(cap);
    body.extend_from_slice(BUNDLE_MAGIC);
    body.extend_from_slice(&(map.len() as u32).to_le_bytes());
    for (k, v) in map {
        body.extend_from_slice(&(k.len() as u32).to_le_bytes());
        body.extend_from_slice(k.as_bytes());
        body.extend_from_slice(&(v.len() as u32).to_le_bytes());
        body.extend_from_slice(v);
    }
    // The digest stays in the format (computed here, at cache build time) for readers before 1209;
    // readers since 1209 never compare it.
    let mut plain = d2r_shader_iridia::sha256(&body).into_bytes();
    plain.extend_from_slice(&body);
    // Content size and XXH64 checksum in the frame (written at cache build time, not checked on load).
    // An encoder failure or panic skips the bundle write (None) instead of crashing (root 1209).
    let compressed = zstd_checked_frame(&plain, 5);
    if compressed.is_none() {
        eprintln!("actor: zstd encoder failed; bundle write skipped");
    }
    compressed
}

/// The entry body for `key_hex` from the bundle, with whether it was validated when stored
/// (deps 1209: its `validated:` record names this body's length).
fn bundle_load_body(dir: &Path, key_hex: &str) -> Option<(Vec<u8>, bool)> {
    let path = dir.join(BUNDLE_FILE);
    let stamp = bundle_stamp(&path)?;
    let canon = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let mut cache = bundle_cache().lock().unwrap_or_else(|p| p.into_inner());
    let st = cache.entry(canon).or_default();
    if st.stamp != Some(stamp) {
        let raw = std::fs::read(&path).ok()?;
        let decoded = decode_bundle(&raw)?;
        st.entries = decoded;
        st.stamp = Some(stamp);
    }
    let body = st.entries.get(key_hex)?.clone();
    let marked = st
        .entries
        .get(&format!("{VALIDATED_PREFIX}{key_hex}"))
        .is_some_and(|m| m[..] == (body.len() as u64).to_le_bytes()[..]);
    Some((body, marked))
}

/// `validated` = the entry passed its validation now (cache build time); it is
/// recorded beside the entry, or a stale record removed.
fn bundle_store_body(dir: &Path, key_hex: &str, body: Vec<u8>, validated: bool) -> bool {
    let _ = std::fs::create_dir_all(dir);
    let path = dir.join(BUNDLE_FILE);
    let canon = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let mut cache = bundle_cache().lock().unwrap_or_else(|p| p.into_inner());
    let st = cache.entry(canon).or_default();
    if let Some(stamp) = bundle_stamp(&path) {
        if st.stamp != Some(stamp) {
            if let Some(decoded) = std::fs::read(&path).ok().and_then(|r| decode_bundle(&r)) {
                st.entries = decoded;
                st.stamp = Some(stamp);
            }
        }
    }
    let mark_key = format!("{VALIDATED_PREFIX}{key_hex}");
    if validated {
        st.entries.insert(mark_key, (body.len() as u64).to_le_bytes().to_vec());
    } else {
        st.entries.remove(&mark_key);
    }
    st.entries.insert(key_hex.to_owned(), body);
    let Some(out) = encode_bundle(&st.entries) else { return false };
    static N: AtomicUsize = AtomicUsize::new(0);
    let tmp = dir.join(format!(".bundle1204.{}-{}.tmp", std::process::id(), N.fetch_add(1, Relaxed)));
    if std::fs::write(&tmp, &out).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    let ok = std::fs::rename(&tmp, &path).is_ok()
        || (std::fs::remove_file(&path).is_ok() && std::fs::rename(&tmp, &path).is_ok());
    if ok {
        st.stamp = bundle_stamp(&path);
        true
    } else {
        let _ = std::fs::remove_file(&tmp);
        false
    }
}

static DIR: RwLock<Option<PathBuf>> = RwLock::new(None);
static HITS: AtomicUsize = AtomicUsize::new(0);
static STORED: AtomicUsize = AtomicUsize::new(0);
static REFUSED: AtomicUsize = AtomicUsize::new(0);

/// Turn the cache on for this process with `dir` (created on the first store). The first call wins.
pub fn enable(dir: PathBuf) {
    let mut d = DIR.write().unwrap_or_else(|p| p.into_inner());
    if d.is_none() {
        *d = Some(dir);
    }
}

#[cfg(test)]
thread_local! {
    static TEST_DIR: std::cell::RefCell<Option<Option<PathBuf>>> = const { std::cell::RefCell::new(None) };
}

/// Test only: preparations on this thread use `dir` (None = off); other threads are unaffected.
#[cfg(test)]
pub(crate) fn set_for_test(dir: Option<PathBuf>) {
    TEST_DIR.with(|d| *d.borrow_mut() = Some(dir));
}

/// The cache directory for a preparation on this thread (None = off).
pub fn current() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(d) = TEST_DIR.with(|d| d.borrow().clone()) {
        return d;
    }
    if !enabled_by_env() {
        return None;
    }
    if let Some(d) = DIR.read().unwrap_or_else(|p| p.into_inner()).clone() {
        return Some(d);
    }
    #[cfg(feature = "map-particles")]
    if let Some(p) = crate::map_particles::pair_cache::current() {
        return p.parent().map(|d| d.join("actor"));
    }
    None
}

/// Diagnostic: `D2R_STARTUP=0` turns the cache and the player program prewarm off (the
/// earlier behaviour: translate on the path to the first player draw). Default on.
pub fn enabled_by_env() -> bool {
    std::env::var("D2R_STARTUP").map_or(true, |v| v != "0")
}

/// (loaded, translated and stored, refused) since the start.
pub fn counts() -> (usize, usize, usize) {
    (HITS.load(Relaxed), STORED.load(Relaxed), REFUSED.load(Relaxed))
}

fn converter_identity() -> Option<&'static str> {
    #[cfg(feature = "map-display")]
    return Some(crate::lift::converter_identity());
    #[allow(unreachable_code)]
    None
}

/// One preparation's cache entry.
struct Entry {
    path: PathBuf,
    key_hex: String,
}

fn entry(dir: &Path, key: &Value) -> Option<Entry> {
    let key = serde_json::to_vec(&json!({"version": VERSION, "converter": converter_identity()?, "key": key})).ok()?;
    let key_hex = d2r_shader_iridia::sha256(&key);
    Some(Entry { path: dir.join(format!("{key_hex}.json")), key_hex })
}

impl Entry {
    /// Only an entry validated when stored (bundle record or [`STORE_MARK`]) is
    /// passed to `accept`, which compares identities (no validation, no hash); an unmarked one is a miss.
    fn load<T: DeserializeOwned>(&self, accept: impl FnOnce(&T) -> bool) -> Option<T> {
        // loadperf Report 72: check solid `bundle.zstb` first, then fall back to legacy loose `<sha>.json`.
        if actor_bundle_on() {
            if let Some(dir) = self.path.parent() {
                if let Some((body, marked)) = bundle_load_body(dir, &self.key_hex) {
                    let r = if marked { serde_json::from_slice::<T>(&body).ok().filter(|p| accept(p)) } else { None };
                    match &r {
                        Some(_) => HITS.fetch_add(1, Relaxed),
                        None => REFUSED.fetch_add(1, Relaxed),
                    };
                    return r;
                }
            }
        }
        let raw = std::fs::read(&self.path).ok()?;
        let r = (|| {
            let bytes = if raw.starts_with(&ZSTD_MAGIC) {
                let mut plain = Vec::new();
                let decoded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let mut frames = StreamingDecoder::new(raw.as_slice());
                    frames.decoder_mut().set_content_checksum(ContentChecksum::None);
                    frames.read_to_end(&mut plain).map(drop)
                }));
                if decoded.is_err() {
                    eprintln!("actor: zstd decoder panicked on an entry; treated as a miss");
                }
                decoded.ok()?.ok()?;
                plain
            } else {
                raw
            };
            // The field is the store mark or a digest; a digest is never compared.
            let (field, body) = (bytes.get(..64)?, bytes.get(64..)?);
            if field != &STORE_MARK[..] {
                return None;
            }
            let p: T = serde_json::from_slice(body).ok()?;
            accept(&p).then_some(p)
        })();
        match &r {
            Some(_) => HITS.fetch_add(1, Relaxed),
            None => REFUSED.fetch_add(1, Relaxed),
        };
        r
    }
    /// Best effort: a failed write leaves no entry. `validated`: `p` passed its validation now (cache
    /// build time). deps 1209: only a validated preparation is stored, and it is stored marked
    /// (a refused one would be a miss on every load).
    fn store<T: Serialize>(&self, p: &T, validated: bool) {
        if !validated {
            return;
        }
        let Ok(body) = serde_json::to_vec(p) else { return };
        let Some(dir) = self.path.parent() else { return };
        if actor_bundle_on() {
            if bundle_store_body(dir, &self.key_hex, body, validated) {
                STORED.fetch_add(1, Relaxed);
            }
            return;
        }
        let _ = std::fs::create_dir_all(dir);
        static N: AtomicUsize = AtomicUsize::new(0);
        let tmp = self.path.with_extension(format!("{}-{}.tmp", std::process::id(), N.fetch_add(1, Relaxed)));
        // The store mark in place of the digest field (no hash on load).
        let mut plain = STORE_MARK.to_vec();
        plain.extend_from_slice(&body);
        let out = if actor_compress_on() {
            // Content size and XXH64 checksum in the frame (cache build time; not checked on load).
            // An encoder failure or panic stores the entry uncompressed (the reader accepts both) instead of crashing (root 1209).
            match zstd_checked_frame(&plain, 5) {
                Some(compressed) => compressed,
                None => {
                    eprintln!("actor: zstd encoder failed; entry stored uncompressed");
                    plain
                }
            }
        } else {
            plain
        };
        if std::fs::write(&tmp, &out).is_ok() && std::fs::rename(&tmp, &self.path).is_ok() {
            STORED.fetch_add(1, Relaxed);
        } else {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

/// A graphics pair: the stored preparation for `key` when it passes the checks, else
/// `make()` (which must return a preparation already checked by `validate_for_profile`),
/// stored for the next start. `key` holds every input of `make` except the source identities.
pub fn graphics(
    dir: Option<&Path>,
    profile: &str,
    vs: &SourceShader,
    ps: &SourceShader,
    key: Value,
    make: impl FnOnce() -> d2r_shader_iridia::Result<PreparedGraphics>,
) -> d2r_shader_iridia::Result<PreparedGraphics> {
    let e = dir.and_then(|d| entry(d, &json!({"kind": "graphics", "profile": profile, "vertex": vs.identity(), "fragment": ps.identity(), "inputs": key})));
    // A marked entry (validated when stored) is checked by identity only (no
    // validate_artifact, no hash); an unmarked one never reaches this (a miss).
    let accept = |p: &PreparedGraphics| p.profile == profile && p.vertex.identity().source == *vs.identity() && p.fragment.identity().source == *ps.identity();
    if let Some(p) = e.as_ref().and_then(|e| e.load::<PreparedGraphics>(accept)) {
        return Ok(p);
    }
    let p = make()?;
    if let Some(e) = e {
        // Validated at cache build time; a pass marks the entry for later loads.
        let validated = p.validate_for_profile(profile, vs.identity(), ps.identity()).is_ok();
        e.store(&p, validated);
    }
    Ok(p)
}

/// A compute program: as [`graphics`], checked by source identity and `validate_artifact`.
pub fn compute(
    dir: Option<&Path>,
    profile: &str,
    cs: &SourceShader,
    key: Value,
    make: impl FnOnce() -> d2r_shader_iridia::Result<PreparedShader>,
) -> d2r_shader_iridia::Result<PreparedShader> {
    let e = dir.and_then(|d| entry(d, &json!({"kind": "compute", "profile": profile, "source": cs.identity(), "inputs": key})));
    // A marked entry is checked by source identity only (no validate_artifact, no hash).
    if let Some(p) = e.as_ref().and_then(|e| e.load::<PreparedShader>(|p| &p.identity().source == cs.identity())) {
        return Ok(p);
    }
    let p = make()?;
    if let Some(e) = e {
        // Validated at cache build time; a pass marks the entry for later loads.
        let validated = p.validate_artifact().is_ok();
        e.store(&p, validated);
    }
    Ok(p)
}

/// One line for the start log (None when the cache is off).
pub fn summary() -> Option<String> {
    let dir = current()?;
    let (h, s, r) = counts();
    Some(format!("player program cache {}: {h} loaded, {s} translated and stored, {r} refused", dir.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    // The entry tests also increment the process-wide counters used by the parity test.
    // Serialize these three writers, without changing the environment or resetting counters.
    struct CacheTest {
        dir: PathBuf,
        _lock: std::sync::MutexGuard<'static, ()>,
    }

    impl CacheTest {
        fn new(bundled: bool) -> Self {
            static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
            let lock = LOCK.lock().unwrap_or_else(|p| p.into_inner());
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir =
                std::env::temp_dir().join(format!("d2r-actor-{}-{nonce}", std::process::id()));
            std::fs::create_dir(&dir).unwrap();
            TEST_BUNDLE.set(Some(bundled));
            Self {
                dir: dir.canonicalize().unwrap(),
                _lock: lock,
            }
        }

        // Force a disk read even if the replacement has the same size and timestamp.
        fn evict_bundle(&self) {
            bundle_cache()
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&self.dir);
        }
    }

    impl Drop for CacheTest {
        fn drop(&mut self) {
            TEST_DIR.set(None);
            TEST_BUNDLE.set(None);
            self.evict_bundle();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn bytes<T: Serialize>(t: &T) -> Vec<u8> {
        serde_json::to_vec(t).unwrap()
    }
    fn hair_bytes(p: &crate::map_hair::ActorHairPrograms) -> Vec<Vec<u8>> {
        vec![
            bytes(&p.depth),
            bytes(&p.opaque),
            bytes(p.weighted.as_ref().unwrap()),
            bytes(&p.mips),
        ]
    }
    fn skin_bytes(p: &crate::map_skin::SkinPrograms) -> Vec<Vec<u8>> {
        vec![bytes(&p.skin), bytes(&p.lut)]
    }

    /// CPU: the hair and skin preparations served from the cache are byte-equal to a
    /// fresh translation (first start stores, second start loads, a damaged entry translates again).
    #[test]
    #[ignore = "needs the installed game (D2R_GAME_FILES) --include-ignored"]
    fn cached_preparations_equal_fresh() {
        use crate::map_hair::{ActorHairPrograms, HairShaders};
        use crate::map_skin::SkinPrograms;
        let game = d2r_assets::gamefiles::require();
        let mut src = d2r_assets::source::ExtractedFolder::new(game.mirror()).unwrap();
        let hair = HairShaders::read(&mut src).unwrap();
        let shaders = crate::map_skin::read_shaders(&mut src, &hair).unwrap();
        // The limits of the hair test (map_hair), which the mips compute needs.
        let mut l = wgpu::Limits::default();
        l.max_bind_groups = 4;
        l.max_bindings_per_bind_group = 1000;
        l.max_uniform_buffer_binding_size = 65536;
        l.max_storage_buffer_binding_size = 1 << 27;
        l.max_compute_invocations_per_workgroup = 1024;
        l.max_compute_workgroup_size_z = 64;
        let prepare = || {
            (
                hair_bytes(&ActorHairPrograms::prepare(&shaders, &l).unwrap()),
                skin_bytes(&SkinPrograms::prepare(&shaders, &l).unwrap()),
            )
        };
        set_for_test(None);
        let t = std::time::Instant::now();
        let fresh = prepare();
        let fresh_ms = t.elapsed().as_secs_f64() * 1e3;

        for bundled in [true, false] {
            let cache = CacheTest::new(bundled);
            set_for_test(Some(cache.dir.clone()));
            let check = |stage: &str, expected: (usize, usize, usize)| {
                cache.evict_bundle();
                let before = counts();
                let result = prepare();
                let after = counts();
                let delta = (after.0 - before.0, after.1 - before.1, after.2 - before.2);
                assert_eq!(
                    delta, expected,
                    "bundled={bundled} {stage}: hits, stores, refusals"
                );
                assert!(
                    result == fresh,
                    "bundled={bundled} {stage}: byte parity with fresh translation"
                );
            };
            check("first start", (0, 6, 0));
            let t = std::time::Instant::now();
            check("second start", (6, 0, 0));
            let cached_ms = t.elapsed().as_secs_f64() * 1e3;

            let files: Vec<_> = std::fs::read_dir(&cache.dir)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .collect();
            if bundled {
                let path = cache.dir.join(BUNDLE_FILE);
                assert_eq!(files, [path.clone()]);
                let mut entries =
                    decode_bundle(&std::fs::read(&path).unwrap()).expect("stored bundle");
                // Keep the frame and length mark valid, but break one preparation's JSON.
                let (_, body) = entries
                    .iter_mut()
                    .find(|(key, _)| !key.starts_with(VALIDATED_PREFIX))
                    .expect("bundle contains a preparation");
                body[0] = 0;
                std::fs::write(path, encode_bundle(&entries).unwrap()).unwrap();
            } else {
                assert_eq!(files.len(), 6);
                assert!(
                    files
                        .iter()
                        .all(|p| p.extension().is_some_and(|x| x == "json"))
                );
                // A flipped checksum byte is ignored on load. Truncate the actual entry.
                std::fs::write(&files[0], b"truncated").unwrap();
            }

            check("one damaged entry", (5, 1, 1));
            check("repaired cache", (6, 0, 0));
            println!("bundled={bundled} fresh {fresh_ms:.0} ms, cached {cached_ms:.0} ms");
        }
    }

    /// Zstd level-5 compressed `actor` entries round-trip and shrink markedly.
    /// A load hashes nothing (wrong digest or checksum still loads when marked),
    /// accepts only entries stored marked, and damaged structure is still a miss.
    #[test]
    fn actor_zstd_roundtrip_and_raw_compat() {
        let cache = CacheTest::new(false);
        let dir = cache.dir.clone();
        #[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
        struct Sample {
            wgsl: String,
            entries: Vec<u32>,
        }
        let payload = Sample {
            wgsl: "struct HairVertex { @location(0) pos: vec4<f32>, @location(1) nrm: vec4<f32> };\n".repeat(120),
            entries: (0..256).collect(),
        };
        let e = Entry { path: dir.join("sample.json"), key_hex: "sample".into() };
        e.store(&payload, false);
        assert!(!e.path.exists(), "a preparation that failed its validation is not stored");
        e.store(&payload, true);
        let disk = std::fs::read(&e.path).expect("stored entry");
        let raw_body = serde_json::to_vec(&payload).unwrap();
        assert!(disk.starts_with(&ZSTD_MAGIC), "default store writes Zstd frame");
        assert!(disk.len() * 4 < raw_body.len(), "Zstd level 5 shrinks WGSL JSON >= 4x ({} vs {})", disk.len(), raw_body.len());
        assert_eq!(disk[4] & 0x04, 0x04, "the writer still emits the content checksum");
        assert_eq!(e.load::<Sample>(|_| true), Some(payload.clone()), "marked entry loads");
        assert_eq!(e.load::<Sample>(|_| false), None, "the identity check still refuses");

        // The frame checksum is not computed on load: a changed checksum byte still loads.
        let mut sum = disk.clone();
        let last = sum.len() - 1;
        sum[last] ^= 0xFF;
        std::fs::write(&e.path, &sum).unwrap();
        assert_eq!(e.load::<Sample>(|_| true), Some(payload.clone()), "checksum not consulted on load");
        // Marked plain entry and marked frame without checksum (both forms load).
        let mut marked = STORE_MARK.to_vec();
        marked.extend_from_slice(&raw_body);
        std::fs::write(&e.path, &marked).unwrap();
        assert_eq!(e.load::<Sample>(|_| true), Some(payload.clone()), "marked plain entry");
        std::fs::write(&e.path, structured_zstd::encoding::compress_slice_to_vec(&marked, CompressionLevel::from_level(5))).unwrap();
        assert_eq!(e.load::<Sample>(|_| true), Some(payload.clone()), "marked frame without checksum");

        // Entries written before 1209 (`[sha256_hex || json]`, plain or framed) carry no mark: a miss,
        // translated and stored again (marked). Their digest is never hashed, right or wrong.
        let mut legacy = d2r_shader_iridia::sha256(&raw_body).into_bytes();
        legacy.extend_from_slice(&raw_body);
        std::fs::write(&e.path, &legacy).unwrap();
        assert_eq!(e.load::<Sample>(|_| true), None, "legacy plain entry: unmarked");
        std::fs::write(&e.path, structured_zstd::encoding::compress_slice_to_vec(&legacy, CompressionLevel::from_level(5))).unwrap();
        assert_eq!(e.load::<Sample>(|_| true), None, "legacy frame: unmarked");

        // Damaged structure is still refused (no panic).
        std::fs::write(&e.path, &disk[..disk.len() / 2]).unwrap();
        assert_eq!(e.load::<Sample>(|_| true), None, "truncated frame");
        std::fs::write(&e.path, &marked[..marked.len() - 3]).unwrap();
        assert_eq!(e.load::<Sample>(|_| true), None, "truncated JSON");
        std::fs::write(&e.path, &marked[..40]).unwrap();
        assert_eq!(e.load::<Sample>(|_| true), None, "shorter than the field");
        for i in (18..disk.len()).step_by(7) {
            let mut bad = disk.clone();
            bad[i] ^= 0x55;
            std::fs::write(&e.path, &bad).unwrap();
            let _ = e.load::<Sample>(|_| true);
        }
    }

    #[test]
    fn actor_bundle_roundtrip_and_legacy_compat() {
        let cache = CacheTest::new(true);
        let dir = cache.dir.clone();
        #[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
        struct Sample {
            wgsl: String,
            id: u32,
        }
        let p1 = Sample { wgsl: "fn vs_main() -> @builtin(position) vec4<f32> { return vec4(0.0); }\n".repeat(80), id: 1 };
        let p2 = Sample { wgsl: "fn fs_main() -> @location(0) vec4<f32> { return vec4(1.0); }\n".repeat(80), id: 2 };
        let e1 = Entry { path: dir.join("k1.json"), key_hex: "k1".into() };
        let e2 = Entry { path: dir.join("k2.json"), key_hex: "k2".into() };
        e1.store(&p1, true);
        e2.store(&p2, true);
        e2.store(&p1, false);

        // Only `bundle.zstb` exists on disk (no loose `.json` files).
        let names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec![BUNDLE_FILE.to_string()]);

        // Clear in-memory cache to verify full disk reload.
        cache.evict_bundle();
        assert_eq!(e1.load::<Sample>(|_| true), Some(p1.clone()));
        assert_eq!(e2.load::<Sample>(|_| true), Some(p2.clone()), "a refused preparation replaced nothing");
        let raw = std::fs::read(dir.join(BUNDLE_FILE)).unwrap();
        assert_eq!(raw[4] & 0x04, 0x04, "bundle frame carries the content checksum");
        let map = decode_bundle(&raw).expect("bundle");
        assert_eq!(map.len(), 4, "two entries and two validated records");
        // An entry written without a mark (another build) is a miss.
        bundle_store_body(&dir, "k1", serde_json::to_vec(&p1).unwrap(), false);
        cache.evict_bundle();
        assert_eq!(bundle_load_body(&dir, "k1").map(|(_, m)| m), Some(false), "re-stored unvalidated");
        assert_eq!(e1.load::<Sample>(|_| true), None, "unmarked entry: a miss");
        e1.store(&p1, true);
        {
            // A body another build wrote over a marked entry (different length) is not marked.
            let bpath = dir.join(BUNDLE_FILE);
            let mut map = decode_bundle(&std::fs::read(&bpath).unwrap()).expect("bundle");
            map.insert("k1".into(), b"{\"wgsl\":\"y\",\"id\":1}".to_vec());
            std::fs::write(&bpath, encode_bundle(&map).unwrap()).unwrap();
        }
        cache.evict_bundle();
        assert_eq!(bundle_load_body(&dir, "k1").map(|(_, m)| m), Some(false), "length differs: not marked");
        e1.store(&p1, true);
        cache.evict_bundle();
        assert_eq!(bundle_load_body(&dir, "k1").map(|(_, m)| m), Some(true));

        // No hash on load: a wrong bundle digest, in a frame with or without the checksum, still decodes;
        // a changed checksum byte still decodes.
        let plain_of = |m: &std::collections::BTreeMap<String, Vec<u8>>, wrong: bool| {
            let mut body = BUNDLE_MAGIC.to_vec();
            body.extend_from_slice(&(m.len() as u32).to_le_bytes());
            for (k, v) in m {
                body.extend_from_slice(&(k.len() as u32).to_le_bytes());
                body.extend_from_slice(k.as_bytes());
                body.extend_from_slice(&(v.len() as u32).to_le_bytes());
                body.extend_from_slice(v);
            }
            let mut plain = d2r_shader_iridia::sha256(&body).into_bytes();
            if wrong {
                plain[0] = if plain[0] == b'0' { b'1' } else { b'0' };
            }
            plain.extend_from_slice(&body);
            plain
        };
        let mut m = std::collections::BTreeMap::new();
        m.insert("k1".to_string(), serde_json::to_vec(&p1).unwrap());
        let legacy_plain = plain_of(&m, false);
        let legacy_z = structured_zstd::encoding::compress_slice_to_vec(&legacy_plain, CompressionLevel::from_level(5));
        assert!(!zstd_content_checked(&legacy_z, legacy_plain.len()));
        assert_eq!(decode_bundle(&legacy_z).map(|m| m.len()), Some(1), "legacy bundle decodes");
        let bad = plain_of(&m, true);
        assert_eq!(decode_bundle(&structured_zstd::encoding::compress_slice_to_vec(&bad, CompressionLevel::from_level(5))), Some(m.clone()), "wrong digest, no checksum");
        let checked = zstd_checked_frame(&bad, 5).unwrap();
        assert_eq!(decode_bundle(&checked), Some(m.clone()), "wrong digest, checksummed frame");
        let mut sum = checked.clone();
        let last = sum.len() - 1;
        sum[last] ^= 0xFF;
        assert_eq!(decode_bundle(&sum), Some(m.clone()), "checksum not consulted on load");
        // A bundle written before 1209 has no validated records: its entries are misses.
        std::fs::write(dir.join(BUNDLE_FILE), &legacy_z).unwrap();
        cache.evict_bundle();
        assert_eq!(e1.load::<Sample>(|_| true), None, "legacy bundle entries are unmarked");
        e1.store(&p1, true);
        e2.store(&p2, true);
        cache.evict_bundle();
        assert_eq!(e1.load::<Sample>(|_| true), Some(p1.clone()), "stored again, marked");

        // A loose `<key>.json` from before 1209 (no mark) is a miss on bundle miss; a marked one loads.
        let p3 = Sample { wgsl: "legacy".into(), id: 3 };
        let raw3 = serde_json::to_vec(&p3).unwrap();
        let mut legacy = d2r_shader_iridia::sha256(&raw3).into_bytes();
        legacy.extend_from_slice(&raw3);
        let e3 = Entry { path: dir.join("k3.json"), key_hex: "k3".into() };
        std::fs::write(&e3.path, &legacy).unwrap();
        assert_eq!(e3.load::<Sample>(|_| true), None, "unmarked loose entry");
        let mut marked3 = STORE_MARK.to_vec();
        marked3.extend_from_slice(&raw3);
        std::fs::write(&e3.path, &marked3).unwrap();
        assert_eq!(e3.load::<Sample>(|_| true), Some(p3));

        // A damaged bundle structure is refused cleanly.
        let bpath = dir.join(BUNDLE_FILE);
        let good = std::fs::read(&bpath).unwrap();
        std::fs::write(&bpath, &good[..good.len() / 2]).unwrap();
        cache.evict_bundle();
        assert_eq!(e1.load::<Sample>(|_| true), None, "truncated bundle");
        let mut short = plain_of(&m, false);
        short.truncate(short.len() - 2);
        assert!(decode_bundle(&zstd_checked_frame(&short, 5).unwrap()).is_none(), "record cut short");
        let mut extra = plain_of(&m, false);
        extra.push(0);
        assert!(decode_bundle(&zstd_checked_frame(&extra, 5).unwrap()).is_none(), "trailing bytes");
    }
}

/// root 1209: a damaged actor bundle is a miss (None), never a panic.
#[cfg(test)]
mod panic_guard_tests {
    use super::*;

    fn damaged_frames() -> (Vec<u8>, Vec<Vec<u8>>) {
        let plain: Vec<u8> = (0..20_000u32).flat_map(|i| (i.wrapping_mul(2_654_435_761) >> 7).to_le_bytes()).collect();
        let good = structured_zstd::encoding::compress_slice_to_vec(&plain, structured_zstd::encoding::CompressionLevel::from_level(1));
        let truncated = good[..good.len() / 2].to_vec();
        let mut garbage = vec![0x28, 0xB5, 0x2F, 0xFD];
        garbage.extend_from_slice(&[0xFF; 64]);
        let mut flipped = good.clone();
        let mid = flipped.len() / 2;
        flipped[mid] ^= 0x55;
        (plain, vec![truncated, garbage, flipped])
    }

    #[test]
    fn damaged_actor_bundle_is_a_miss() {
        let (_, damaged) = damaged_frames();
        for (i, bad) in damaged.iter().enumerate() {
            assert!(decode_bundle(bad).is_none(), "damaged case {i}");
        }
    }
}
