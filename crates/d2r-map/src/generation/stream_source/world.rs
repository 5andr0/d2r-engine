//! Generated world: identity, catalogue of produced windows and conversion at
//! production. One `GeneratedWorld` is the source epoch of all its windows.
use super::{
    ContentStore, GeneratedValidator, PacketKind, Result, WindowKey, content_label,
    hex, invalid,
};
use crate::{
    authority::{Authority, Domain, SnapshotStore},
    snapshot::Snapshot,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

pub const ROW_SCHEMA: &str = "d2r-generated-window908/v1";
pub(crate) const ROW_STATUS: &str = "generated-original-inputs";
const DESCRIPTOR_SCHEMA: &str = "d2r-generated-world908/v1";
/// Same bound as the pinned catalogue rows (`cache` / `streaming_runtime`).
const MAX_WINDOWS: usize = 4096;

/// Produced bytes of one window in the five original renderer roles.
pub struct GeneratedWindow<P = Arc<[u8]>> {
    pub key: WindowKey,
    pub bank: P,
    pub foliage: P,
    pub grass_runtime: GrassRuntimePacket,
    pub grass_input: Arc<[u8]>,
    pub source_wind: Arc<[u8]>,
    /// The grass-input name recorded inside `grass_runtime` (D2GRRUN1 path
    /// string). `None` means the canonical content label of `grass_input`,
    /// which a runtime producer should embed (a content binding, not a path).
    pub grass_input_label: Option<String>,
    /// Producer facts (piece, seeds, stage versions); carried in the row.
    pub provenance: Value,
}

/// The stream accepts original BMMP2101 files and direct output from the window emitter.
#[derive(Clone)]
pub enum StreamPacket {
    Original(Arc<[u8]>),
    Spans(crate::generation::window_packets::packet::PacketSpans),
}

impl StreamPacket {
    pub fn len(&self) -> usize {
        match self {
            Self::Original(bytes) => bytes.len(),
            Self::Spans(packet) => packet.len(),
        }
    }

    pub fn is_empty(&self) -> bool { self.len() == 0 }
}

/// Original D2GRRUN1 bytes or a generated packet composed of a prefix and shared suffix.
#[derive(Clone)]
pub struct GrassRuntimePacket(GrassRuntimeBacking);

#[derive(Clone)]
enum GrassRuntimeBacking {
    Original(Arc<[u8]>),
    Segmented(Snapshot),
}

impl From<Arc<[u8]>> for GrassRuntimePacket {
    fn from(bytes: Arc<[u8]>) -> Self {
        Self(GrassRuntimeBacking::Original(bytes))
    }
}

impl GrassRuntimePacket {
    /// Shares the original suffix allocation and hashes the complete logical packet.
    pub fn segmented(prefix: Arc<[u8]>, suffix: Arc<[u8]>) -> Result<Self> {
        let snapshot = ContentStore::admit_segments("generated://grass-runtime", prefix, suffix)?;
        Ok(Self(GrassRuntimeBacking::Segmented(snapshot)))
    }

    /// [`Self::segmented`]
    /// with each span's SHA-256 as computed at cache build time ([`Self::chunk_shas`], stored
    /// in the Bestiary stage manifest). Same content address; neither span is hashed again.
    pub(crate) fn segmented_hashed(prefix: Arc<[u8]>, suffix: Arc<[u8]>, prefix_sha: [u8; 32], suffix_sha: [u8; 32]) -> Result<Self> {
        let snapshot = ContentStore::admit_segments_hashed("generated://grass-runtime", prefix, suffix, prefix_sha, suffix_sha)?;
        Ok(Self(GrassRuntimeBacking::Segmented(snapshot)))
    }

    /// One-span packet bytes with their SHA-256 as computed at cache build time.
    /// Held as a contiguous snapshot (the `Segmented` backing reads any snapshot), so neither
    /// [`Self::sha256`] nor admission hashes the bytes.
    pub(crate) fn hashed(bytes: Arc<[u8]>, sha: [u8; 32]) -> Result<Self> {
        let snapshot = Snapshot::hashed_in_process("generated://grass-runtime", bytes, sha, crate::authority::MAX_BYTES)?;
        Ok(Self(GrassRuntimeBacking::Segmented(snapshot)))
    }

    /// The SHA-256 of each span [`Self::chunks`] yields, in that order (cache build
    /// time only: the stage writer stores them). A shared suffix allocation takes its memoized
    /// digest (`snapshot.rs` `memoized_suffix_sha`), so the ~53 MiB template tail hashed
    /// for the packet's own identity is not hashed a second time. deps 1209 lh-grass: when the
    /// runtime window producer admitted a packet over that tail first, the memo holds the template's
    /// identity address (`GrassTemplate::tail_identity`) instead; the stage stores whichever the
    /// memo holds, a content address of the same bytes either way.
    pub(crate) fn chunk_shas(&self) -> Vec<[u8; 32]> {
        let suffix = match &self.0 {
            GrassRuntimeBacking::Segmented(snapshot) => snapshot.suffix().cloned(),
            GrassRuntimeBacking::Original(_) => None,
        };
        self.chunks()
            .map(|chunk| match &suffix {
                Some(s) if std::ptr::eq(chunk.as_ptr(), s.as_ptr()) && chunk.len() == s.len() => {
                    crate::snapshot::memoized_suffix_sha(s)
                }
                _ => Sha256::digest(chunk).into(),
            })
            .collect()
    }

    pub fn len(&self) -> usize {
        match &self.0 {
            GrassRuntimeBacking::Original(bytes) => bytes.len(),
            GrassRuntimeBacking::Segmented(snapshot) => snapshot.len() as usize,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn sha256(&self) -> [u8; 32] {
        match &self.0 {
            GrassRuntimeBacking::Original(bytes) => Sha256::digest(bytes).into(),
            GrassRuntimeBacking::Segmented(snapshot) => snapshot.sha256(),
        }
    }

    /// Borrows the packet's nonempty spans in wire order.
    pub fn chunks(&self) -> impl Iterator<Item = &[u8]> + '_ {
        let (original, segmented) = match &self.0 {
            GrassRuntimeBacking::Original(bytes) => (Some(bytes.as_ref()), None),
            GrassRuntimeBacking::Segmented(snapshot) => (None, snapshot.chunks(0, snapshot.len())),
        };
        original.into_iter().filter(|bytes| !bytes.is_empty()).chain(segmented.into_iter().flatten())
    }

    /// Contiguous compatibility access. Segmented packets materialize on first use.
    pub fn bytes(&self) -> &[u8] {
        match &self.0 {
            GrassRuntimeBacking::Original(bytes) => bytes,
            GrassRuntimeBacking::Segmented(snapshot) => snapshot.bytes(),
        }
    }

    pub fn input_label(&self) -> Result<String> {
        match &self.0 {
            GrassRuntimeBacking::Original(bytes) => runtime_grass_input_label(bytes),
            GrassRuntimeBacking::Segmented(snapshot) => runtime_grass_snapshot_label(snapshot),
        }
    }

    /// An `Original` packet is hashed here (a generation path: the stage cache
    /// restores `Segmented` packets with their build-time digests, which admission only relabels).
    fn admit(&self, provenance: String) -> Result<Snapshot> {
        match &self.0 {
            GrassRuntimeBacking::Original(bytes) => ContentStore::admit(provenance, bytes.clone()),
            GrassRuntimeBacking::Segmented(snapshot) => Ok(snapshot.with_provenance(provenance)),
        }
    }
}

/// bank_template: SHA-256 digests this process computed over exact shared allocations (the
/// producer hashes the grass input to name it in the runtime grass), so admission does not
/// hash the same bytes again. Keyed by allocation: a live `Weak` keeps the allocation, so a
/// matching pointer is the same bytes (immutable behind `Arc<[u8]>`). Entries whose bytes are
/// dropped are pruned; at most `HASHED_CAP` are kept (older ones fall back to hashing).
static HASHED: Mutex<Vec<(std::sync::Weak<[u8]>, [u8; 32])>> = Mutex::new(Vec::new());
const HASHED_CAP: usize = 64;

/// Records `sha` = SHA-256 of `bytes`, computed by the caller over exactly these bytes.
pub(crate) fn note_hashed(bytes: &Arc<[u8]>, sha: [u8; 32]) {
    if let Ok(mut h) = HASHED.lock() {
        h.retain(|(w, _)| w.strong_count() > 0);
        if h.len() >= HASHED_CAP {
            h.remove(0);
        }
        h.push((Arc::downgrade(bytes), sha));
    }
}

/// b3ring S1b: packets (bank, foliage) whose ring slots 35/36 are GPU-resident, keyed by
/// allocation like [`HASHED`], with the two ring texture identities. Admission reads it (not
/// removed: a repeated admission of the same window finds it again); dropped packets are pruned.
static RESIDENT_RINGS: Mutex<Vec<(std::sync::Weak<[u8]>, [[u8; 32]; 2])>> = Mutex::new(Vec::new());

/// Records that `packet` carries the GPU-resident ring `ids` (t35, t36) in slots 35/36.
pub fn note_resident_ring(packet: &Arc<[u8]>, ids: [[u8; 32]; 2]) {
    if let Ok(mut r) = RESIDENT_RINGS.lock() {
        r.retain(|(w, _)| w.strong_count() > 0);
        r.push((Arc::downgrade(packet), ids));
    }
}

/// The resident ring recorded for this packet allocation by [`note_resident_ring`].
fn resident_ring_of(packet: &Arc<[u8]>) -> Option<[[u8; 32]; 2]> {
    let r = RESIDENT_RINGS.lock().ok()?;
    r.iter().find(|(w, _)| w.strong_count() > 0 && std::ptr::addr_eq(w.as_ptr(), Arc::as_ptr(packet)) && w.upgrade().is_some_and(|a| a.len() == packet.len())).map(|e| e.1)
}

/// SHA-256 digests of
/// small byte strings computed at Bestiary stage cache build time and read back from the stage
/// manifest. The stage hands such bytes on as a `Vec` that the caller moves into a fresh
/// `Arc` (`source_wind`), so the allocation key of [`HASHED`] cannot follow them; a lookup here
/// compares the bytes themselves (at most `SMALL_DIGEST_MAX` each) instead of hashing them.
static SMALL_DIGESTS: Mutex<Vec<(Arc<[u8]>, [u8; 32])>> = Mutex::new(Vec::new());
const SMALL_DIGEST_MAX: usize = 64 * 1024;
const SMALL_DIGEST_CAP: usize = 16;

/// Records `sha` = SHA-256 of `bytes` (stored at cache build time). Larger inputs are ignored
/// (their admission hashes as before).
pub(crate) fn note_small_digest(bytes: &Arc<[u8]>, sha: [u8; 32]) {
    if bytes.len() > SMALL_DIGEST_MAX {
        return;
    }
    if let Ok(mut s) = SMALL_DIGESTS.lock() {
        s.retain(|(b, _)| b[..] != bytes[..]);
        if s.len() >= SMALL_DIGEST_CAP {
            s.remove(0);
        }
        s.push((bytes.clone(), sha));
    }
}

/// The digest recorded by [`note_small_digest`] for bytes equal to `bytes`.
fn small_digest_of(bytes: &[u8]) -> Option<[u8; 32]> {
    if bytes.len() > SMALL_DIGEST_MAX {
        return None;
    }
    let s = SMALL_DIGESTS.lock().ok()?;
    s.iter().rev().find(|(b, _)| b[..] == bytes[..]).map(|e| e.1)
}

/// Admits `bytes`, taking the stored digest of equal bytes when one was recorded
/// ([`note_small_digest`]); otherwise hashes them (`ContentStore::admit`).
fn admit_known_small(label: String, bytes: Arc<[u8]>) -> Result<Snapshot> {
    match small_digest_of(&bytes) {
        Some(sha) => Ok(Snapshot::hashed_in_process(label, bytes, sha, crate::authority::MAX_BYTES)?),
        None => ContentStore::admit(label, bytes),
    }
}

/// The digest recorded for this allocation by [`note_hashed`]. deps 1209: not removed (the
/// bytes behind a live `Arc<[u8]>` are immutable), so a repeated admission of the same allocation
/// (the `RELEASED_DURING_CONVERSION` retry, a re-admitted window) does not hash it either.
fn recorded_hashed(bytes: &Arc<[u8]>) -> Option<[u8; 32]> {
    let h = HASHED.lock().ok()?;
    h.iter()
        .find(|(w, _)| w.strong_count() > 0 && std::ptr::addr_eq(w.as_ptr(), Arc::as_ptr(bytes)) && w.upgrade().is_some_and(|a| a.len() == bytes.len()))
        .map(|e| e.1)
}

/// deps 1209 lh-grass (no large-data hashing on load): identity addresses the
/// runtime window producer gave exact grass-input allocations instead of their SHA-256
/// (`GrassTemplate::input_identity`: a domain-separated SHA-256 over the small fields that
/// determine the bytes). Unlike [`HASHED`] an identity cannot be re-derived by hashing the bytes, so
/// a live entry is never evicted: entries are dropped only with their allocation. Keyed by
/// allocation as in [`HASHED`] (a live `Weak` keeps the bytes immutable).
static IDENTIFIED: Mutex<Vec<(std::sync::Weak<[u8]>, [u8; 32])>> = Mutex::new(Vec::new());

fn note_identified(bytes: &Arc<[u8]>, address: [u8; 32]) {
    if let Ok(mut h) = IDENTIFIED.lock() {
        h.retain(|(w, _)| w.strong_count() > 0);
        if let Some(e) = h.iter_mut().find(|(w, _)| std::ptr::addr_eq(w.as_ptr(), Arc::as_ptr(bytes))) {
            e.1 = address;
        } else {
            h.push((Arc::downgrade(bytes), address));
        }
    }
}

fn recorded_identified(bytes: &Arc<[u8]>) -> Option<[u8; 32]> {
    let h = IDENTIFIED.lock().ok()?;
    h.iter()
        .find(|(w, _)| w.strong_count() > 0 && std::ptr::addr_eq(w.as_ptr(), Arc::as_ptr(bytes)) && w.upgrade().is_some_and(|a| a.len() == bytes.len()))
        .map(|e| e.1)
}

/// Admits a packet's metadata
/// JSON. A split that took stored stage digests carries the SHA-256 of exactly this serialization
/// (`serde_json::to_vec`, computed at cache build time), which names it unhashed; any other split
/// is a generation path and the JSON is hashed.
fn admit_packet_json(label: String, metadata: &Value, stored: Option<[u8; 32]>) -> Result<Snapshot> {
    let json = serde_json::to_vec(metadata)?;
    match stored {
        Some(sha) => Ok(Snapshot::hashed_in_process(label, json.into(), sha, crate::authority::MAX_BYTES)?),
        None => ContentStore::admit(label, json),
    }
}

/// Reads the grass-input name recorded in D2GRRUN1 runtime grass bytes.
pub fn runtime_grass_input_label(runtime: &[u8]) -> Result<String> {
    read_runtime_grass_label(runtime.len() as u64, |at, out| {
        let start = at as usize;
        let Some(bytes) = start.checked_add(out.len()).and_then(|end| runtime.get(start..end)) else {
            return false;
        };
        out.copy_from_slice(bytes);
        true
    })
}

pub(super) fn runtime_grass_snapshot_label(runtime: &Snapshot) -> Result<String> {
    read_runtime_grass_label(runtime.len(), |at, out| runtime.read_exact_at(at, out))
}

fn read_runtime_grass_label(len: u64, read: impl Fn(u64, &mut [u8]) -> bool) -> Result<String> {
    let mut header = [0; 12];
    if !read(0, &mut header) || &header[..8] != b"D2GRRUN1" {
        return invalid("runtime grass magic");
    }
    let n = u32::from_le_bytes(header[8..12].try_into().unwrap());
    if n > 1024 * 1024 || len < 12 + u64::from(n) {
        return invalid("runtime grass label bound");
    }
    let mut label = vec![0; n as usize];
    if !read(12, &mut label) {
        return invalid("runtime grass label bound");
    }
    String::from_utf8(label).map_err(|_| crate::encoded::Error::Invalid("runtime grass label UTF8"))
}

pub(crate) struct Entry {
    pub(crate) row: Arc<Value>,
    pub(crate) sequence: u64,
    holds: Vec<[u8; 32]>,
    /// bank_template: content holds dropped by [`GeneratedWorld::release_payloads`]; the row stays
    /// catalogued until the window is re-produced (re-admitted only with the identical row).
    released: bool,
    /// loadperf Report 79: `(json_len(row), demand_content(key, row))` precomputed on the
    /// producer thread so `publish_ranked_deferred` hits in O(1) on the frame thread via `Arc::ptr_eq`.
    pub(crate) demand_memo: Option<(usize, [u8; 32])>,
}
#[derive(Default)]
pub(crate) struct Catalogue {
    pub(crate) rows: BTreeMap<WindowKey, Entry>,
    pub(crate) sequence: u64,
}
/// loadperf Report 80: low-overhead frame-thread `demand` + `release_store` path:
/// - `unreleased_count` atomic fast-skip + `try_lock` in `release_payloads_deferred_try`
/// - single-lock `ContentStore::take_batch`
/// - single-lock `Authority::publish_with_tickets` + cached `GeneratedDriver::desired`
/// - zero-alloc stack key formatting & `caster_warm_checked` skip.
/// `D2R_DEMAND_FAST=0`: legacy path.
pub const DEMAND_FAST_ENV: &str = "D2R_DEMAND_FAST";
pub fn demand_fast_for(v: Option<&str>) -> bool {
    v.map(str::trim) != Some("0")
}
pub fn demand_fast_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| demand_fast_for(std::env::var(DEMAND_FAST_ENV).ok().as_deref()))
}

