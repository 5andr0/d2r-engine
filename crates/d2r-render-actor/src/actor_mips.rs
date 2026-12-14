//! Immutable actor mip ownership across upload workers, poses and scene devices.
use crate::{Error, Result};
use d2r_assets::gamefiles::GameFiles;
use d2r_assets::source::{AssetBytes, AssetSource};
use d2r_assets::texture::{Format, Texture, TextureQuality, read_texture_levels};
use std::sync::{Arc, Mutex, OnceLock, Weak, atomic::{AtomicU64, Ordering}, mpsc};

pub type Textures = Vec<(String, Texture)>;
/// The loading factory supplies a reader bound to the original asset session.
pub type Reopen = Arc<dyn Fn(&str) -> Result<AssetBytes> + Send + Sync>;
/// perfb PF3: proves that a loader's original bytes are exactly the installed session's file of that path.
pub type SessionProof = Arc<dyn Fn(&str, &[u8]) -> bool + Send + Sync>;

#[derive(Debug)]
pub struct TextureInfo {
    pub path: String,
    pub source_format: u32,
    pub format: Format,
    pub width: u32,
    pub height: u32,
    pub mip_count: usize,
    /// The mip bytes this owner keeps: below the full chain when the upper levels are hollow.
    pub bytes: usize,
    /// The original file path a reopen reads.
    original: Option<String>,
    /// The SHA-256 of the original bytes, kept only for a reopen reader that is not
    /// guarded by the CASC content key (see [`ActorTexturePayload::build`]). A session reader refuses a path
    /// whose content key changed since load, so the key is the identity and no decode hashes the file.
    digest: Option<[u8; 32]>,
    /// perfb order 11: the tier whose discarded upper levels a decode and every reopen leave hollow.
    quality: TextureQuality,
}

pub struct LoadedTexture {
    info: TextureInfo,
    texture: Texture,
    /// The original file (bytes shared, not copied) until the owner is built: a loader without a declared
    /// session hands its bytes to the background session proof, an unkeyed reopen reader takes its digest, every
    /// other owner drops it at construction.
    original_bytes: Option<AssetBytes>,
}

impl LoadedTexture {
    pub fn path(&self) -> &str { &self.info.path }

    /// Use for a transformed texture or a loader without a verified original file.
    pub fn resident(path: String, texture: Texture) -> Self {
        let info = TextureInfo {
            path, source_format: texture.source_format, format: texture.format, width: texture.width,
            height: texture.height, mip_count: texture.mips.len(),
            bytes: texture.mips.iter().map(|mip| mip.bytes.len()).sum(), original: None, digest: None,
            quality: TextureQuality::VeryHigh,
        };
        Self { info, texture, original_bytes: None }
    }

    /// The binding key can differ from the original source path (e.g. a map fallback).
    pub fn decode(binding: String, asset: &AssetBytes) -> Result<Self> {
        Self::decode_at(binding, asset, TextureQuality::startup())
    }

    /// perfb order 11: the upper levels that `quality` discards at the upload boundary are validated but not
    /// kept (see [`decode_levels`]). The proof bytes (and an unkeyed reader's digest) stay the whole original
    /// file. No decode hashes the file; the owner decides at construction.
    pub fn decode_at(binding: String, asset: &AssetBytes, quality: TextureQuality) -> Result<Self> {
        let quality = if hollow_enabled() { quality } else { TextureQuality::VeryHigh };
        let mut entry = Self::resident(binding.clone(), decode_levels(&binding, asset.bytes(), quality)?);
        entry.info.original = Some(asset.original_path().to_owned());
        entry.info.quality = quality;
        entry.original_bytes = Some(asset.clone());
        Ok(entry)
    }
}

