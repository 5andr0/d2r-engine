//! Copy of the project's own d2r-shader-iridia source.rs (source identity and authenticated
//! original slices; no translation code). The translator rebuilds the same SourceShader from
//! [`SourceShader::from_authenticated_slice`].
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub fn sha256(bytes: &[u8]) -> String { format!("{:x}", Sha256::digest(bytes)) }

/// Game-version tolerance (`D2R_VERSION_TOLERANT=1`): when an original
/// shader resource differs from the pinned one (another D2R patch), find the pinned program
/// container anywhere in the installed resource; failing that, keep the container at the
/// pinned offset (the installed program). Every fallback prints a `VERSION WARN` line.
pub fn tolerant_dxbc<'a>(path: &str, resource: &'a [u8], offset: usize, byte_count: usize, want: &str) -> Option<&'a [u8]> {
    if std::env::var_os("D2R_VERSION_TOLERANT").is_none_or(|v| v.is_empty() || v == "0") {
        return None;
    }
    let container = |at: usize| -> Option<&'a [u8]> {
        let head = resource.get(at..at + 32)?;
        if &head[..4] != b"DXBC" { return None; }
        let n = u32::from_le_bytes(head[24..28].try_into().ok()?) as usize;
        resource.get(at..at.checked_add(n)?)
    };
    let mut at = 0;
    while let Some(i) = resource.get(at..).and_then(|r| r.windows(4).position(|w| w == b"DXBC")) {
        if let Some(c) = container(at + i).filter(|c| sha256(c) == want) {
            eprintln!("VERSION WARN: {path}: installed resource differs from the pinned one; pinned program {} found at offset {} (pinned offset {offset})", &want[..12.min(want.len())], at + i);
            return Some(c);
        }
        at += i + 4;
    }
    let c = container(offset).or_else(|| resource.get(offset..offset.checked_add(byte_count)?).filter(|c| c.starts_with(b"DXBC")))?;
    eprintln!("VERSION WARN: {path}: pinned program {} not in the installed resource; using the installed program at offset {offset} ({} bytes) - its output may differ", &want[..12.min(want.len())], c.len());
    Some(c)
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all="snake_case")]
pub enum Stage { Vertex, Fragment, Compute, Hull, Domain }

/// Both resource and original complete DXBC-container identities are mandatory.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SourceIdentity {
    pub path: String,
    pub resource_sha256: String,
    pub resource_bytes: u64,
    pub offset: u64,
    pub byte_count: u64,
    pub dxbc_sha256: String,
    pub stage: Stage,
}
impl SourceIdentity {
    pub fn validate(&self) -> Result<()> {
        if self.path.is_empty() || self.path.len() > 1024 || self.path.starts_with('/')
            || self.path.contains('\\') || self.path.split('/').any(|s| s.is_empty() || s==".." || s==".")
            || self.path.contains(':') {
            return Err(Error::Invalid("relative source resource path".into()));
        }
        for h in [&self.resource_sha256, &self.dxbc_sha256] {
            if h.len()!=64 || !h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
                return Err(Error::Invalid("canonical lowercase SHA-256".into()));
            }
        }
        if self.resource_bytes > 128*1024*1024 || self.byte_count<32 || self.byte_count>4*1024*1024
            || self.offset.checked_add(self.byte_count).is_none_or(|e| e>self.resource_bytes) {
            return Err(Error::Invalid("bounded original resource/slice extent".into()));
        }
        Ok(())
    }
}

/// Immutable authenticated source slice. It cannot be constructed from
/// unauthenticated bytes or mutated after hashing.
#[derive(Clone, Debug)]
pub struct SourceShader { identity: SourceIdentity, bytes: Arc<[u8]> }
impl SourceShader {
    pub fn identity(&self) -> &SourceIdentity { &self.identity }
    pub fn bytes(&self) -> &[u8] { &self.bytes }
    pub fn shared_bytes(&self) -> Arc<[u8]> { Arc::clone(&self.bytes) }
}

pub fn extract_original(identity: &SourceIdentity, read: impl FnOnce(&str)->Result<Vec<u8>>) -> Result<SourceShader> {
    identity.validate()?;
    let resource=read(&identity.path)?;
    extract_checked(identity, &resource, || sha256(&resource))
}