pub(crate) struct WorldInner {
    pub(crate) descriptor: Snapshot,
    pub(crate) authority: Arc<Authority>,
    pub(crate) store: SnapshotStore,
    pub(crate) content: ContentStore,
    pub(crate) catalogue: Mutex<Catalogue>,
    pub(crate) unreleased_count: std::sync::atomic::AtomicUsize,
}
impl WorldInner {
    pub(crate) fn lock(&self) -> Result<std::sync::MutexGuard<'_, Catalogue>> {
        self.catalogue.lock().map_err(|_| crate::encoded::Error::Invalid("catalogue poisoned"))
    }
}
/// Cheap clonable handle. Thread safe: producer threads call `add_window`
/// while driver workers validate and prepare.
#[derive(Clone)]
pub struct GeneratedWorld {
    pub(crate) inner: Arc<WorldInner>,
}
impl GeneratedWorld {
    /// `descriptor` names the generated world (seed, generator/stage versions).
    /// Its canonical JSON bytes are the source identity of every window.
    pub fn new(descriptor: &Value) -> Result<Self> {
        Self::with_pin_budget(descriptor, crate::authority::MAX_BYTES)
    }
    /// As [`Self::new`] with the source domain's pinned-byte budget set to
    /// `pin_budget` (AUTHORED host policy: an endless traversal keeps more
    /// prepared windows pinned than the 2 GiB pinned-catalogue default).
    pub fn with_pin_budget(descriptor: &Value, pin_budget: u64) -> Result<Self> {
        let body = json!({"schema":DESCRIPTOR_SCHEMA,"world":descriptor});
        let descriptor = ContentStore::admit("generated://world", serde_json::to_vec(&body)?)?;
        let domain = Domain::with_budget(pin_budget);
        let store = SnapshotStore::new(domain.clone())?;
        let authority = Arc::new(Authority::from_snapshots(
            domain,
            descriptor.sha256(),
            vec![descriptor.clone()],
        )?);
        Ok(Self {
            inner: Arc::new(WorldInner {
                descriptor,
                authority,
                store,
                content: ContentStore::new(),
                catalogue: Mutex::new(Catalogue::default()),
                unreleased_count: std::sync::atomic::AtomicUsize::new(0),
            }),
        })
    }
    pub fn identity(&self) -> [u8; 32] {
        self.inner.descriptor.sha256()
    }
    /// deps 1209 lh-grass: records the identity address the runtime producer named these exact
    /// grass-input bytes with (`content_label(address)` is the window's grass-input label), so
    /// admission takes it instead of hashing the bytes. Process-wide like `note_hashed`.
    pub(crate) fn note_grass_input_identity(bytes: &Arc<[u8]>, address: [u8; 32]) {
        note_identified(bytes, address);
    }
    /// The single source epoch. Only one driver may publish demand to it.
    pub fn authority(&self) -> Arc<Authority> {
        self.inner.authority.clone()
    }
    pub fn domain(&self) -> Domain {
        self.inner.authority.source().domain()
    }
    pub fn content(&self) -> ContentStore {
        self.inner.content.clone()
    }
    pub fn validator(&self) -> GeneratedValidator {
        GeneratedValidator::new(self.clone())
    }
    pub fn len(&self) -> usize {
        self.inner.lock().map(|c| c.rows.len()).unwrap_or(0)
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn keys(&self) -> Result<Vec<String>> {
        Ok(self.inner.lock()?.rows.keys().map(|k| k.to_string()).collect())
    }
    /// Catalogued row and the catalogue sequence it was admitted at.
    pub fn row(&self, key: &str) -> Result<Option<(Value, u64)>> {
        let key = WindowKey::parse(key)?;
        Ok(self.inner.lock()?.rows.get(&key).map(|e| ((*e.row).clone(), e.sequence)))
    }
    /// Admits produced bytes (content-addressed at production), splits the two
    /// packets into thin + shared texture payloads and catalogues the row.
    /// Returns `(key, row)` for `Source::add_window` of the viewer. A key is
    /// immutable while catalogued; remove it first to replace it. A released key
    /// (bank_template, [`Self::release_payloads`]) takes its re-produced window back
    /// only with the identical row.
    pub fn add_window(&self, w: GeneratedWindow) -> Result<(String, Value)> {
        self.add_stream_window(GeneratedWindow {
            key: w.key,
            bank: StreamPacket::Original(w.bank),
            foliage: StreamPacket::Original(w.foliage),
            grass_runtime: w.grass_runtime,
            grass_input: w.grass_input,
            source_wind: w.source_wind,
            grass_input_label: w.grass_input_label,
            provenance: w.provenance,
        })
    }

    pub fn add_stream_window(&self, w: GeneratedWindow<StreamPacket>) -> Result<(String, Value)> {
        let (k, row) = self.add_stream_window_arc(w)?;
        Ok((k, (*row).clone()))
    }

    /// loadperf Report 79: returns the shared `Arc<Value>` stored in the world catalogue
    /// (zero JSON deep-clone) with `(json_len, demand_content)` precomputed off the frame thread.
    pub fn add_stream_window_arc(&self, w: GeneratedWindow<StreamPacket>) -> Result<(String, Arc<Value>)> {
        self.add_checking(&w, &|sha| self.inner.content.contains(sha).unwrap_or(false))
    }

    fn add_checking(&self, w: &GeneratedWindow<StreamPacket>, present: &(dyn Fn(&[u8; 32]) -> bool + Sync)) -> Result<(String, Arc<Value>)> {
        // A shared texture payload may be released by a concurrent remove_window between
        // the presence check and the retain; the admission is then repeated once with
        // every payload carried as bytes (same content addresses, same row).
        match self.add_window_with(w, present) {
            Err(crate::encoded::Error::Invalid(m)) if m == RELEASED_DURING_CONVERSION => self.add_window_with(w, &|_| false),
            r => r,
        }
    }
    fn add_window_with(&self, w: &GeneratedWindow<StreamPacket>, present: &(dyn Fn(&[u8; 32]) -> bool + Sync)) -> Result<(String, Arc<Value>)> {
        let key = w.key;
        {
            let c = self.inner.lock()?;
            if c.rows.get(&key).is_some_and(|e| !e.released) {
                return invalid("generated window already catalogued");
            }
            if c.rows.len() >= MAX_WINDOWS {
                return invalid("generated catalogue bound");
            }
        }
        let content = &self.inner.content;
        // 908-int3: the content addressing (SHA-256 of every produced byte) and the packet
        // splits run concurrently (scheduling only: the same snapshots, payloads and row; a
        // payload shared by bank and foliage is admitted by both and deduplicated on insert).
        // bank_template: a payload carried by both packets (the ring outputs, shared textures) is
        // copied by the first converter that reaches it; the other records a retain, held
        // after every carried payload below (same snapshots, payloads and row).
        let claimed = Mutex::new(std::collections::HashSet::<[u8; 32]>::new());
        let have = |sha: &[u8; 32]| {
            present(sha) || !claimed.lock().map(|mut c| c.insert(*sha)).unwrap_or(true)
        };
        // A window produced in this process names its logical packets by their
        // composite identity (decided on the caller's thread, the same for both packets).
        let composite = super::convert::composite_identity();
        let par_meta = super::validate::prep_par_validate_on();
        let convert = |role: &str, packet: &StreamPacket, kind: PacketKind| -> Result<(super::convert::ConvertedPacket, Option<Snapshot>)> {
            let conv = match packet {
                StreamPacket::Spans(spans) => spans.convert_generated(kind, &have, composite)?,
                StreamPacket::Original(bytes) => {
                    let logical = ContentStore::admit(format!("generated://{key}/{role}"), bytes.clone())?;
                    super::convert::convert_packet_with(&logical, kind, &have, resident_ring_of(bytes))?
                }
            };
            let meta_snap = if par_meta {
                Some(admit_packet_json(format!("generated://{key}/{role}/packet.json"), &conv.metadata, conv.metadata_sha)?)
            } else {
                None
            };
            Ok((conv, meta_snap))
        };
        let (input_sha, conv_bank, conv_foliage, runtime_s, wind_s) = std::thread::scope(|sc| {
            let b = sc.spawn(|| convert("bank", &w.bank, PacketKind::Bank));
            let f = sc.spawn(|| convert("foliage", &w.foliage, PacketKind::Foliage));
            let r = sc.spawn(|| w.grass_runtime.admit(format!("generated://{key}/grass-runtime")));
            // The stage cache's stored digest of equal wind bytes when recorded.
            let wd = sc.spawn(|| admit_known_small(format!("generated://{key}/source-wind"), w.source_wind.clone()));
            // bank_template: the producer's digest of these exact bytes when it recorded one.
            // deps 1209 lh-grass: the producer's identity address first (never evicted).
            let i = match recorded_identified(&w.grass_input).or_else(|| recorded_hashed(&w.grass_input)) {
                Some(sha) => Snapshot::hashed_in_process("generated://grass-input", w.grass_input.clone(), sha, crate::authority::MAX_BYTES)
                    .map_err(Into::into),
                None => ContentStore::admit("generated://grass-input", w.grass_input.clone()),
            };
            fn j<T>(h: std::thread::ScopedJoinHandle<'_, Result<T>>) -> Result<T> {
                h.join().unwrap_or_else(|_| invalid("admission worker panicked"))
            }
            (i, j(b), j(f), j(r), j(wd))
        });
        let input_sha = input_sha?;
        let mut converted_packets = vec![conv_bank?, conv_foliage?].into_iter();
        let mut file_snapshots = vec![runtime_s?, wind_s?].into_iter();
        let label = w.grass_input_label.clone().unwrap_or_else(|| content_label(&input_sha.sha256()));
        if label.starts_with(super::store::CONTENT_PREFIX) && label != content_label(&input_sha.sha256()) {
            return invalid("grass-input label names other content");
        }
        if w.grass_runtime.input_label()? != label {
            return invalid("runtime grass does not name this grass input");
        }
        let mut holds = Vec::new();
        let result = (|| -> Result<Value> {
            let hold = |s: Snapshot, holds: &mut Vec<[u8; 32]>| -> Result<Snapshot> {
                let s = content.insert(s)?;
                holds.push(s.sha256());
                Ok(s)
            };
            let mut inputs = Vec::new();
            // Carried payloads of both packets are held first, so a payload the other packet's
            // converter claimed is present before its retain (one holder per payload use, as before).
            let mut packets = Vec::new();
            for (converted, meta_snap) in converted_packets.by_ref() {
                let mut retains = Vec::new();
                for (sha, bytes) in converted.payloads {
                    match bytes {
                        Some(s) => {
                            hold(s, &mut holds)?;
                        }
                        None => retains.push(sha),
                    }
                }
                packets.push((retains, converted.thin, converted.metadata, meta_snap, converted.metadata_sha));
            }
            let mut packets = packets.into_iter();
            for role in ["bank", "foliage"] {
                let (retains, thin, metadata, meta_snap, metadata_sha) = packets.next().ok_or(crate::encoded::Error::Invalid("packet order"))?;
                for sha in retains {
                    if !content.retain(&sha)? {
                        // Released concurrently since the check: refuse, do not invent.
                        return invalid(RELEASED_DURING_CONVERSION);
                    }
                    holds.push(sha);
                }
                hold(thin, &mut holds)?;
                let meta_admitted = match meta_snap {
                    Some(s) => s,
                    None => admit_packet_json(format!("generated://{key}/{role}/packet.json"), &metadata, metadata_sha)?,
                };
                let meta = hold(meta_admitted, &mut holds)?;
                inputs.push(json!({"role":role,"encoding":"texture-reference-v1",
                    "reference":{"path":content_label(&meta.sha256()),"sha256":hex(meta.sha256()),"bytes":meta.len()},
                    "logical":{"sha256":metadata["legacy"]["sha256"],"bytes":metadata["legacy"]["bytes"]}}));
            }
            for role in ["grass-runtime", "grass-input", "source-wind"] {
                let s = if role == "grass-input" {
                    input_sha.clone()
                } else {
                    file_snapshots.next().ok_or(crate::encoded::Error::Invalid("file order"))?
                };
                let s = hold(s, &mut holds)?;
                let path = if role == "grass-input" { label.clone() } else { content_label(&s.sha256()) };
                inputs.push(json!({"role":role,"encoding":"original-file",
                    "reference":{"path":path,"sha256":hex(s.sha256()),"bytes":s.len()}}));
            }
            Ok(json!({"storageSchema":ROW_SCHEMA,"status":ROW_STATUS,"worldSHA256":hex(self.identity()),
                "bounds":key.bounds_json(),"inputs":inputs,"provenance":w.provenance.clone()}))
        })();
        let row = match result {
            Ok(row) => Arc::new(row),
            Err(e) => {
                for sha in &holds {
                    let _ = content.release(sha);
                }
                return Err(e);
            }
        };
        let key_str = key.to_string();
        let demand_memo = if super::validate::demand_row_memo_on() {
            match super::validate::demand_len_and_content_raw(&key_str, &row, self.identity()) {
                Ok(m) => Some(m),
                Err(e) => {
                    for sha in &holds {
                        let _ = content.release(sha);
                    }
                    return Err(e);
                }
            }
        } else {
            None
        };
        let mut c = self.inner.lock()?;
        // bank_template: a released window is re-admitted only with the identical row (every content
        // reference and the provenance equal); it keeps its sequence, so the row the consumer
        // already holds stays valid.
        if let Some(e) = c.rows.get_mut(&key).filter(|e| e.released) {
            if *e.row == *row {
                e.holds = holds;
                e.released = false;
                self.inner.unreleased_count.fetch_add(1, std::sync::atomic::Ordering::Release);
                if e.demand_memo.is_none() {
                    e.demand_memo = demand_memo;
                }
                return Ok((key_str, e.row.clone()));
            }
            drop(c);
            for sha in &holds {
                let _ = content.release(sha);
            }
            return invalid("re-produced window differs from its catalogued row");
        }
        if c.rows.contains_key(&key) {
            drop(c);
            for sha in &holds {
                let _ = content.release(sha);
            }
            return invalid("generated window catalogued concurrently");
        }
        c.sequence += 1;
        let sequence = c.sequence;
        c.rows.insert(key, Entry { row: row.clone(), sequence, holds, released: false, demand_memo });
        self.inner.unreleased_count.fetch_add(1, std::sync::atomic::Ordering::Release);
        Ok((key_str, row))
    }
    /// bank_template: drops the content holds of every catalogued window for which `keep` is false
    /// (e.g. not prepared, desired or wanted); rows stay catalogued. A released window must be
    /// re-produced and passed to [`Self::add_window`] before it is prepared again (preparing it
    /// earlier is refused: its content is absent). Returns (windows released by this call, store
    /// bytes released). Payloads shared with a kept window stay; prepared windows keep their own
    /// pinned allocations until dropped.
    pub fn release_payloads(&self, keep: &dyn Fn(&WindowKey) -> bool) -> Result<(usize, u64)> {
        let r = self.release_payloads_deferred(keep)?;
        Ok((r.windows.len(), r.bytes))
    }
    /// perf/bank_template: [`Self::release_payloads`] without freeing anything. The world lock is
    /// held only for the row edit; the store entries whose last holder this was are removed from
    /// the store and returned in [`Released::snapshots`], so the caller drops them on a thread of
    /// its choice (the viewer: its dropper thread, not the frame thread).
    pub fn release_payloads_deferred(&self, keep: &dyn Fn(&WindowKey) -> bool) -> Result<Released> {
        self.release_payloads_deferred_try(keep, false)
    }
    /// loadperf Report 80: non-blocking frame-thread variant of [`Self::release_payloads_deferred`].
    /// When `fast` is true: skips acquiring the catalogue lock when `unreleased_count == 0`,
    /// uses `try_lock` so a concurrent producer `add_window` never stalls the frame thread, and
    /// releases all content holds in one [`ContentStore::take_batch`] lock.
    pub fn release_payloads_deferred_try(&self, keep: &dyn Fn(&WindowKey) -> bool, fast: bool) -> Result<Released> {
        if fast && self.inner.unreleased_count.load(std::sync::atomic::Ordering::Acquire) == 0 {
            return Ok(Released { windows: Vec::new(), bytes: 0, snapshots: Vec::new() });
        }
        let mut windows = Vec::new();
        let mut holds = Vec::new();
        {
            let mut guard = if fast {
                match self.inner.catalogue.try_lock() {
                    Ok(g) => g,
                    Err(std::sync::TryLockError::WouldBlock) => {
                        return Ok(Released { windows: Vec::new(), bytes: 0, snapshots: Vec::new() });
                    }
                    Err(std::sync::TryLockError::Poisoned(_)) => {
                        return Err(crate::encoded::Error::Invalid("catalogue poisoned"));
                    }
                }
            } else {
                self.inner.lock()?
            };
            for (key, e) in guard.rows.iter_mut() {
                if !e.released && !keep(key) {
                    e.released = true;
                    windows.push(key.to_string());
                    holds.append(&mut e.holds);
                }
            }
            if !windows.is_empty() {
                self.inner
                    .unreleased_count
                    .fetch_sub(windows.len(), std::sync::atomic::Ordering::AcqRel);
            }
        }
        let snapshots = if fast {
            self.inner.content.take_batch(&holds)?
        } else {
            let mut snapshots = Vec::new();
            for sha in &holds {
                snapshots.extend(self.inner.content.take(sha)?);
            }
            snapshots
        };
        let bytes = snapshots.iter().map(|s| s.len()).sum();
        Ok(Released { windows, bytes, snapshots })
    }
    /// bank_template: true while `key`'s payloads are released (re-produce it before preparing).
    pub fn is_released(&self, key: &str) -> Result<bool> {
        let key = WindowKey::parse(key)?;
        Ok(self.inner.lock()?.rows.get(&key).is_some_and(|e| e.released))
    }
    /// Drops the catalogue row and its content holds. Already prepared windows
    /// keep their own pinned allocations until dropped.
    pub fn remove_window(&self, key: &str) -> Result<bool> {
        let key = WindowKey::parse(key)?;
        let Some(entry) = self.inner.lock()?.rows.remove(&key) else { return Ok(false) };
        if !entry.released {
            self.inner.unreleased_count.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
        }
        if demand_fast_on() {
            drop(self.inner.content.take_batch(&entry.holds)?);
        } else {
            for sha in &entry.holds {
                self.inner.content.release(sha)?;
            }
        }
        Ok(true)
    }
}

/// Result of [`GeneratedWorld::release_payloads_deferred`]: the windows released by the call,
/// the store bytes they freed, and the store's copies of those payloads (drop them off the frame
/// thread; a payload still pinned elsewhere, e.g. by a prepared window, stays allocated anyway).
pub struct Released {
    pub windows: Vec<String>,
    pub bytes: u64,
    pub snapshots: Vec<Snapshot>,
}

/// Refusal text of a shared payload released between the presence check and the retain.
const RELEASED_DURING_CONVERSION: &str = "shared texture payload released during conversion";

#[cfg(test)]
mod hashed_tests {
    use super::*;
    use sha2::{Digest, Sha256};
    /// bank_template: a recorded digest is found for the same allocation only (deps 1209: on every
    /// lookup while the allocation lives); an equal copy in another allocation is hashed by
    /// admission as before.
    #[test]
    fn recorded_digest_is_bound_to_the_allocation() {
        let a: Arc<[u8]> = (0..4096u32).map(|i| i as u8).collect();
        let copy: Arc<[u8]> = a.to_vec().into();
        let sha: [u8; 32] = Sha256::digest(&a[..]).into();
        note_hashed(&a, sha);
        assert_eq!(recorded_hashed(&copy), None, "equal bytes in another allocation");
        assert_eq!(recorded_hashed(&a.clone()), Some(sha));
        assert_eq!(recorded_hashed(&a), Some(sha), "found again: a retried admission does not hash");
        let s = Snapshot::hashed_in_process("t", a.clone(), sha, crate::authority::MAX_BYTES).unwrap();
        assert_eq!(s.sha256(), ContentStore::admit("t", copy).unwrap().sha256());
        let b: Arc<[u8]> = vec![1u8; 16].into();
        note_hashed(&b, [7; 32]);
        drop(b);
        let c: Arc<[u8]> = vec![1u8; 16].into();
        assert_eq!(recorded_hashed(&c), None, "a dropped allocation's digest is never reused");
    }