/// perfb order 11: decodes an original material map keeping only the levels that `quality.image(binding, _)`
/// selects. The same binding path and the same original width, height, mip count and block size go into
/// `first_mip` as at the upload boundary (`TextureQuality::image` on the full chain), so the upload selects
/// exactly the kept levels: same GPU descriptor, bytes and pool key as from the whole file. Every consumer of
/// the actor payload rows uploads through that selection (direct `map_actor::upload_textures` and
/// `actor_upload_pool::Pool::upload`); `actor_texture_descriptor` refuses a hollow level that reaches it.
pub(crate) fn decode_levels(binding: &str, bytes: &[u8], quality: TextureQuality) -> Result<Texture> {
    Ok(read_texture_levels(bytes, |width, height, levels, format| {
        quality.first_mip(binding, width, height, levels, format.block_dimensions())
    })?)
}

/// `D2R_ACTOR_MIP_HOLLOW=0` decodes and reopens whole files (the former behaviour).
fn hollow_enabled() -> bool {
    !std::env::var_os("D2R_ACTOR_MIP_HOLLOW").is_some_and(|v| v == "0")
}

pub struct ActorTexturePayload {
    id: u64,
    info: Vec<TextureInfo>,
    reopen: Option<Reopen>,
    state: Arc<Mutex<State>>,
    log: bool,
}

/// What proves that a reopen returns the bytes the set was decoded from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Keyed {
    /// A [`session_reopen`] reader: it refuses a path whose CASC content key changed since load.
    ContentKey,
    /// Any other reader: the SHA-256 of each original, taken once at construction, checks the reopened bytes.
    Digest,
}

/// `proven`: the reopen reader may serve this set (always true for a declared session). `published`: a device-local
/// publication completed. The resident copy is retired only when both hold, by whichever comes second.
struct State {
    decoded: Decoded,
    proven: bool,
    published: bool,
}

enum Decoded {
    Resident(Arc<Textures>),
    Published(Weak<Textures>),
}

impl State {
    /// Returns the retired strong copy so the caller drops it outside the lock.
    fn retire(&mut self) -> Option<Arc<Textures>> {
        let Decoded::Resident(rows) = &self.decoded else { return None };
        let weak = Arc::downgrade(rows);
        match std::mem::replace(&mut self.decoded, Decoded::Published(weak)) {
            Decoded::Resident(rows) => Some(rows),
            Decoded::Published(_) => None,
        }
    }
}

/// perfb PF3 off switch: `D2R_ACTOR_MIP_PROOF=0` keeps sets from loaders without a declared session
/// resident (the former behaviour).
fn proof_switch(value: Option<&str>) -> bool { value.map(str::trim) != Some("0") }

fn proof_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = proof_switch(std::env::var("D2R_ACTOR_MIP_PROOF").ok().as_deref());
        println!("906 ACTORMIPS session proof for undeclared loaders: {} (D2R_ACTOR_MIP_PROOF=0 off)", if on { "ON" } else { "OFF" });
        on
    })
}

/// The exact reader of a set from one installed session: every original must have a content key, and a reopen
/// refuses a path whose key changed since load. The content key is the identity of a
/// keyed set; `snapshot` checks a SHA-256 only for an unkeyed reader (no decode or reopen hashes a keyed set).
fn session_reopen(session: &'static GameFiles, entries: &[LoadedTexture]) -> Option<Reopen> {
    let keys: std::collections::HashMap<_, _> = entries.iter().map(|entry| {
        let path = entry.info.original.as_ref()?;
        Some((path.clone(), session.content_key_bytes(path)?))
    }).collect::<Option<_>>()?;
    Some(Arc::new(move |path: &str| {
        if !keys.contains_key(path) || keys.get(path).copied() != session.content_key_bytes(path) {
            return Err(Error::Invalid(format!("actor texture content key changed: {path}")));
        }
        Ok(AssetBytes::new(path, session.read(path)?))
    }) as Reopen)
}

struct ProofJob {
    id: u64,
    log: bool,
    state: Weak<Mutex<State>>,
    items: Vec<(String, Arc<[u8]>)>,
    proof: SessionProof,
}