/// The checks of [`extract_original`] over resource bytes already in memory. `resource_sha256` is
/// asked only when the extent matches and returns the SHA-256 of exactly `resource`; the identity is
/// validated by the caller.
fn extract_checked(identity: &SourceIdentity, resource: &[u8], resource_sha256: impl FnOnce()->String) -> Result<SourceShader> {
    let sha=(resource.len() as u64==identity.resource_bytes).then(resource_sha256);
    if sha.as_deref()!=Some(identity.resource_sha256.as_str()) {
        if let Some(c)=tolerant_dxbc(&identity.path,resource,identity.offset as usize,identity.byte_count as usize,&identity.dxbc_sha256) {
            // The identity describes the installed bytes (another D2R build), so every later
            // provenance check compares against what is actually lifted.
            let offset=c.as_ptr() as usize-resource.as_ptr() as usize;
            let resource_sha256=sha.unwrap_or_else(|| sha256(resource));
            let actual=SourceIdentity { resource_sha256, resource_bytes:resource.len() as u64, offset:offset as u64, byte_count:c.len() as u64, dxbc_sha256:sha256(c), ..identity.clone() };
            return Ok(SourceShader { identity:actual, bytes:Arc::from(c) });
        }
        return Err(Error::Identity("full original resource extent/hash".into()));
    }
    let end=identity.offset.checked_add(identity.byte_count).ok_or_else(||Error::Invalid("slice overflow".into()))?;
    let slice=resource.get(identity.offset as usize..end as usize).ok_or_else(||Error::Invalid("slice extent".into()))?;
    if slice.get(..4)!=Some(b"DXBC") || span_sha256(&identity.resource_sha256, identity.offset, slice)!=identity.dxbc_sha256 {
        return Err(Error::Identity("original complete-container slice/hash".into()));
    }
    Ok(SourceShader { identity:identity.clone(), bytes:Arc::from(slice) })
}

// ---------------------------------------------------------------------------------------------
// No large-data hashing on load. A shader source used to hash its container twice per extract (the
// caller built the identity with [`sha256`], then [`extract_original`] hashed a copy of the same
// bytes again), about 25 extracts of multi-MB containers per world join. The helpers below compute
// the same SHA-256 values at most once: per live shared container allocation, and per (container
// SHA-256, offset, length) slice. The values are unchanged (they key the pair, actor and translator
// caches); only repeats are gone.

/// One resource digest remembered for a live shared allocation. While the `Weak` is held the
/// allocation cannot be freed or reused and an `Arc<[u8]>` with a weak reference cannot be
/// mutated (`Arc::get_mut` refuses), so a slice with this exact address and length is these bytes.
struct SharedDigest { at: usize, len: usize, live: std::sync::Weak<[u8]>, sha256: String }
static SHARED_DIGESTS: std::sync::Mutex<Vec<SharedDigest>> = std::sync::Mutex::new(Vec::new());
/// Slice digests by (resource SHA-256, offset, length): a pure function of the resource content.
static SPAN_DIGESTS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<(String, u64, u64), String>>> =
    std::sync::LazyLock::new(Default::default);
const SPAN_DIGESTS_MAX: usize = 4096;

fn shared_digests() -> std::sync::MutexGuard<'static, Vec<SharedDigest>> {
    let mut g = SHARED_DIGESTS.lock().unwrap_or_else(|p| p.into_inner());
    // A dead entry would keep its allocation reserved; drop it on every use.
    g.retain(|e| e.live.strong_count() > 0);
    g
}
fn remembered(bytes: &[u8]) -> Option<String> {
    let (at, len) = (bytes.as_ptr() as usize, bytes.len());
    shared_digests().iter().find(|e| e.at == at && e.len == len).map(|e| e.sha256.clone())
}
fn remember(bytes: &Arc<[u8]>, sha256: &str) {
    let (at, len) = (bytes.as_ptr() as usize, bytes.len());
    let mut g = shared_digests();
    if !g.iter().any(|e| e.at == at && e.len == len) {
        g.push(SharedDigest { at, len, live: Arc::downgrade(bytes), sha256: sha256.to_owned() });
    }
}