    /// deps 1209 lh-grass (CPU test): an identity address is bound to its allocation, is found
    /// again on every lookup, survives more than `HASHED_CAP` other records (never evicted while
    /// live), and is dropped with its allocation.
    #[test]
    fn identity_address_is_bound_to_the_allocation_and_never_evicted() {
        let a: Arc<[u8]> = (0..4096u32).map(|i| (i * 7) as u8).collect();
        let copy: Arc<[u8]> = a.to_vec().into();
        GeneratedWorld::note_grass_input_identity(&a, [9; 32]);
        assert_eq!(recorded_identified(&copy), None, "equal bytes in another allocation");
        assert_eq!(recorded_identified(&a.clone()), Some([9; 32]));
        let others: Vec<Arc<[u8]>> = (0..HASHED_CAP + 8).map(|i| Arc::from(vec![i as u8; 32])).collect();
        for (i, o) in others.iter().enumerate() {
            note_hashed(o, [i as u8; 32]);
            GeneratedWorld::note_grass_input_identity(o, [i as u8; 32]);
        }
        assert_eq!(recorded_identified(&a), Some([9; 32]), "a live identity is never evicted");
        GeneratedWorld::note_grass_input_identity(&a, [10; 32]);
        assert_eq!(recorded_identified(&a), Some([10; 32]), "a re-noted allocation takes the new address");
        drop(others);
        let b: Arc<[u8]> = vec![3u8; 16].into();
        GeneratedWorld::note_grass_input_identity(&b, [11; 32]);
        drop(b);
        let c: Arc<[u8]> = vec![3u8; 16].into();
        assert_eq!(recorded_identified(&c), None, "a dropped allocation's identity is never reused");
    }