/// One background thread hashes the queued originals, so no loader, upload worker or frame waits for it.
fn queue_proof(job: ProofJob) {
    type Envelope = (ProofJob, crate::host_jobs::upload_epoch::ProofCall);
    static QUEUE: OnceLock<Option<mpsc::Sender<Envelope>>> = OnceLock::new();
    let queue = QUEUE.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Envelope>();
        match std::thread::Builder::new().name("906 actor mip proof".into()).spawn(move || {
            while let Ok((job, call)) = rx.recv() { run_proof(job); call.complete(); }
        }) {
            Ok(_) => Some(tx),
            Err(e) => {
                println!("906 ACTORMIPS proof thread refused ({e}); undeclared loaders stay resident");
                None
            }
        }
    });
    if let Some(tx) = queue {
        // A send fails only when the thread is gone; the set then simply stays resident.
        if let Some(call) = crate::host_jobs::uploads().start_proof() {
            let _ = tx.send((job, call));
        }
    }
}

fn run_proof(job: ProofJob) {
    let ProofJob { id, log, state, items, proof } = job;
    if state.strong_count() == 0 {
        return;
    }
    let started = std::time::Instant::now();
    let bytes: usize = items.iter().map(|(_, b)| b.len()).sum();
    let mismatch = items.iter().find(|(path, b)| !proof(path, b)).map(|(path, _)| path.clone());
    drop(items);
    let ms = started.elapsed().as_secs_f64() * 1000.;
    let Some(state) = state.upgrade() else { return };
    let (retired, published) = {
        let mut s = state.lock().unwrap();
        if mismatch.is_none() { s.proven = true; }
        let published = s.published;
        (if mismatch.is_none() && published { s.retire() } else { None }, published)
    };
    let released = retired.is_some();
    drop(retired);
    if log {
        match &mismatch {
            None => println!("906 ACTORMIPS proof id={id} ok bytes={bytes} ms={ms:.1}{}", if released { " released" } else if published { "" } else { " (release at publish)" }),
            Some(path) => println!("906 ACTORMIPS proof id={id} MISMATCH {path}: stays resident (ms={ms:.1})"),
        }
    }
}

impl ActorTexturePayload {
    pub fn from_source(entries: Vec<LoadedTexture>, source: &dyn AssetSource) -> Self {
        if let Some(session) = source.game_files_session() {
            let reopen = session_reopen(session, &entries);
            return Self::build(entries, reopen, release_enabled(), None, Keyed::ContentKey);
        }
        // perfb PF3: adapters (ReadSource/1151/1121, the camp reader, Roots) declare no session even
        // when their reads are served by the active one. Their sets become releasable only after the background
        // proof shows every original byte-identical to that session's file (size + CASC content key).
        if let Some(session) = d2r_assets::gamefiles::active().filter(|_| proof_enabled()) {
            if let Some(reopen) = session_reopen(session, &entries) {
                let proof: SessionProof = Arc::new(move |path, bytes| session.holds_bytes(path, bytes));
                return Self::with_proof(entries, reopen, release_enabled(), proof);
            }
        }
        Self::new(entries, None)
    }

    pub fn resident(rows: Textures) -> Self {
        Self::new(rows.into_iter().map(|(path, texture)| LoadedTexture::resident(path, texture)).collect(), None)
    }

    /// Share this owner through an Arc. Each source session/set gets its own owner.
    pub fn new(entries: Vec<LoadedTexture>, reopen: Option<Reopen>) -> Self {
        Self::with_policy(entries, reopen, release_enabled())
    }

    /// A caller-supplied reader is not known to be guarded by the content key: its reopen checks the SHA-256.
    fn with_policy(entries: Vec<LoadedTexture>, reopen: Option<Reopen>, release: bool) -> Self {
        Self::build(entries, reopen, release, None, Keyed::Digest)
    }

    /// A reader that is not a declared session: release waits for `proof` on the background thread. `reopen` must
    /// be a [`session_reopen`] reader (content-key guarded): the proof shows the originals are the session's files
    /// of those keys, so a reopen under an unchanged key returns the same bytes without a digest.
    pub(crate) fn with_proof(entries: Vec<LoadedTexture>, reopen: Reopen, release: bool, proof: SessionProof) -> Self {
        Self::build(entries, Some(reopen), release, Some(proof), Keyed::ContentKey)
    }