/// [`sha256`] of a shared immutable buffer, computed once while the allocation lives (every clone
/// of the `Arc` and every later call with the same allocation reuse it). Same value as [`sha256`].
pub fn sha256_shared(bytes: &Arc<[u8]>) -> String {
    if let Some(s) = remembered(bytes) {
        return s;
    }
    let s = sha256(bytes);
    remember(bytes, &s);
    s
}
/// [`sha256`] of `bytes`; reuses the value of [`sha256_shared`] when `bytes` is exactly a live
/// shared allocation hashed before, else hashes (nothing is remembered: a plain slice may be freed
/// and its memory reused). Same value as [`sha256`].
pub fn sha256_memo(bytes: &[u8]) -> String {
    remembered(bytes).unwrap_or_else(|| sha256(bytes))
}
/// The digest [`sha256_shared`] holds for exactly this live shared allocation, if any. Never hashes
/// (for checks that a path does not hash).
pub fn remembered_sha256(bytes: &[u8]) -> Option<String> {
    remembered(bytes)
}
/// Seeds [`sha256_shared`] with a SHA-256 the caller already holds for exactly these bytes (for
/// example `d2r_assets::source::AssetBytes::sha256`, memoised per read handle). Debug builds check it.
pub fn remember_sha256_shared(bytes: &Arc<[u8]>, digest: [u8; 32]) {
    let s: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    debug_assert_eq!(s, sha256(bytes), "remember_sha256_shared: digest of other bytes");
    remember(bytes, &s);
}
/// The DXBC slice digest of `resource[offset..offset + slice.len()]` given the SHA-256 of the whole
/// resource; computed once per (resource, offset, length). Same value as `sha256(slice)`.
fn span_sha256(resource_sha256: &str, offset: u64, slice: &[u8]) -> String {
    let key = (resource_sha256.to_owned(), offset, slice.len() as u64);
    if let Some(s) = SPAN_DIGESTS.lock().unwrap_or_else(|p| p.into_inner()).get(&key) {
        return s.clone();
    }
    let s = sha256(slice);
    let mut m = SPAN_DIGESTS.lock().unwrap_or_else(|p| p.into_inner());
    if m.len() >= SPAN_DIGESTS_MAX {
        m.clear();
    }
    m.insert(key, s.clone());
    s
}

/// [`extract_original`] over an already-read shared container: no copy of the container (only the
/// slice is copied) and the resource digest from [`sha256_shared`]. Same result and errors as
/// `extract_original(identity, |_| Ok(resource.to_vec()))`.
pub fn extract_original_shared(identity: &SourceIdentity, resource: &Arc<[u8]>) -> Result<SourceShader> {
    identity.validate()?;
    extract_checked(identity, resource, || sha256_shared(resource))
}
/// [`extract_original`] over resource bytes in memory whose SHA-256 the caller already computed
/// (`resource_sha256` must be [`sha256`] of exactly `resource`). Same result and errors as
/// `extract_original(identity, |_| Ok(resource.to_vec()))`, without hashing the resource again.
pub fn extract_original_from(identity: &SourceIdentity, resource: &[u8], resource_sha256: &str) -> Result<SourceShader> {
    identity.validate()?;
    extract_checked(identity, resource, || resource_sha256.to_owned())
}
/// The source of `container[offset..offset + byte_count]` with its identity derived from the bytes:
/// `resource_sha256` (the caller's [`sha256`] / [`sha256_shared`] / [`sha256_memo`] of exactly
/// `container`), the container length, the span and the slice digest. Same identity and bytes as
/// building `SourceIdentity { dxbc_sha256: sha256(slice), .. }` and calling [`extract_original`]
/// over a copy of the container, with each digest computed at most once.
pub fn extract_span(path: impl Into<String>, container: &[u8], resource_sha256: String, offset: usize, byte_count: usize, stage: Stage) -> Result<SourceShader> {
    let slice = offset.checked_add(byte_count).and_then(|end| container.get(offset..end));
    let Some(slice) = slice else {
        // The extent error the old path reported (identity validation runs first there).
        let id = SourceIdentity { path: path.into(), resource_sha256, resource_bytes: container.len() as u64, offset: offset as u64, byte_count: byte_count as u64, dxbc_sha256: "0".repeat(64), stage };
        id.validate()?;
        return Err(Error::Invalid("slice extent".into()));
    };
    let identity = SourceIdentity {
        path: path.into(),
        dxbc_sha256: span_sha256(&resource_sha256, offset as u64, slice),
        resource_sha256,
        resource_bytes: container.len() as u64,
        offset: offset as u64,
        byte_count: byte_count as u64,
        stage,
    };
    identity.validate()?;
    if slice.get(..4) != Some(b"DXBC") {
        return Err(Error::Identity("original complete-container slice/hash".into()));
    }
    Ok(SourceShader { identity, bytes: Arc::from(slice) })
}