    /// Packet.json is named by the stored SHA-256 of its serialization
    /// without hashing (the stored value is taken as given), and hashed when none is stored.
    #[test]
    fn packet_json_takes_the_stored_metadata_digest() {
        let metadata = json!({"schema":"t","spans":[1, 2, 3]});
        let bytes = serde_json::to_vec(&metadata).unwrap();
        let sha: [u8; 32] = Sha256::digest(&bytes).into();
        let stored = admit_packet_json("t".into(), &metadata, Some(sha)).unwrap();
        let hashed = admit_packet_json("t".into(), &metadata, None).unwrap();
        assert_eq!((stored.sha256(), stored.bytes().to_vec()), (hashed.sha256(), bytes));
        assert_eq!(admit_packet_json("t".into(), &metadata, Some([5; 32])).unwrap().sha256(), [5; 32], "no integrity check");
    }
}

#[cfg(test)]
mod grass_runtime_packet_tests {
    use super::*;

    #[test]
    fn grass_label_reads_across_each_split_and_rejects_bad_prefixes() {
        let name = "source-grass.d12";
        let mut wire = b"D2GRRUN1".to_vec();
        wire.extend_from_slice(&(name.len() as u32).to_le_bytes());
        wire.extend_from_slice(name.as_bytes());
        wire.extend_from_slice(&[8, 9, 10]);
        let original = GrassRuntimePacket::from(Arc::from(wire.as_slice()));
        for split in 0..=wire.len() {
            let packet = GrassRuntimePacket::segmented(wire[..split].into(), wire[split..].into()).unwrap();
            let snapshot = packet.admit("window provenance".into()).unwrap();
            assert_eq!(packet.input_label().unwrap(), name);
            assert_eq!(packet.sha256(), original.sha256());
            assert_eq!(packet.chunks().flatten().copied().collect::<Vec<_>>(), wire);
            assert_eq!(runtime_grass_snapshot_label(&snapshot).unwrap(), name);
            assert_eq!(snapshot.provenance(), "window provenance");
            assert_eq!(snapshot.materialized_bytes(), 0);
        }

        let mut bad_utf8 = wire.clone();
        bad_utf8[12] = 0xff;
        let mut oversized = wire.clone();
        oversized[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        for bytes in [&[][..], &wire[..6], &wire[..12], &wire[..13], &bad_utf8, &oversized] {
            let split = bytes.len().min(9);
            let packet = GrassRuntimePacket::segmented(bytes[..split].into(), bytes[split..].into()).unwrap();
            let expected = runtime_grass_input_label(bytes).unwrap_err().to_string();
            assert_eq!(packet.input_label().unwrap_err().to_string(), expected);
        }
    }
}

#[cfg(test)]
mod span_retry_tests {
    use super::*;
    use crate::generation::window_packets::packet::PacketSpans;
    use std::sync::OnceLock;