    fn build(entries: Vec<LoadedTexture>, reopen: Option<Reopen>, release: bool, proof: Option<SessionProof>, keyed: Keyed) -> Self {
        let mut originals = Vec::with_capacity(entries.len());
        let (mut info, rows): (Vec<_>, Textures) = entries.into_iter().map(|entry| {
            originals.push(entry.original_bytes);
            let row = (entry.info.path.clone(), entry.texture);
            (entry.info, row)
        }).unzip();
        let reopen = reopen.filter(|_| info.iter().all(|entry| entry.original.is_some()));
        // An unproven reader also needs every original's bytes for its proof; otherwise the set stays resident.
        let items: Option<Vec<(String, Arc<[u8]>)>> = proof.as_ref().and_then(|_| {
            info.iter().zip(&mut originals).map(|(entry, asset)| Some((entry.original.clone()?, asset.take()?.shared_bytes()))).collect()
        });
        let reopen = match (&proof, &items) {
            (Some(_), None) => None,
            _ => reopen,
        };
        // only a releasable set behind an unkeyed reader hashes its originals, once, here.
        // A digest that cannot be taken (no original bytes) makes the set unreopenable, so it stays resident.
        let reopen = match keyed {
            Keyed::Digest if release && reopen.is_some() => {
                let complete = info.iter_mut().zip(&originals).all(|(entry, asset)| {
                    entry.digest = asset.as_ref().map(AssetBytes::sha256);
                    entry.digest.is_some()
                });
                reopen.filter(|_| complete)
            }
            _ => reopen,
        };
        drop(originals);
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        let id = NEXT_ID.try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .expect("actor texture payload ID exhausted");
        let log = std::env::var_os("D2R_ACTOR_MIP_STATS").is_some_and(|v| v == "1");
        if log {
            let bytes: usize = info.iter().map(|entry| entry.bytes).sum();
            let eligible = match (reopen.is_some(), proof.is_some()) {
                (false, _) => "false",
                (true, false) => "true",
                (true, true) if release => "proof",
                (true, true) => "false",
            };
            println!("906 ACTORMIPS load id={id} eligible={eligible} mip_bytes={bytes}");
        }
        let reopen = reopen.filter(|_| release);
        let state = Arc::new(Mutex::new(State {
            decoded: Decoded::Resident(Arc::new(rows)),
            proven: proof.is_none(),
            published: false,
        }));
        if let (Some(proof), Some(items), true) = (proof, items, reopen.is_some()) {
            queue_proof(ProofJob { id, log, state: Arc::downgrade(&state), items, proof });
        }
        Self { id, info, reopen, state, log }
    }

    pub fn id(&self) -> u64 { self.id }
    pub fn is_empty(&self) -> bool { self.info.is_empty() }

    pub fn metadata(&self) -> &[TextureInfo] {
        &self.info
    }

    /// Counts the owner's strong reference. An in-flight upload can still own its snapshot.
    pub fn retained_mip_bytes(&self) -> usize {
        if matches!(self.state.lock().unwrap().decoded, Decoded::Resident(_)) {
            self.info.iter().map(|info| info.bytes).sum()
        } else {
            0
        }
    }

    /// Snapshot only while doing a job. Standalone and unreopenable sets stay readable.
    pub fn snapshot(&self) -> Result<Arc<Textures>> {
        let mut state = self.state.lock().unwrap();
        match &state.decoded {
            Decoded::Resident(rows) => return Ok(rows.clone()),
            Decoded::Published(weak) => {
                if let Some(rows) = weak.upgrade() { return Ok(rows); }
            }
        }
        let reopen = self.reopen.as_ref().expect("release requires an exact source reader");
        let mut rows = Vec::with_capacity(self.info.len());
        for info in &self.info {
            let path = info.original.as_ref().expect("release requires original receipts");
            let asset = reopen(path)?;
            if asset.original_path() != path || info.digest.is_some_and(|digest| asset.sha256() != digest) {
                return Err(Error::Invalid(format!("actor texture source changed on reopen: {path}")));
            }
            rows.push((info.path.clone(), decode_levels(&info.path, asset.bytes(), info.quality)?));
        }
        let rows = Arc::new(rows);
        // A late worker can race a completed publication. It may reuse or recreate a
        // short-lived snapshot, but cannot resurrect the set's permanent CPU ownership.
        state.decoded = Decoded::Published(Arc::downgrade(&rows));
        Ok(rows)
    }