impl SourceShader {
    /// Rebuilds an authenticated slice from its identity and the slice bytes alone (cache blobs):
    /// the identity is validated and the slice must be the complete original container it names.
    pub fn from_authenticated_slice(identity: SourceIdentity, bytes: Arc<[u8]>) -> Result<Self> {
        identity.validate()?;
        if bytes.len() as u64 != identity.byte_count || bytes.get(..4) != Some(b"DXBC") || sha256(&bytes) != identity.dxbc_sha256 {
            return Err(Error::Identity("original complete-container slice/hash".into()));
        }
        Ok(Self { identity, bytes })
    }
}

/// The memoised helpers give the identities and bytes of the former path
/// (identity built with `sha256`, then `extract_original` over a copy of the container).
#[cfg(test)]
mod memo_tests {
    use super::*;

    const PATH: &str = "data/hd/shaders/fixture_memo1209.bin";
    /// A 1 MiB container with a DXBC-tagged span at `OFFSET..OFFSET + LEN`.
    const OFFSET: usize = 4100;
    const LEN: usize = 70_000;
    fn container(seed: u8) -> Vec<u8> {
        let mut c: Vec<u8> = (0..1usize << 20).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect();
        c[OFFSET..OFFSET + 4].copy_from_slice(b"DXBC");
        c
    }
    fn old_identity(c: &[u8], stage: Stage) -> SourceIdentity {
        SourceIdentity { path: PATH.into(), resource_sha256: sha256(c), resource_bytes: c.len() as u64, offset: OFFSET as u64, byte_count: LEN as u64, dxbc_sha256: sha256(&c[OFFSET..OFFSET + LEN]), stage }
    }
    fn old_path(c: &[u8], stage: Stage) -> SourceShader {
        let id = old_identity(c, stage);
        let copy = c.to_vec();
        extract_original(&id, move |_| Ok(copy)).unwrap()
    }
    fn same(a: &SourceShader, b: &SourceShader) {
        assert_eq!(a.identity(), b.identity());
        assert_eq!(a.bytes(), b.bytes());
    }
    fn tolerant() -> bool {
        std::env::var_os("D2R_VERSION_TOLERANT").is_some_and(|v| !v.is_empty() && v != "0")
    }

    #[test]
    fn memoised_paths_give_the_former_identity() {
        let c = container(7);
        let shared: Arc<[u8]> = Arc::from(c.clone());
        for stage in [Stage::Vertex, Stage::Fragment, Stage::Compute] {
            let old = old_path(&c, stage);
            let id = old_identity(&c, stage);
            for _ in 0..3 {
                same(&old, &extract_span(PATH, &c, sha256_memo(&c), OFFSET, LEN, stage).unwrap());
                same(&old, &extract_span(PATH, &shared, sha256_shared(&shared), OFFSET, LEN, stage).unwrap());
                same(&old, &extract_span(PATH, &shared, sha256_memo(&shared), OFFSET, LEN, stage).unwrap());
                same(&old, &extract_original_shared(&id, &shared).unwrap());
                same(&old, &extract_original_from(&id, &c, &sha256(&c)).unwrap());
                same(&old, &extract_original(&id, |_| Ok(c.clone())).unwrap());
                same(&old, &SourceShader::from_authenticated_slice(old.identity().clone(), old.shared_bytes()).unwrap());
            }
        }
        // The shared digest is remembered for that allocation only (a plain copy is hashed).
        assert_eq!(sha256_shared(&shared), sha256(&c));
        assert_eq!(remembered(&shared).as_deref(), Some(sha256(&c).as_str()));
        assert_eq!(remembered(&c), None);
        assert_eq!(sha256_memo(&c), sha256(&c));
        // A sub-slice at the same address is another extent, not the remembered buffer.
        assert_eq!(remembered(&shared[..1000]), None);
    }