    #[test]
    fn removed_shared_payload_is_recaptured_from_resident_packet_sources() -> Result<()> {
        let world = GeneratedWorld::new(&json!("direct retry"))?;
        let input: Arc<[u8]> = vec![42].into();
        let label = content_label(&Sha256::digest(&input).into());
        let mut runtime = b"D2GRRUN1".to_vec();
        runtime.extend_from_slice(&(label.len() as u32).to_le_bytes());
        runtime.extend_from_slice(label.as_bytes());
        let window = |key, original| {
            let packet = || {
                let packet = PacketSpans::resident_test_packet();
                if original {
                    let bytes: Arc<[u8]> = packet.chunks().flatten().copied().collect();
                    note_resident_ring(&bytes, packet.resident.unwrap());
                    StreamPacket::Original(bytes)
                } else {
                    StreamPacket::Spans(packet)
                }
            };
            GeneratedWindow {
                key: WindowKey { x: key, z: 0 }, bank: packet(), foliage: packet(),
                grass_runtime: Arc::<[u8]>::from(runtime.as_slice()).into(),
                grass_input: input.clone(), source_wind: vec![7].into(),
                grass_input_label: None, provenance: json!("fixture"),
            }
        };
        let (old, original_row) = world.add_stream_window(window(0, true))?;
        let baseline = world.content().stats()?;
        // Reproduce a stale presence observation shared by both workers. The old
        // row really leaves the store before either worker can retain the payload.
        let observed = OnceLock::new();
        let (_, row) = world.add_checking(&window(16, false), &|sha| {
            let seen = observed.get_or_init(|| {
                assert!(world.content().contains(sha).unwrap());
                assert!(world.remove_window(&old).unwrap());
                *sha
            });
            assert_eq!(seen, sha);
            true
        })?;
        assert_eq!(row["inputs"], original_row["inputs"]);
        assert_eq!(world.content().stats()?, baseline);
        assert!(world.remove_window("16-0")?);
        assert_eq!(world.content().stats()?.0, 0);
        Ok(())
    }