    /// Call after successful device-local publication. Jobs already holding snapshots stay valid.
    /// A set still waiting for its session proof is retired by the proof thread once the proof passes.
    pub fn release_after_publish(&self) {
        if self.reopen.is_some() {
            let retired = {
                let mut state = self.state.lock().unwrap();
                state.published = true;
                if state.proven { state.retire() } else { None }
            };
            if retired.is_some() && self.log { println!("906 ACTORMIPS released id={}", self.id); }
            drop(retired);
        }
    }
}

fn release_enabled() -> bool {
    !std::env::var_os("D2R_ACTOR_MIP_RELEASE").is_some_and(|v| v == "0")
}

impl Drop for ActorTexturePayload {
    fn drop(&mut self) {
        if self.log { println!("906 ACTORMIPS drop id={}", self.id); }
    }
}

#[cfg(test)]
#[path = "actor_mips_tests.rs"]
mod tests;

/// A decode never hashes; only a releasable set behind an unkeyed reader keeps digests.
#[cfg(test)]
mod loadhash_tests {
    use super::*;

    fn asset(path: &str, value: u8) -> AssetBytes {
        let mut bytes = vec![0; 48];
        for (offset, word) in [(0, 0x2845443cu32), (4, 31), (8, 1), (12, 1), (28, 1), (36, 4), (40, 4)] {
            bytes[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
        }
        bytes[44..].fill(value);
        AssetBytes::new(path, bytes)
    }

    fn loaded(value: u8) -> LoadedTexture {
        LoadedTexture::decode("material slot".into(), &asset("original", value)).unwrap()
    }

    #[test]
    fn decode_keeps_the_path_and_no_digest() {
        let entry = loaded(1);
        assert_eq!(entry.info.original.as_deref(), Some("original"));
        assert_eq!(entry.info.digest, None);
        assert!(entry.original_bytes.is_some());
    }

    #[test]
    fn content_keyed_sets_reopen_without_a_digest() {
        let set = ActorTexturePayload::build(vec![loaded(1)], Some(Arc::new(|path| Ok(asset(path, 1)))), true, None, Keyed::ContentKey);
        assert_eq!(set.metadata()[0].digest, None);
        set.release_after_publish();
        assert_eq!(set.retained_mip_bytes(), 0);
        assert_eq!(&*set.snapshot().unwrap()[0].1.mips[0].bytes, &[1; 4]);
        // The keyed reader still refuses a wrong path.
        let wrong = ActorTexturePayload::build(vec![loaded(2)], Some(Arc::new(|_| Ok(asset("another path", 2)))), true, None, Keyed::ContentKey);
        wrong.release_after_publish();
        assert!(wrong.snapshot().is_err());
        let proved = ActorTexturePayload::with_proof(vec![loaded(3)], Arc::new(|path| Ok(asset(path, 3))), true, Arc::new(|_, _| false));
        assert_eq!(proved.metadata()[0].digest, None);
    }

    #[test]
    fn unkeyed_sets_hash_once_only_when_releasable() {
        let expected = asset("original", 4).sha256();
        let set = ActorTexturePayload::with_policy(vec![loaded(4)], Some(Arc::new(|path| Ok(asset(path, 5)))), true);
        assert_eq!(set.metadata()[0].digest, Some(expected));
        set.release_after_publish();
        assert!(set.snapshot().is_err(), "changed bytes under an unkeyed reader are refused");
        let disabled = ActorTexturePayload::with_policy(vec![loaded(4)], Some(Arc::new(|_| panic!("disabled reopener called"))), false);
        assert_eq!(disabled.metadata()[0].digest, None);
        let unreadable = ActorTexturePayload::with_policy(vec![loaded(4)], None, true);
        assert_eq!(unreadable.metadata()[0].digest, None);
    }
}