    #[test]
    fn memoised_paths_refuse_like_the_former_path() {
        if tolerant() {
            eprintln!("D2R_VERSION_TOLERANT set: refusal comparison skipped");
            return;
        }
        let c = container(9);
        let shared: Arc<[u8]> = Arc::from(c.clone());
        let mut wrong_slice = old_identity(&c, Stage::Vertex);
        wrong_slice.dxbc_sha256 = "a".repeat(64);
        let mut wrong_resource = old_identity(&c, Stage::Vertex);
        wrong_resource.resource_sha256 = "b".repeat(64);
        let mut wrong_extent = old_identity(&c, Stage::Vertex);
        wrong_extent.resource_bytes += 1;
        for id in [&wrong_slice, &wrong_resource, &wrong_extent] {
            let old = extract_original(id, |_| Ok(c.clone())).unwrap_err();
            assert_eq!(extract_original_shared(id, &shared).unwrap_err(), old);
            assert_eq!(extract_original_from(id, &c, &sha256(&c)).unwrap_err(), old);
        }
        // A span that is not a complete DXBC container: the former path's refusal.
        let id = SourceIdentity { offset: OFFSET as u64 + 1, dxbc_sha256: sha256(&c[OFFSET + 1..OFFSET + 1 + LEN]), ..old_identity(&c, Stage::Vertex) };
        let old = extract_original(&id, |_| Ok(c.clone())).unwrap_err();
        assert_eq!(extract_span(PATH, &c, sha256(&c), OFFSET + 1, LEN, Stage::Vertex).unwrap_err(), old);
        // An extent past the container: the identity's extent refusal.
        assert!(matches!(extract_span(PATH, &c, sha256(&c), c.len() - 10, LEN, Stage::Vertex).unwrap_err(), Error::Invalid(_)));
        assert!(matches!(extract_span(PATH, &c, sha256(&c), usize::MAX, LEN, Stage::Vertex).unwrap_err(), Error::Invalid(_)));
    }

    #[test]
    fn seeded_digest_is_reported_without_hashing() {
        let c = container(11);
        let shared: Arc<[u8]> = Arc::from(c.clone());
        assert_eq!(remembered_sha256(&shared), None);
        let hex = sha256(&c);
        let mut digest = [0u8; 32];
        for (i, b) in digest.iter_mut().enumerate() {
            *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap();
        }
        remember_sha256_shared(&shared, digest);
        assert_eq!(remembered_sha256(&shared).as_deref(), Some(hex.as_str()));
        assert_eq!(remembered_sha256(&c), None);
        assert_eq!(sha256_shared(&shared), hex);
        let id = old_identity(&c, Stage::Vertex);
        same(&old_path(&c, Stage::Vertex), &extract_original_shared(&id, &shared).unwrap());
    }

    #[test]
    fn shared_digest_follows_the_allocation() {
        let a = container(1);
        let first: Arc<[u8]> = Arc::from(a.clone());
        assert_eq!(sha256_shared(&first), sha256(&a));
        let clone = Arc::clone(&first);
        assert_eq!(sha256_memo(&clone), sha256(&a));
        drop((first, clone));
        // The dead entry is dropped on the next use; other bytes (possibly at the same address) get their own digest.
        for seed in 2..6u8 {
            let b = container(seed);
            let next: Arc<[u8]> = Arc::from(b.clone());
            assert_eq!(sha256_shared(&next), sha256(&b));
            assert_eq!(sha256_memo(&next), sha256(&b));
        }
        assert!(shared_digests().iter().all(|e| e.live.strong_count() > 0));
        // A seeded digest is used as given (debug builds check it).
        let seeded: Arc<[u8]> = Arc::from(container(8));
        let digest: [u8; 32] = Sha256::digest(&seeded).into();
        remember_sha256_shared(&seeded, digest);
        assert_eq!(remembered(&seeded), Some(sha256(&seeded)));
    }
}