    #[test]
    fn publish_ranked_deferred_uses_producer_row_memo() -> Result<()> {
        let world = GeneratedWorld::new(&json!("demand memo 1204"))?;
        let input: Arc<[u8]> = vec![99].into();
        let label = content_label(&Sha256::digest(&input).into());
        let mut runtime = b"D2GRRUN1".to_vec();
        runtime.extend_from_slice(&(label.len() as u32).to_le_bytes());
        runtime.extend_from_slice(label.as_bytes());
        let packet = PacketSpans::resident_test_packet();
        let (key, row_arc) = world.add_stream_window_arc(GeneratedWindow {
            key: WindowKey { x: 32, z: 16 },
            bank: StreamPacket::Spans(packet.clone()),
            foliage: StreamPacket::Spans(packet),
            grass_runtime: Arc::<[u8]>::from(runtime.as_slice()).into(),
            grass_input: input,
            source_wind: vec![1].into(),
            grass_input_label: None,
            provenance: json!({"bankDraws": [{"entity": "e1", "world": [1.0, 2.0]}]}),
        })?;
        let validator = world.validator();
        let expected_hash = validator.demand_content(&key, &row_arc)?;
        let expected_len = super::super::validate::json_len(&row_arc)?;
        assert_eq!(validator.cached_demand_memo(&key, &row_arc), Some((expected_len, expected_hash)));
        // An equal row moved into a fresh Arc (the stage load's publish) takes the
        // memo too; another row does not.
        let fresh = Arc::new((*row_arc).clone());
        assert_eq!(validator.cached_demand_memo(&key, &fresh), Some((expected_len, expected_hash)));
        let mut other = (*row_arc).clone();
        other["provenance"] = json!("other");
        assert_eq!(validator.cached_demand_memo(&key, &Arc::new(other)), None);

        let limits = crate::streaming_runtime::Limits {
            windows: 8,
            completed: 4,
            total_row_bytes: 1024 * 1024,
            source_fact_cache_bytes: 1024 * 1024,
        };
        let mut driver = super::super::GeneratedDriver::start(&world, 1, limits).unwrap();
        let mut stale = Vec::new();
        driver
            .publish_ranked_deferred(
                1,
                vec![(
                    crate::streaming_runtime::RequestedWindow {
                        key: key.clone(),
                        row: row_arc.clone(),
                        priority: crate::streaming::Priority::Current,
                    },
                    0,
                )],
                &mut stale,
            )
            .unwrap();
        let timing = driver.last_publish_timing().expect("publish timing");
        assert_eq!(timing.hashed, 0, "producer-memoized Arc<Value> must hit without frame-thread hashing");
        let desired = driver.desired().unwrap();
        assert_eq!(desired.len(), 1);
        assert_eq!(desired[0].0.key, key);
        assert_eq!(desired[0].0.content, expected_hash);
        drop(driver);
        Ok(())
    }

    /// stream-row-limit 1210 (Pandemonium Fortress gate plan: `runtime protocol: row metadata bound`):
    /// the worst-case generated demand fits the row bound by design. The client's 64 demanded windows
    /// (`GENERATED_DEMAND`), each with a 1 MiB row (above the largest measured row of every gate plan,
    /// `examples/stream_rows`), publish under the client's 16 MiB bound and even under a 1 MiB bound:
    /// a catalogued row is a reference in the snapshot (`demand_reference_bytes`), not a copy. Before 1210
    /// the same snapshot charged 64 MiB. A row the catalogue does not own is still charged in full and refused.
    #[test]
    fn worst_case_demand_snapshot_fits_row_bound() -> Result<()> {
        use super::super::demand_reference_bytes;
        use crate::streaming_runtime::{Limits, RequestedWindow};
        const WINDOWS: usize = 64; // d2r-render world_host/source.rs GENERATED_DEMAND
        const ROW_PROVENANCE: usize = 1 << 20;
        const CLIENT_BOUND: usize = 16 * 1024 * 1024; // the client's total_row_bytes
        // By design: even the longest key (512 bytes) at the driver's window ceiling (4096) stays far below
        // the client's bound, so no catalogued demand can fail on row bytes.
        assert!(4096 * demand_reference_bytes(512) < CLIENT_BOUND / 4);
        let world = GeneratedWorld::new(&json!("row limit 1210"))?;
        let packet = PacketSpans::resident_test_packet();
        let mut rows = Vec::new();
        for i in 0..WINDOWS {
            let input: Arc<[u8]> = vec![i as u8, 0x12].into();
            let label = content_label(&Sha256::digest(&input).into());
            let mut runtime = b"D2GRRUN1".to_vec();
            runtime.extend_from_slice(&(label.len() as u32).to_le_bytes());
            runtime.extend_from_slice(label.as_bytes());
            let (key, row) = world.add_stream_window_arc(GeneratedWindow {
                key: WindowKey { x: (i % 8) as i64 * 16, z: (i / 8) as i64 * 16 },
                bank: StreamPacket::Spans(packet.clone()),
                foliage: StreamPacket::Spans(packet.clone()),
                grass_runtime: Arc::<[u8]>::from(runtime.as_slice()).into(),
                grass_input: input,
                source_wind: vec![i as u8].into(),
                grass_input_label: None,
                provenance: json!({"bankDraws": [], "padding": "d".repeat(ROW_PROVENANCE)}),
            })?;
            assert!(super::super::validate::json_len(&row)? > ROW_PROVENANCE);
            rows.push((key, row));
        }
        let full: usize = rows.iter().map(|(_, r)| super::super::validate::json_len(r).unwrap()).sum();
        assert!(full > 4 * CLIENT_BOUND, "the old accounting charged {full} bytes");
        let refs: usize = rows.iter().map(|(k, _)| demand_reference_bytes(k.len())).sum();
        let request = |rows: &[(String, Arc<Value>)]| -> Vec<(RequestedWindow, u64)> {
            rows.iter().map(|(k, r)| (RequestedWindow { key: k.clone(), row: r.clone(), priority: crate::streaming::Priority::Safety }, 0)).collect()
        };
        // One world, one authority epoch: each driver continues its sequence.
        for (round, bound) in [CLIENT_BOUND, 1024 * 1024].into_iter().enumerate() {
            let seq = round as u64 * 10;
            let limits = Limits { windows: WINDOWS, completed: 8, total_row_bytes: bound, source_fact_cache_bytes: 32 * 1024 * 1024 };
            let mut driver = super::super::GeneratedDriver::start(&world, 1, limits).unwrap();
            let mut stale = Vec::new();
            driver.publish_ranked_deferred(seq + 1, request(&rows), &mut stale).unwrap();
            let t = driver.last_publish_timing().unwrap();
            assert_eq!((t.charged_bytes, t.catalogued_bytes), (refs, full));
            // A republish (the driver's own row memo) and an equal row in a fresh Arc charge the same.
            let mut fresh = rows.clone();
            fresh[0].1 = Arc::new((*rows[0].1).clone());
            driver.publish_ranked_deferred(seq + 2, request(&fresh), &mut stale).unwrap();
            assert_eq!(driver.last_publish_timing().unwrap().charged_bytes, refs);
            assert_eq!(driver.desired().unwrap().len(), WINDOWS);
            // A row the catalogue does not own is carried, so it is charged at its full length.
            let mut foreign = rows.clone();
            let mut altered = (*rows[1].1).clone();
            altered["provenance"]["padding"] = json!("e".repeat(ROW_PROVENANCE));
            foreign[1].1 = Arc::new(altered);
            let r = driver.publish_ranked_deferred(seq + 3, request(&foreign), &mut stale);
            if bound < 2 * ROW_PROVENANCE {
                assert!(matches!(r, Err(crate::streaming_runtime::Error::Invalid("row metadata bound"))));
            } else {
                r.unwrap();
                let t = driver.last_publish_timing().unwrap();
                assert!(t.charged_bytes > ROW_PROVENANCE && t.charged_bytes < 2 * ROW_PROVENANCE, "{t:?}");
            }
            drop(stale);
            drop(driver);
        }
        Ok(())
    }

    #[test]
    fn demand_fast_release_batch_and_authority_tickets() -> Result<()> {
        assert!(demand_fast_for(None));
        assert!(demand_fast_for(Some("1")));
        assert!(!demand_fast_for(Some("0")));
        assert!(!demand_fast_for(Some(" 0 ")));

        let world = GeneratedWorld::new(&json!("demand fast 1204"))?;
        let input: Arc<[u8]> = vec![77].into();
        let label = content_label(&Sha256::digest(&input).into());
        let mut runtime = b"D2GRRUN1".to_vec();
        runtime.extend_from_slice(&(label.len() as u32).to_le_bytes());
        runtime.extend_from_slice(label.as_bytes());
        let packet = PacketSpans::resident_test_packet();
        let (k1, r1) = world.add_stream_window_arc(GeneratedWindow {
            key: WindowKey { x: 16, z: 0 },
            bank: StreamPacket::Spans(packet.clone()),
            foliage: StreamPacket::Spans(packet.clone()),
            grass_runtime: Arc::<[u8]>::from(runtime.as_slice()).into(),
            grass_input: input.clone(),
            source_wind: vec![2].into(),
            grass_input_label: None,
            provenance: json!({}),
        })?;
        assert_eq!(world.inner.unreleased_count.load(std::sync::atomic::Ordering::Acquire), 1);
        // Keeping all rows releases nothing.
        let rel0 = world.release_payloads_deferred_try(&|_| true, true)?;
        assert!(rel0.windows.is_empty());
        assert_eq!(world.inner.unreleased_count.load(std::sync::atomic::Ordering::Acquire), 1);
        // Releasing drops holds in one ContentStore batch and zeroes unreleased_count.
        let rel1 = world.release_payloads_deferred_try(&|_| false, true)?;
        assert_eq!(rel1.windows, vec![k1.clone()]);
        assert_eq!(world.inner.unreleased_count.load(std::sync::atomic::Ordering::Acquire), 0);
        // Subsequent call takes the zero-lock fast path.
        let rel2 = world.release_payloads_deferred_try(&|_| false, true)?;
        assert!(rel2.windows.is_empty());
        // Authority::publish_with_tickets matches publish + ticket and preserves unchanged tickets.
        let validator = world.validator();
        let h1 = validator.demand_content(&k1, &r1)?;
        let mut m = BTreeMap::new();
        m.insert(k1.clone(), h1);
        let t1 = world.authority().publish_with_tickets(1, m.clone()).unwrap();
        let t2 = world.authority().publish_with_tickets(2, m).unwrap();
        assert_eq!(t1.len(), 1);
        assert_eq!(t2[&k1].sequence(), 2);
        assert!(world.authority().source().check_ticket(&t1[&k1]).is_ok());
        assert!(world.authority().source().check_ticket(&t2[&k1]).is_ok());
        Ok(())
    }
}
