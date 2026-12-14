//! 908 per-piece reflective planes for generated windows (893 collector inputs).
//!
//! The 893 path ([`crate::reflective_planes`]) classifies the placed models of
//! one region assembly (from_window_sources region-5) and hands the census placements to
//! the original collector. Generated windows have one assembly per piece
//! ([`super::world::PieceRecord::assembly`], region coordinates: absolute HD x,
//! so negative piece indices give negative x). This module produces the same
//! placement set per piece and recombines any set of pieces into the order the
//! region path would have produced for the joined fixture of those pieces.
//!
//! Source data and per-placement transforms are exactly the 893 ones: every
//! piece assembly is reduced to its plane-carrying rows and passed through
//! [`PlaneCensus::classify`] (same transform-chain composition, same room-ground
//! matrix, same refusal of rotated/scaled chains). Model planes come from
//! [`model_planes`] on the original `.model` bytes and are cached once per model
//! as immutable `Arc<[SourcePlane]>` shared by every piece ([`PlaneModels`]).
//!
//! Region order (observed in from_window_sources region-5 `assembly.json`, verified by
//! `tests/generation_piece_reflections.rs`): the joined assembly lists all
//! preset rows (pieces ascending), then all cluster rows (pieces ascending),
//! and room ground after the placements (pieces ascending). [`world_placed`]
//! reproduces that order for any piece set: key (class, piece, row).
//!
//! AUTHORED (host conventions, not original behaviour):
//! - window key `X-Z` in tiles covers HD `[10X, 10Z, 10X+160, 10Z+160]`
//!   ([`window_bounds`]), the 908 streaming window convention;
//! - a window's plane set is the 893 `in_bounds` filter (inclusive rectangle
//!   overlap) over the supplied pieces in region order; for the unbounded world
//!   the caller supplies pieces `p-1..=p+1` ([`needed_pieces`]). A piece whose
//!   planes reach a whole piece beyond its own strip is refused as unresolved,
//!   so a neighbour set can never silently miss a plane;
//! - record labels `piece[i].placements[k]` / `piece[i].roomGround[k]` (the
//!   region path labels `placements[k]` with region-wide k).
//!
//! UNRESOLVED (inherited from 893, not substituted): the native entity
//! visibility helper; [`collect_window`] offers every window placement as
//! visible, like the 893 region fixture's `records_if_all_visible`.
//! Windows outside the authored corridor strip have no pieces and are refused.
use super::assembled::{AssembledPiece, PlacementKind};
use super::world::{PIECE_HD, PieceRecord, WINDOW_TILES, window_piece, Corridor};
use crate::reflective_planes::{self as rp, Collected, Error, PlaneCensus, PlacedPlanes, Result, SourcePlane, model_planes};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

/// HD units per tile.
pub const TILE_HD: i64 = 10;

type Loader = dyn Fn(&str) -> Result<Arc<[SourcePlane]>> + Send + Sync;

/// loadperf Report 84: process-wide path-keyed `PlaneModels` cache returning `Arc<[SourcePlane]>`
/// directly (zero `to_vec()`), plus single-lock batch `PlaneDiskMemo` resolution in
/// `resolve_many` so warm act opens resolve cached models under one lock with zero thread spawns.
/// Off: `D2R_PLANE_MODELS_GLOBAL=0`.
pub const PLANE_MODELS_GLOBAL_ENV: &str = "D2R_PLANE_MODELS_GLOBAL";

pub fn plane_models_global_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| plane_models_global_for(std::env::var(PLANE_MODELS_GLOBAL_ENV).ok().as_deref()))
}

fn plane_models_global_for(v: Option<&str>) -> bool {
    !v.is_some_and(|s| s.trim() == "0")
}

/// Stage-level timing & cache hit stats emitted by `PiecePlanes::classify_piece_timed` for
/// `PieceScene` diagnostics.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlaneStageTiming {
    pub s1_ms: f64,
    pub s2_ms: f64,
    pub s3_ms: f64,
    pub s4_ms: f64,
    pub unique_rows: usize,
    pub distinct_models: usize,
    pub cache_hits: usize,
    pub disk_hits: usize,
    pub casc_misses: usize,
}

/// loadperf build 8: the planes of one original model file, decoded once per process. Each world builds its own
/// [`PlaneModels`], and the pieces of a world are classified on parallel threads that all met its empty cache: a
/// warm join read single models up to 21 times (294 MiB of reads for 47 MiB of files) and decoded each copy
/// (1.6 CPU-seconds in the join profile). Keyed by path, length and modification time; a second thread asking for a
/// model that is being decoded waits for it. `None`: not decoded here (unreadable, or a decode error the caller
/// reports through the direct path). `D2R_PLANE_MEMO=0`: decoded per world and thread, as before.
fn file_planes(path: &std::path::Path) -> Option<Arc<[SourcePlane]>> {
    use std::sync::{Mutex, OnceLock};
    type Key = (PathBuf, u64, Option<std::time::SystemTime>);
    type Slot = Arc<OnceLock<Option<Arc<[SourcePlane]>>>>;
    static ON: OnceLock<bool> = OnceLock::new();
    static MEMO: Mutex<Option<HashMap<Key, Slot>>> = Mutex::new(None);
    if !*ON.get_or_init(|| std::env::var("D2R_PLANE_MEMO").map_or(true, |v| v.trim() != "0")) {
        return None;
    }
    let meta = std::fs::metadata(path).ok()?;
    let key = (path.to_path_buf(), meta.len(), meta.modified().ok());
    let slot = MEMO.lock().ok()?.get_or_insert_with(HashMap::new).entry(key).or_default().clone();
    slot.get_or_init(|| std::fs::read(path).ok().and_then(|bytes| model_planes(&bytes).ok()).map(Into::into)).clone()
}

const PLANE_DISK_MAGIC: &[u8; 8] = b"D2PLN01\0";
/// V2. The memo holds model-local decoded planes, which the
/// rotated-plane retention does not change (it transforms them per placement after the lookup and never writes
/// them back). The bump is a deliberate one-time re-decode so no cache written before the merge is reused.
const PLANE_DISK_FILE: &str = "planes1204-v2.bin";
const PLANE_BYTES: usize = 36;

fn plane_disk_memo_for(v: Option<&str>) -> bool {
    !v.is_some_and(|s| s.trim() == "0")
}

/// Persistent binary cache of decoded `ReflectivePlanes` per CASC content key, stored in
/// `<mirror>/planes-v2.bin` beside `techniques-v1.tsv` and `texsha-v1.bin`. Eliminates
/// 1.1–1.6 s per-act CASC reads + Granny2 decompressions on warm launches and act warps (98%+ of models
/// carry 0 reflective planes). `D2R_PLANE_DISK_MEMO=0`: RAM-only per process, as before.
struct PlaneDiskMemo {
    known: RwLock<HashMap<[u8; 16], Arc<[SourcePlane]>>>,
    file: std::sync::Mutex<Option<std::fs::File>>,
    empty: Arc<[SourcePlane]>,
}

impl PlaneDiskMemo {
    fn open_at(path: &std::path::Path) -> Self {
        use std::io::Write;
        let empty: Arc<[SourcePlane]> = Arc::from(Vec::new());
        let mut known: HashMap<[u8; 16], Arc<[SourcePlane]>> = HashMap::new();
        let mut valid_len: Option<usize> = None;
        if let Ok(bytes) = std::fs::read(path) {
            if bytes.starts_with(PLANE_DISK_MAGIC) {
                let mut pos = PLANE_DISK_MAGIC.len();
                while pos + 18 <= bytes.len() {
                    let count = u16::from_le_bytes([bytes[pos + 16], bytes[pos + 17]]) as usize;
                    let rec_bytes = match count.checked_mul(PLANE_BYTES).and_then(|n| n.checked_add(18)) {
                        Some(n) => n,
                        None => break,
                    };
                    let Some(end) = pos.checked_add(rec_bytes) else { break };
                    if end > bytes.len() {
                        break;
                    }
                    let mut ckey = [0u8; 16];
                    ckey.copy_from_slice(&bytes[pos..pos + 16]);
                    let planes = if count == 0 {
                        empty.clone()
                    } else {
                        let mut v = Vec::with_capacity(count);
                        let mut cur = pos + 18;
                        let rd = |b: &[u8], o: usize| f32::from_bits(u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]));
                        for _ in 0..count {
                            v.push(SourcePlane {
                                position: [rd(&bytes, cur), rd(&bytes, cur + 4), rd(&bytes, cur + 8)],
                                normal: [rd(&bytes, cur + 12), rd(&bytes, cur + 16), rd(&bytes, cur + 20)],
                                size: [rd(&bytes, cur + 24), rd(&bytes, cur + 28), rd(&bytes, cur + 32)],
                            });
                            cur += PLANE_BYTES;
                        }
                        Arc::from(v)
                    };
                    known.insert(ckey, planes);
                    pos = end;
                }
                valid_len = Some(pos);
                if pos < bytes.len() {
                    if let Ok(f) = std::fs::OpenOptions::new().write(true).open(path) {
                        let _ = f.set_len(pos as u64);
                    }
                }
            }
        }
        let file = (|| -> Option<std::fs::File> {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if valid_len.is_none() {
                let mut f = std::fs::OpenOptions::new().create(true).write(true).truncate(true).open(path).ok()?;
                f.write_all(PLANE_DISK_MAGIC).ok()?;
            }
            std::fs::OpenOptions::new().create(true).append(true).open(path).ok()
        })();
        Self { known: RwLock::new(known), file: std::sync::Mutex::new(file), empty }
    }

    fn global(g: &'static d2r_assets::gamefiles::GameFiles) -> Option<&'static Self> {
        static DISK: std::sync::OnceLock<Option<PlaneDiskMemo>> = std::sync::OnceLock::new();
        DISK.get_or_init(|| {
            if !plane_disk_memo_for(std::env::var("D2R_PLANE_DISK_MEMO").ok().as_deref()) {
                return None;
            }
            Some(Self::open_at(&g.mirror().join(PLANE_DISK_FILE)))
        })
        .as_ref()
    }

    fn get(&self, key: &[u8; 16]) -> Option<Arc<[SourcePlane]>> {
        self.known.read().ok().and_then(|m| m.get(key).cloned())
    }

    fn note(&self, key: [u8; 16], planes: &Arc<[SourcePlane]>) {
        use std::io::Write;
        let Ok(count) = u16::try_from(planes.len()) else { return };
        let stored = if planes.is_empty() { self.empty.clone() } else { planes.clone() };
        if let Ok(mut m) = self.known.write() {
            if m.contains_key(&key) {
                return;
            }
            m.insert(key, stored);
        }
        let mut buf = Vec::with_capacity(18 + planes.len() * PLANE_BYTES);
        buf.extend_from_slice(&key);
        buf.extend_from_slice(&count.to_le_bytes());
        for p in planes.iter() {
            for arr in [p.position, p.normal, p.size] {
                for f in arr {
                    buf.extend_from_slice(&f.to_bits().to_le_bytes());
                }
            }
        }
        if let Some(f) = self.file.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            let _ = f.write_all(&buf);
        }
    }
}

fn ckey_planes(g: &'static d2r_assets::gamefiles::GameFiles, rel: &str) -> Option<Arc<[SourcePlane]>> {
    use std::sync::{Mutex, OnceLock};
    type Slot = Arc<OnceLock<Option<Arc<[SourcePlane]>>>>;
    static ON: OnceLock<bool> = OnceLock::new();
    static MEMO: Mutex<Option<HashMap<[u8; 16], Slot>>> = Mutex::new(None);
    if !*ON.get_or_init(|| std::env::var("D2R_PLANE_MEMO").map_or(true, |v| v.trim() != "0")) {
        return None;
    }
    let key = g.content_key_bytes(rel)?;
    let disk = PlaneDiskMemo::global(g);
    if let Some(planes) = disk.and_then(|d| d.get(&key)) {
        return Some(planes);
    }
    let slot = MEMO.lock().ok()?.get_or_insert_with(HashMap::new).entry(key).or_default().clone();
    slot.get_or_init(|| {
        if let Some(planes) = disk.and_then(|d| d.get(&key)) {
            return Some(planes);
        }
        let decoded: Arc<[SourcePlane]> = g.read(rel).ok().and_then(|bytes| model_planes(&bytes).ok())?.into();
        if let Some(d) = disk {
            d.note(key, &decoded);
        }
        Some(decoded)
    })
    .clone()
}

/// Thread-safe cache of original model planes, shared by all pieces. Every
/// model is decoded once; the planes are immutable `Arc<[SourcePlane]>`.
pub struct PlaneModels {
    loader: Box<Loader>,
    cache: RwLock<HashMap<String, Arc<[SourcePlane]>>>,
    uses_active_gamefiles: bool,
}

impl PlaneModels {
    /// `loader` returns the source planes of one normalized model path
    /// (production: original bytes through [`model_planes`]).
    pub fn new(loader: impl Fn(&str) -> Result<Vec<SourcePlane>> + Send + Sync + 'static) -> Arc<Self> {
        Self::new_arc(move |m| Ok(Arc::from(loader(m)?)))
    }
    /// loadperf Report 84: construct with a loader returning `Arc<[SourcePlane]>` directly (zero `to_vec()`).
    pub fn new_arc(loader: impl Fn(&str) -> Result<Arc<[SourcePlane]>> + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self { loader: Box::new(loader), cache: RwLock::new(HashMap::new()), uses_active_gamefiles: false })
    }
    /// Original `.model` files read from extracted roots in search order (the
    /// 878/906 host census roots: worker source, endless source, `.local/extracted`).
    pub fn from_roots(roots: Vec<PathBuf>) -> Arc<Self> {
        if plane_models_global_on() {
            static GLOBAL: std::sync::Mutex<Option<std::collections::BTreeMap<Vec<PathBuf>, Arc<PlaneModels>>>> = std::sync::Mutex::new(None);
            if let Ok(mut guard) = GLOBAL.lock() {
                let map = guard.get_or_insert_with(std::collections::BTreeMap::new);
                if let Some(cached) = map.get(&roots) {
                    return cached.clone();
                }
                let created = Self::from_roots_uncached(roots.clone(), true);
                map.insert(roots, created.clone());
                return created;
            }
        }
        Self::from_roots_uncached(roots, false)
    }
    fn from_roots_uncached(roots: Vec<PathBuf>, batch_disk: bool) -> Arc<Self> {
        let uses_active = batch_disk
            && d2r_assets::gamefiles::active().is_some_and(|g| roots.iter().any(|r| r == g.mirror()));
        Arc::new(Self {
            loader: Box::new(move |m| {
                if let Some(g) = d2r_assets::gamefiles::active() {
                    if roots.iter().any(|r| r == g.mirror()) {
                        if let Some(planes) = ckey_planes(g, m) {
                            return Ok(planes);
                        }
                        if let Ok(b) = g.read(m) {
                            return Ok(Arc::from(model_planes(&b)?));
                        }
                    }
                }
                if let Some(p) = d2r_assets::gamefiles::find(&roots, m) {
                    if let Some(planes) = file_planes(&p) {
                        return Ok(planes);
                    }
                    if let Ok(b) = std::fs::read(p) {
                        return Ok(Arc::from(model_planes(&b)?));
                    }
                }
                Err(Error::Model { path: m.into(), message: "absent from every model root".into() })
            }),
            cache: RwLock::new(HashMap::new()),
            uses_active_gamefiles: uses_active,
        })
    }
    /// The host default roots under the repository.
    pub fn host_roots(repo: &std::path::Path) -> Vec<PathBuf> {
        d2r_assets::gamefiles::roots(repo, &["artifacts/blood-moor-map-worker/source", "artifacts/blood-moor-endless151/source", ".local/extracted"])
    }
    /// Planes of one model (path separators normalized to `/`).
    pub fn get(&self, model: &str) -> Result<Arc<[SourcePlane]>> {
        let norm: std::borrow::Cow<'_, str> = if model.contains('\\') {
            std::borrow::Cow::Owned(model.replace('\\', "/"))
        } else {
            std::borrow::Cow::Borrowed(model)
        };
        if let Some(p) = self.cache.read().unwrap().get(norm.as_ref()) {
            return Ok(p.clone());
        }
        // Decoded outside the lock; deterministic, so a concurrent duplicate is harmless.
        let planes: Arc<[SourcePlane]> = (self.loader)(norm.as_ref())?;
        Ok(self.cache.write().unwrap().entry(norm.into_owned()).or_insert(planes).clone())
    }
    /// loadperf build 9: decode the models of one piece on parallel threads before its rows are classified.
    /// The classification asks for each model in row order on its one thread; for the start piece of a join that
    /// was 770 models and 1.1 s of decoding on the thread `Scene::new` waits for (the longest chain of the open in
    /// the build-8 profile). The warm-up only fills the cache: a model that fails here fails again, in row order,
    /// in the classification. `D2R_PLANE_THREADS=0`: one by one, as before; another number sets the threads.
    pub fn warm<'a>(&self, models: impl IntoIterator<Item = &'a str>) {
        static THREADS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        let threads = *THREADS.get_or_init(|| {
            let host = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
            std::env::var("D2R_PLANE_THREADS").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(host)
        });
        if threads < 2 {
            return;
        }
        let todo: Vec<String> = {
            let cache = self.cache.read().unwrap();
            let mut seen_ref: std::collections::HashSet<&'a str> = std::collections::HashSet::new();
            let mut seen_norm: std::collections::HashSet<String> = std::collections::HashSet::new();
            models
                .into_iter()
                .filter_map(|m| {
                    if !m.contains('\\') {
                        if !seen_ref.insert(m) || cache.contains_key(m) {
                            return None;
                        }
                        return Some(m.to_owned());
                    }
                    let norm = m.replace('\\', "/");
                    if cache.contains_key(&norm) || !seen_norm.insert(norm.clone()) {
                        None
                    } else {
                        Some(norm)
                    }
                })
                .collect()
        };
        if todo.len() < 2 * threads {
            return;
        }
        let next = std::sync::atomic::AtomicUsize::new(0);
        let results: Vec<Vec<(String, Arc<[SourcePlane]>)>> = std::thread::scope(|s| {
            let mut handles = Vec::with_capacity(threads);
            for _ in 0..threads {
                let next = &next;
                let todo = &todo;
                let work = move || {
                    let mut local = Vec::new();
                    while let Some(m) = todo.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                        if let Ok(p) = (self.loader)(m) {
                            local.push((m.clone(), p));
                        }
                    }
                    local
                };
                match std::thread::Builder::new().name("plane models".into()).spawn_scoped(s, work) {
                    Ok(h) => handles.push(h),
                    Err(_) => break,
                }
            }
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        if !results.is_empty() {
            let mut cache = self.cache.write().unwrap();
            for chunk in results {
                for (m, planes) in chunk {
                    cache.entry(m).or_insert(planes);
                }
            }
        }
    }
    /// loadperf Report 83/84: resolve a slice of distinct model paths under a single read lock,
    /// then single-lock batch-resolving warm disk hits from `PlaneDiskMemo` before spawning
    /// `warm` only for true CASC misses, falling back to `get` only for stragglers/errors.
    pub fn resolve_many<'a>(&self, unique_models: &[&'a str]) -> Result<HashMap<&'a str, Arc<[SourcePlane]>>> {
        self.resolve_many_stats(unique_models).map(|(m, _)| m)
    }
    fn resolve_many_stats<'a>(&self, unique_models: &[&'a str]) -> Result<(HashMap<&'a str, Arc<[SourcePlane]>>, (usize, usize, usize))> {
        let mut out: HashMap<&'a str, Arc<[SourcePlane]>> = HashMap::with_capacity(unique_models.len());
        let mut misses: Vec<&'a str> = Vec::new();
        let mut cache_hits = 0usize;
        let mut disk_hits = 0usize;
        {
            let cache = self.cache.read().unwrap();
            for &m in unique_models {
                let hit = if !m.contains('\\') {
                    cache.get(m).cloned()
                } else {
                    let norm = m.replace('\\', "/");
                    cache.get(&norm).cloned()
                };
                match hit {
                    Some(p) => {
                        cache_hits += 1;
                        out.insert(m, p);
                    }
                    None => misses.push(m),
                }
            }
        }
        if !misses.is_empty() && self.uses_active_gamefiles {
            if let Some(g) = d2r_assets::gamefiles::active() {
                if let Some(disk) = PlaneDiskMemo::global(g) {
                    let mut to_cache: Vec<(String, Arc<[SourcePlane]>)> = Vec::new();
                    let mut still: Vec<&'a str> = Vec::new();
                    if let Ok(known) = disk.known.read() {
                        for &m in &misses {
                            let norm: std::borrow::Cow<'_, str> = if m.contains('\\') {
                                std::borrow::Cow::Owned(m.replace('\\', "/"))
                            } else {
                                std::borrow::Cow::Borrowed(m)
                            };
                            if let Some(planes) = g.content_key_bytes(norm.as_ref()).and_then(|k| known.get(&k)).cloned() {
                                disk_hits += 1;
                                out.insert(m, planes.clone());
                                to_cache.push((norm.into_owned(), planes));
                            } else {
                                still.push(m);
                            }
                        }
                    } else {
                        still = std::mem::take(&mut misses);
                    }
                    if !to_cache.is_empty() {
                        let mut cache = self.cache.write().unwrap();
                        for (k, p) in to_cache {
                            cache.entry(k).or_insert(p);
                        }
                    }
                    misses = still;
                }
            }
        }
        let casc_misses = misses.len();
        if !misses.is_empty() {
            self.warm(misses.iter().copied());
            let mut still_missing: Vec<&'a str> = Vec::new();
            {
                let cache = self.cache.read().unwrap();
                for &m in &misses {
                    let hit = if !m.contains('\\') {
                        cache.get(m).cloned()
                    } else {
                        let norm = m.replace('\\', "/");
                        cache.get(&norm).cloned()
                    };
                    match hit {
                        Some(p) => {
                            out.insert(m, p);
                        }
                        None => still_missing.push(m),
                    }
                }
            }
            for m in still_missing {
                let p = self.get(m)?;
                out.insert(m, p);
            }
        }
        Ok((out, (cache_hits, disk_hits, casc_misses)))
    }
    /// Distinct models decoded so far.
    pub fn len(&self) -> usize {
        self.cache.read().unwrap().len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Assembly row class; the region order key is (class, piece, row).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RowClass {
    Preset,
    Cluster,
    RoomGround,
}

/// One plane-carrying placement of a piece.
#[derive(Clone, Debug, PartialEq)]
pub struct PiecePlacement {
    pub class: RowClass,
    /// Index into the piece assembly's `placements` / `roomGround` array.
    pub row: usize,
    pub model: Arc<str>,
    /// World translation as composed by the 893 classifier.
    pub translation: [f32; 3],
    pub scale: [f32; 3],
    /// Shared immutable model planes.
    pub planes: Arc<[SourcePlane]>,
}

/// Reflective-plane placements of one generated piece (immutable, share as Arc).
#[derive(Clone, Debug, PartialEq)]
pub struct PiecePlanes {
    pub index: i64,
    /// Placements in piece assembly order (placements, then room ground).
    pub placed: Vec<PiecePlacement>,
    /// World x range covered by the plane rectangles (None: no planes).
    pub x_range: Option<[f32; 2]>,
}

impl PiecePlacement {
    /// The 893 collector entity for this placement.
    pub fn to_placed(&self, piece: i64) -> PlacedPlanes {
        let record = match self.class {
            RowClass::RoomGround => format!("piece[{piece}].roomGround[{}]", self.row),
            _ => format!("piece[{piece}].placements[{}]", self.row),
        };
        PlacedPlanes { record, model: self.model.to_string(), translation: self.translation, scale: self.scale, planes: self.planes.to_vec() }
    }
}

fn reduced(row: &Value, keys: &[&str]) -> Value {
    let mut m = Map::new();
    for k in keys {
        if let Some(v) = row.get(*k) {
            m.insert((*k).into(), v.clone());
        }
    }
    Value::Object(m)
}

/// loadperf Report 78: deduplicate `assembly.placements` by `Arc::as_ptr(&p.row)` before
/// `models.warm` and during `PiecePlanes::classify_piece` so 170k-placement Act III plans do
/// ~1.5k pointer-cached lookups instead of ~340k `String` allocations + `RwLock` acquires.
/// `D2R_PIECE_PLANES_FAST=0`: legacy per-placement lookup.
pub fn piece_planes_fast_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| piece_planes_fast_for(std::env::var("D2R_PIECE_PLANES_FAST").ok().as_deref()))
}

fn piece_planes_fast_for(v: Option<&str>) -> bool {
    !v.is_some_and(|s| s.trim() == "0")
}

/// loadperf Report 80: direct structured `PiecePlanes::classify_piece` path that composes
/// `chain_translation_only` once per unique `Arc<PlacementRow>` and reads `p.offset` /
/// `roomGround` directly, eliminating per-placement `p.to_value()` deep clones, `serde_json::to_vec`,
/// `PlaneCensus::classify` JSON re-parse, and unused `Sha256::digest` on plane-heavy maps (Act III).
/// `D2R_PIECE_PLANES_DIRECT=0`: legacy reduced-JSON + `PlaneCensus::classify` path.
pub const PIECE_PLANES_DIRECT_ENV: &str = "D2R_PIECE_PLANES_DIRECT";
pub fn piece_planes_direct_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| piece_planes_direct_for(std::env::var(PIECE_PLANES_DIRECT_ENV).ok().as_deref()))
}

fn piece_planes_direct_for(v: Option<&str>) -> bool {
    !v.is_some_and(|s| s.trim() == "0")
}

/// loadperf Report 83: 3-stage parallel `PiecePlanes::classify_piece` (sharded unique-row
/// discovery -> single-lock model resolution into L1-hot non-empty row table -> sharded placement
/// emission). Off: `D2R_PLANES_PAR=0` (Report 82 single-threaded direct path).
pub const PLANES_PAR_ENV: &str = "D2R_PLANES_PAR";
pub fn planes_par_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| planes_par_for(std::env::var(PLANES_PAR_ENV).ok().as_deref()))
}

fn planes_par_for(v: Option<&str>) -> bool {
    !v.is_some_and(|s| s.trim() == "0")
}

/// The one rotated-row rule shared by the legacy,
/// fast/direct and parallel-timed classify paths. A plane-carrying row whose transform chain is not
/// translation-only is kept when every plane stays horizontal in world space (`horizontal_world_planes`);
/// its planes are stored in world space (translation 0, scale 1). `None`: tilted, the caller withholds it.
fn rotated_placement(class: RowClass, row: usize, model: &Arc<str>, value: &Value, planes: &[SourcePlane]) -> Result<Option<PiecePlacement>> {
    Ok(rp::horizontal_world_planes(value, planes)?.map(|world| PiecePlacement {
        class,
        row,
        model: model.clone(),
        translation: [0., 0., 0.],
        scale: [1., 1., 1.],
        planes: Arc::from(world),
    }))
}

/// [`rotated_placement`] for the structured paths, which only build the reduced JSON row for these rare rows.
fn rotated_row(class: RowClass, row: usize, p: &super::assembled::Placement, planes: &[SourcePlane]) -> Result<Option<PiecePlacement>> {
    let value = reduced(&p.to_value(), &["resolvedModel", "transformChain", "offsetWorld"]);
    rotated_placement(class, row, &p.row.resolved_model, &value, planes)
}

/// Append the retained rotated rows after the census rows (legacy order) and widen the x range.
fn append_rotated(index: i64, placed: &mut Vec<PiecePlacement>, x_range: &mut Option<[f32; 2]>, rotated: Vec<PiecePlacement>) {
    for item in rotated {
        let p = item.to_placed(index);
        for s in item.planes.iter() {
            let (lo, hi) = rp::corners(&p, s);
            let r = x_range.get_or_insert([lo[0], hi[0]]);
            r[0] = r[0].min(lo[0]);
            r[1] = r[1].max(hi[0]);
        }
        placed.push(item);
    }
}

impl PiecePlanes {
    /// Planes of piece `index` from a JSON assembly manifest: [`Self::from_piece`] of
    /// its consumer view.
    pub fn from_assembly(index: i64, assembly: &Value, models: &PlaneModels) -> Result<Self> {
        assembly.get("placements").and_then(Value::as_array).ok_or(Error::Assembly("placements"))?;
        assembly.get("roomGround").and_then(Value::as_array).ok_or(Error::Assembly("roomGround"))?;
        Self::from_piece(index, &AssembledPiece::from_json(assembly).map_err(|_| Error::Assembly("resolvedModel"))?, models)
    }

    /// Planes of piece `index` from its assembly (region coordinates).
    pub fn from_piece(index: i64, assembly: &AssembledPiece, models: &PlaneModels) -> Result<Self> {
        Self::classify_piece(index, assembly, models, false, false).map(|(piece, _)| piece)
    }

    /// Retain the supported planes of an Act IV plan and report rows whose transforms the
    /// collector does not support. Structural assembly and asset errors still refuse the piece.
    pub fn from_act_iv_plan(index: i64, assembly: &AssembledPiece, models: &PlaneModels) -> Result<(Self, Vec<String>)> {
        Self::classify_piece(index, assembly, models, true, false)
    }

    /// Retain translation-only AND horizontal
    /// rotated/scaled reflective planes (water, ice caves, Kurast/Durance blood moats, Oasis/Harem pools)
    /// across all Acts I–V hybrid plans, withholding only truly tilted or unsupported placements. The same
    /// rule runs in the legacy, fast/direct and parallel-timed paths. Off: `D2R_ROTATED_PLANES=0`.
    pub fn from_hybrid_plan(index: i64, assembly: &AssembledPiece, models: &PlaneModels) -> Result<(Self, Vec<String>)> {
        Self::classify_piece(index, assembly, models, true, rp::rotated_planes_on())
    }

    /// loadperf Report 84: classify a piece and return stage-level timing + cache hit stats
    /// (for `PieceScene` diagnostics). `allow_horizontal_rotated`: drharro Batch 27 (see
    /// [`Self::from_hybrid_plan`]); it only acts where `withhold_unsupported` is set.
    pub fn classify_piece_timed(
        index: i64,
        assembly: &AssembledPiece,
        models: &PlaneModels,
        withhold_unsupported: bool,
        allow_horizontal_rotated: bool,
    ) -> Result<(Self, Vec<String>, Option<PlaneStageTiming>)> {
        let fast = piece_planes_fast_on();
        let direct = piece_planes_direct_on();
        if direct && planes_par_on() {
            let (p, w, t) = Self::classify_piece_par_timed(index, assembly, models, withhold_unsupported, allow_horizontal_rotated)?;
            return Ok((p, w, Some(t)));
        }
        let (p, w) = Self::classify_piece_with_rot(index, assembly, models, withhold_unsupported, allow_horizontal_rotated, fast, direct)?;
        Ok((p, w, None))
    }

    fn classify_piece(
        index: i64,
        assembly: &AssembledPiece,
        models: &PlaneModels,
        withhold_unsupported: bool,
        allow_horizontal_rotated: bool,
    ) -> Result<(Self, Vec<String>)> {
        Self::classify_piece_timed(index, assembly, models, withhold_unsupported, allow_horizontal_rotated).map(|(p, w, _)| (p, w))
    }

    #[cfg(test)]
    fn classify_piece_par(
        index: i64,
        assembly: &AssembledPiece,
        models: &PlaneModels,
        withhold_unsupported: bool,
    ) -> Result<(Self, Vec<String>)> {
        Self::classify_piece_par_timed(index, assembly, models, withhold_unsupported, false).map(|(p, w, _)| (p, w))
    }

    #[cfg(test)]
    fn classify_piece_with(
        index: i64,
        assembly: &AssembledPiece,
        models: &PlaneModels,
        withhold_unsupported: bool,
        fast: bool,
        direct: bool,
    ) -> Result<(Self, Vec<String>)> {
        Self::classify_piece_with_rot(index, assembly, models, withhold_unsupported, false, fast, direct)
    }

    fn classify_piece_par_timed(
        index: i64,
        assembly: &AssembledPiece,
        models: &PlaneModels,
        withhold_unsupported: bool,
        allow_horizontal_rotated: bool,
    ) -> Result<(Self, Vec<String>, PlaneStageTiming)> {
        use std::time::Instant;
        let mut timing = PlaneStageTiming::default();
        let placements = &assembly.placements;
        let ground = &assembly.room_ground;

        // Stage 1: collect ONLY distinct model path strings (~300–1,635 strings, NOT 126k ModelRow
        // pointers!) using fast 8-byte-chunked PtrHashSet + contiguous pointer skip. Zero
        // 8-thread spawn storm against concurrent env/vfx/from_pieces/preparation workers.
        let t1 = Instant::now();
        let mut seen_models: super::assembled::PtrHashSet<&str> =
            std::collections::HashSet::with_capacity_and_hasher(2048, Default::default());
        let mut distinct_models: Vec<&str> = Vec::with_capacity(2048);
        let mut last_rptr = 0usize;
        let mut last_mptr = 0usize;
        for p in placements {
            let rptr = Arc::as_ptr(&p.row) as usize;
            if rptr == last_rptr {
                continue;
            }
            last_rptr = rptr;
            let m = &p.row.resolved_model[..];
            let mptr = m.as_ptr() as usize;
            if mptr == last_mptr {
                continue;
            }
            last_mptr = mptr;
            if seen_models.insert(m) {
                distinct_models.push(m);
            }
        }
        for g in ground {
            if let Some(m) = g.get("model").and_then(Value::as_str) {
                if seen_models.insert(m) {
                    distinct_models.push(m);
                }
            }
        }
        timing.s1_ms = t1.elapsed().as_secs_f64() * 1e3;
        timing.unique_rows = placements.len();
        timing.distinct_models = distinct_models.len();

        // Stage 2: resolve distinct model strings under one read lock (+ single-lock disk batch),
        // then index ONLY the ~5–15 plane-carrying models into an L1-hot map + length bitmask.
        let t2 = Instant::now();
        let (resolved_models, (ch, dh, cm)) = match models.resolve_many_stats(&distinct_models) {
            Ok(m) => m,
            // Preserve exact first-row error order on any missing/invalid model file.
            Err(_) => {
                let (p, w) = Self::classify_piece_with_rot(index, assembly, models, withhold_unsupported, allow_horizontal_rotated, true, true)?;
                return Ok((p, w, timing));
            }
        };
        timing.cache_hits = ch;
        timing.disk_hits = dh;
        timing.casc_misses = cm;

        let mut non_empty_models: super::assembled::PtrHashMap<&str, (Arc<str>, Arc<[SourcePlane]>)> = Default::default();
        let mut len_mask = 0u64;
        let mut min_len = usize::MAX;
        let mut max_len = 0usize;
        for (&m, planes) in &resolved_models {
            if !planes.is_empty() {
                let norm: Arc<str> = if m.contains('\\') {
                    Arc::from(m.replace('\\', "/"))
                } else {
                    Arc::from(m)
                };
                let ml = m.len();
                len_mask |= 1u64 << (ml & 63);
                min_len = min_len.min(ml);
                max_len = max_len.max(ml);
                non_empty_models.insert(m, (norm, planes.clone()));
            }
        }
        timing.s2_ms = t2.elapsed().as_secs_f64() * 1e3;

        // Stage 3: tight single-pass placement scan with length-bitmask prefilter against the tiny
        // L1-hot non_empty_models map (skips 99.8% of placements in ~2 cycles; caches chain parse
        // per plane-carrying ModelRow pointer). Zero thread spawns.
        let t3 = Instant::now();
        let mut placed: Vec<PiecePlacement> = Vec::new();
        let mut withheld: Vec<String> = Vec::new();
        let mut x_range: Option<[f32; 2]> = None;
        let mut rotated_placed: Vec<PiecePlacement> = Vec::new();

        if !non_empty_models.is_empty() {
            let mut chain_cache: super::assembled::PtrHashMap<usize, ([f64; 3], bool)> = Default::default();
            for (i, p) in placements.iter().enumerate() {
                let m = &p.row.resolved_model[..];
                let ml = m.len();
                if ml < min_len || ml > max_len || (len_mask & (1u64 << (ml & 63))) == 0 {
                    continue;
                }
                let Some((norm_model, planes)) = non_empty_models.get(m) else {
                    continue;
                };
                let class = match p.placement.kind {
                    PlacementKind::Preset => RowClass::Preset,
                    PlacementKind::Cluster => RowClass::Cluster,
                    PlacementKind::Other if withhold_unsupported => {
                        withheld.push(format!("piece[{index}].placements[{i}] {}: placement kind not preset or cluster", p.row.resolved_model));
                        continue;
                    }
                    PlacementKind::Other => return Err(Error::Assembly("placement kind")),
                };
                let rptr = Arc::as_ptr(&p.row) as usize;
                let (t_chain, is_trans_only) = match chain_cache.get(&rptr) {
                    Some(&c) => c,
                    None => {
                        let c = rp::chain_translation_only(&p.row.chain)?;
                        chain_cache.insert(rptr, c);
                        c
                    }
                };
                let off = match &p.offset {
                    super::assembled::Offset::Int(o) => [o[0] as f64, o[1] as f64, o[2] as f64],
                    super::assembled::Offset::Json(v) => {
                        let a = v.as_array().ok_or(Error::Assembly("offsetWorld"))?;
                        let mut o = [0f64; 3];
                        for j in 0..3 {
                            o[j] = a.get(j).and_then(Value::as_f64).ok_or(Error::Assembly("offsetWorld component"))?;
                        }
                        o
                    }
                };
                if !is_trans_only {
                    if withhold_unsupported {
                        if allow_horizontal_rotated
                            && let Some(r) = rotated_row(class, i, p, planes)?
                        {
                            rotated_placed.push(r);
                            continue;
                        }
                        withheld.push(format!(
                            "piece[{index}].placements[{i}] {}: {}",
                            p.row.resolved_model,
                            Error::UnsupportedPlacementTransform
                        ));
                        continue;
                    }
                    return Err(Error::UnsupportedPlacementTransform);
                }
                let translation = [
                    (t_chain[0] + off[0]) as f32,
                    (t_chain[1] + off[1]) as f32,
                    (t_chain[2] + off[2]) as f32,
                ];
                let scale = [1.0f32; 3];
                for s in planes.iter() {
                    let hx = s.size[0] * 0.5;
                    let lo0 = (s.position[0] - hx) * scale[0] + translation[0];
                    let hi0 = (s.position[0] + hx) * scale[0] + translation[0];
                    let r = x_range.get_or_insert([lo0, hi0]);
                    r[0] = r[0].min(lo0);
                    r[1] = r[1].max(hi0);
                }
                placed.push(PiecePlacement {
                    class,
                    row: i,
                    model: norm_model.clone(),
                    translation,
                    scale,
                    planes: planes.clone(),
                });
            }
        }

        timing.s3_ms = t3.elapsed().as_secs_f64() * 1e3;

        // Stage 4: roomGround using already-resolved models (zero RwLock acquires).
        let t4 = Instant::now();
        for (i, g) in ground.iter().enumerate() {
            let model_raw = g.get("model").and_then(Value::as_str).ok_or(Error::Assembly("roomGround model"))?;
            let planes = match resolved_models.get(model_raw) {
                Some(p) if !p.is_empty() => p.clone(),
                Some(_) => continue,
                None => {
                    let p = models.get(model_raw)?;
                    if p.is_empty() {
                        continue;
                    }
                    p
                }
            };
            let model: Arc<str> = if model_raw.contains('\\') {
                Arc::from(model_raw.replace('\\', "/"))
            } else {
                Arc::from(model_raw)
            };
            let v3 = |k: &str| -> Result<[f32; 3]> {
                let a = g.get(k).and_then(Value::as_array).ok_or(Error::Assembly("roomGround offsetWorld/scale"))?;
                let mut o = [0f32; 3];
                for j in 0..3 {
                    o[j] = a.get(j).and_then(Value::as_f64).ok_or(Error::Assembly("roomGround component"))? as f32;
                }
                Ok(o)
            };
            let translation = v3("offsetWorld")?;
            let scale = v3("scale")?;
            for s in planes.iter() {
                let hx = s.size[0] * 0.5;
                let lo0 = (s.position[0] - hx) * scale[0] + translation[0];
                let hi0 = (s.position[0] + hx) * scale[0] + translation[0];
                let r = x_range.get_or_insert([lo0, hi0]);
                r[0] = r[0].min(lo0);
                r[1] = r[1].max(hi0);
            }
            placed.push(PiecePlacement { class: RowClass::RoomGround, row: i, model, translation, scale, planes });
        }
        append_rotated(index, &mut placed, &mut x_range, rotated_placed);
        timing.s4_ms = t4.elapsed().as_secs_f64() * 1e3;
        Ok((Self { index, placed, x_range }, withheld, timing))
    }

    fn classify_piece_with_rot(
        index: i64,
        assembly: &AssembledPiece,
        models: &PlaneModels,
        withhold_unsupported: bool,
        allow_horizontal_rotated: bool,
        fast: bool,
        direct: bool,
    ) -> Result<(Self, Vec<String>)> {
        let ground = &assembly.room_ground;
        let use_ptr_hash = super::assembled::entity_flags_fast_on();
        if fast || direct {
            let mut seen_rows: super::assembled::PtrHashSet<usize> = Default::default();
            let mut last_ptr = 0usize;
            models.warm(
                assembly
                    .placements
                    .iter()
                    .filter(|p| {
                        let ptr = Arc::as_ptr(&p.row) as usize;
                        if use_ptr_hash && ptr == last_ptr {
                            return false;
                        }
                        last_ptr = ptr;
                        seen_rows.insert(ptr)
                    })
                    .map(|p| &p.row.resolved_model[..])
                    .chain(ground.iter().filter_map(|g| g.get("model").and_then(Value::as_str))),
            );
        } else {
            models.warm(assembly.placements.iter().map(|p| &p.row.resolved_model[..]).chain(ground.iter().filter_map(|g| g.get("model").and_then(Value::as_str))));
        }
        if direct {
            struct DirectRow {
                model: Arc<str>,
                planes: Arc<[SourcePlane]>,
                chain: Option<([f64; 3], bool)>,
            }
            let mut placed: Vec<PiecePlacement> = Vec::new();
            let mut withheld: Vec<String> = Vec::new();
            let mut x_range: Option<[f32; 2]> = None;
            let mut row_cache: super::assembled::PtrHashMap<usize, DirectRow> = Default::default();
            let mut rotated_placed: Vec<PiecePlacement> = Vec::new();
            let mut last_empty_ptr = 0usize;
            for (i, p) in assembly.placements.iter().enumerate() {
                let rptr = Arc::as_ptr(&p.row) as usize;
                if use_ptr_hash && rptr == last_empty_ptr {
                    continue;
                }
                let entry = match row_cache.entry(rptr) {
                    std::collections::hash_map::Entry::Occupied(o) => o.into_mut(),
                    std::collections::hash_map::Entry::Vacant(v) => {
                        let planes = models.get(&p.row.resolved_model)?;
                        let model: Arc<str> = if planes.is_empty() {
                            Arc::from("")
                        } else if p.row.resolved_model.contains('\\') {
                            Arc::from(p.row.resolved_model.replace('\\', "/"))
                        } else {
                            p.row.resolved_model.clone()
                        };
                        v.insert(DirectRow { model, planes, chain: None })
                    }
                };
                if entry.planes.is_empty() {
                    last_empty_ptr = rptr;
                    continue;
                }
                let class = match p.placement.kind {
                    PlacementKind::Preset => RowClass::Preset,
                    PlacementKind::Cluster => RowClass::Cluster,
                    PlacementKind::Other if withhold_unsupported => {
                        withheld.push(format!("piece[{index}].placements[{i}] {}: placement kind not preset or cluster", p.row.resolved_model));
                        continue;
                    }
                    PlacementKind::Other => return Err(Error::Assembly("placement kind")),
                };
                let (t_chain, is_trans_only) = match entry.chain {
                    Some(c) => c,
                    None => {
                        let c = rp::chain_translation_only(&p.row.chain)?;
                        entry.chain = Some(c);
                        c
                    }
                };
                let off = match &p.offset {
                    super::assembled::Offset::Int(o) => [o[0] as f64, o[1] as f64, o[2] as f64],
                    super::assembled::Offset::Json(v) => {
                        let a = v.as_array().ok_or(Error::Assembly("offsetWorld"))?;
                        let mut o = [0f64; 3];
                        for j in 0..3 {
                            o[j] = a.get(j).and_then(Value::as_f64).ok_or(Error::Assembly("offsetWorld component"))?;
                        }
                        o
                    }
                };
                if !is_trans_only {
                    if withhold_unsupported {
                        if allow_horizontal_rotated
                            && let Some(r) = rotated_row(class, i, p, &entry.planes)?
                        {
                            rotated_placed.push(r);
                            continue;
                        }
                        withheld.push(format!(
                            "piece[{index}].placements[{i}] {}: {}",
                            p.row.resolved_model,
                            Error::UnsupportedPlacementTransform
                        ));
                        continue;
                    }
                    return Err(Error::UnsupportedPlacementTransform);
                }
                let translation = [
                    (t_chain[0] + off[0]) as f32,
                    (t_chain[1] + off[1]) as f32,
                    (t_chain[2] + off[2]) as f32,
                ];
                let scale = [1.0f32; 3];
                for s in entry.planes.iter() {
                    let hx = s.size[0] * 0.5;
                    let lo0 = (s.position[0] - hx) * scale[0] + translation[0];
                    let hi0 = (s.position[0] + hx) * scale[0] + translation[0];
                    let r = x_range.get_or_insert([lo0, hi0]);
                    r[0] = r[0].min(lo0);
                    r[1] = r[1].max(hi0);
                }
                placed.push(PiecePlacement {
                    class,
                    row: i,
                    model: entry.model.clone(),
                    translation,
                    scale,
                    planes: entry.planes.clone(),
                });
            }
            let mut ground_cache: HashMap<&str, (Arc<str>, Arc<[SourcePlane]>)> = HashMap::new();
            for (i, g) in ground.iter().enumerate() {
                let model_raw = g.get("model").and_then(Value::as_str).ok_or(Error::Assembly("roomGround model"))?;
                let (model, planes) = if use_ptr_hash {
                    if let Some(hit) = ground_cache.get(model_raw) {
                        if hit.1.is_empty() {
                            continue;
                        }
                        (hit.0.clone(), hit.1.clone())
                    } else {
                        let loaded = models.get(model_raw)?;
                        let norm: Arc<str> = if loaded.is_empty() {
                            Arc::from("")
                        } else if model_raw.contains('\\') {
                            Arc::from(model_raw.replace('\\', "/"))
                        } else {
                            Arc::from(model_raw)
                        };
                        ground_cache.insert(model_raw, (norm.clone(), loaded.clone()));
                        if loaded.is_empty() {
                            continue;
                        }
                        (norm, loaded)
                    }
                } else {
                    let loaded = models.get(model_raw)?;
                    if loaded.is_empty() {
                        continue;
                    }
                    let norm: Arc<str> = if model_raw.contains('\\') {
                        Arc::from(model_raw.replace('\\', "/"))
                    } else {
                        Arc::from(model_raw)
                    };
                    (norm, loaded)
                };
                let v3 = |k: &str| -> Result<[f32; 3]> {
                    let a = g.get(k).and_then(Value::as_array).ok_or(Error::Assembly("roomGround offsetWorld/scale"))?;
                    let mut o = [0f32; 3];
                    for j in 0..3 {
                        o[j] = a.get(j).and_then(Value::as_f64).ok_or(Error::Assembly("roomGround component"))? as f32;
                    }
                    Ok(o)
                };
                let translation = v3("offsetWorld")?;
                let scale = v3("scale")?;
                for s in planes.iter() {
                    let hx = s.size[0] * 0.5;
                    let lo0 = (s.position[0] - hx) * scale[0] + translation[0];
                    let hi0 = (s.position[0] + hx) * scale[0] + translation[0];
                    let r = x_range.get_or_insert([lo0, hi0]);
                    r[0] = r[0].min(lo0);
                    r[1] = r[1].max(hi0);
                }
                placed.push(PiecePlacement { class: RowClass::RoomGround, row: i, model, translation, scale, planes });
            }
            append_rotated(index, &mut placed, &mut x_range, rotated_placed);
            return Ok((Self { index, placed, x_range }, withheld));
        }
        // Reduce to plane-carrying rows; keep (class, row, planes) per reduced row.
        let mut keep: Vec<(RowClass, usize, Arc<[SourcePlane]>)> = vec![];
        let mut rows = vec![];
        let mut rotated_placed: Vec<PiecePlacement> = vec![];
        let mut withheld = vec![];
        let mut row_planes: std::collections::HashMap<usize, Arc<[SourcePlane]>> = std::collections::HashMap::new();
        for (i, p) in assembly.placements.iter().enumerate() {
            let planes = if fast {
                let rptr = Arc::as_ptr(&p.row) as usize;
                if let Some(cached) = row_planes.get(&rptr) {
                    if cached.is_empty() {
                        continue;
                    }
                    cached.clone()
                } else {
                    let loaded = models.get(&p.row.resolved_model)?;
                    row_planes.insert(rptr, loaded.clone());
                    if loaded.is_empty() {
                        continue;
                    }
                    loaded
                }
            } else {
                let loaded = models.get(&p.row.resolved_model)?;
                if loaded.is_empty() {
                    continue;
                }
                loaded
            };
            let class = match p.placement.kind {
                PlacementKind::Preset => RowClass::Preset,
                PlacementKind::Cluster => RowClass::Cluster,
                // An Act IV plan row of another placement kind is
                // withheld and reported like an unsupported transform; one row no longer fails the whole piece (its
                // floor physics and environment with it). Elsewhere it still refuses the piece.
                PlacementKind::Other if withhold_unsupported => {
                    withheld.push(format!("piece[{index}].placements[{i}] {}: placement kind not preset or cluster", p.row.resolved_model));
                    continue;
                }
                PlacementKind::Other => return Err(Error::Assembly("placement kind")),
            };
            let row = reduced(&p.to_value(), &["resolvedModel", "transformChain", "offsetWorld"]);
            if withhold_unsupported {
                match rp::translation_only(&row) {
                    Ok(_) => {}
                    Err(error @ Error::UnsupportedPlacementTransform) => {
                        if allow_horizontal_rotated
                            && let Some(r) = rotated_placement(class, i, &p.row.resolved_model, &row, &planes)?
                        {
                            rotated_placed.push(r);
                            continue;
                        }
                        withheld.push(format!("piece[{index}].placements[{i}] {}: {error}", p.row.resolved_model));
                        continue;
                    }
                    Err(error) => return Err(error),
                }
            }
            keep.push((class, i, planes));
            rows.push(row);
        }
        let mut grows = vec![];
        for (i, g) in ground.iter().enumerate() {
            let model = g.get("model").and_then(Value::as_str).ok_or(Error::Assembly("roomGround model"))?;
            let planes = models.get(model)?;
            if planes.is_empty() {
                continue;
            }
            keep.push((RowClass::RoomGround, i, planes));
            grows.push(reduced(g, &["model", "offsetWorld", "scale"]));
        }
        let bytes = serde_json::to_vec(&json!({"placements": rows, "roomGround": grows})).map_err(|_| Error::Assembly("reduced assembly JSON"))?;
        // The 893 classifier composes the transforms (identical code path to the region census).
        let census = PlaneCensus::classify(&bytes, |m| Ok(models.get(m)?.to_vec()))?;
        if census.placed.len() != keep.len() {
            return Err(Error::Assembly("reduced classification count"));
        }
        let mut x_range: Option<[f32; 2]> = None;
        let mut placed: Vec<PiecePlacement> = census
            .placed
            .into_iter()
            .zip(keep)
            .map(|(c, (class, row, planes))| {
                for s in c.planes.iter() {
                    let (lo, hi) = rp::corners(&c, s);
                    let r = x_range.get_or_insert([lo[0], hi[0]]);
                    r[0] = r[0].min(lo[0]);
                    r[1] = r[1].max(hi[0]);
                }
                PiecePlacement { class, row, model: c.model.into(), translation: c.translation, scale: c.scale, planes }
            })
            .collect();
        append_rotated(index, &mut placed, &mut x_range, rotated_placed);
        Ok((Self { index, placed, x_range }, withheld))
    }

    /// Planes of a produced piece record (requires its assembly).
    pub fn from_record(rec: &PieceRecord, models: &PlaneModels) -> Result<Self> {
        let a = rec.assembly.as_ref().ok_or(Error::Assembly("piece record has no assembly"))?;
        Self::from_piece(rec.index, a, models)
    }

    /// AUTHORED neighbour-set guard: planes must stay within the strip of the
    /// piece and its direct neighbours (overhang below one piece), otherwise
    /// `p-1..=p+1` could miss a plane.
    ///
    /// In placement-plan mode (`world::plan_tiles`) the whole plan is piece 0 of any size and its neighbours
    /// are empty (`piece_vfx::window_pieces` = [-1, 0, 1]), so no plane can sit in a piece the window does not read: the
    /// strip guard is a corridor rule and does not apply to piece 0 there. (It refused a three-level plan whose planes
    /// reach x 2398.6, and the refused piece 0 blocked every window effect of the plan: torches, fires, map VFX.)
    pub fn check_reach(&self) -> Result<()> {
        if self.index == 0 && super::world::plan_tiles().is_some() {
            return Ok(());
        }
        if let Some([lo, hi]) = self.x_range {
            let (a, b) = ((self.index - 1) * PIECE_HD, (self.index + 2) * PIECE_HD);
            if !(lo > a as f32 && hi < b as f32) {
                return Err(Error::Unresolved(format!("piece {} reflective planes reach [{lo}, {hi}] beyond the neighbour strip", self.index)));
            }
        }
        Ok(())
    }

    pub fn check_hybrid_reach(&self) -> Result<()> {
        let [x, z] = super::hybrid::Cell::from_engine_index(self.index).0;
        let bounds = [(x - 1) * PIECE_HD, (z - 1) * PIECE_HD, (x + 2) * PIECE_HD, (z + 2) * PIECE_HD].map(|a| a as f32);
        for placement in &self.placed {
            let placed = placement.to_placed(self.index);
            for plane in &placed.planes {
                let (lo, hi) = rp::corners(&placed, plane);
                if lo[0] <= bounds[0] || lo[2] <= bounds[1] || hi[0] >= bounds[2] || hi[2] >= bounds[3] {
                    return Err(Error::Unresolved(format!("piece {} reflective planes reach outside its source neighbourhood", self.index)));
                }
            }
        }
        Ok(())
    }
}

/// All placements of `pieces` as 893 collector entities in region order
/// (class, piece index, row). Input order and duplicates of the same index are
/// not significant beyond the first occurrence.
pub fn world_placed<'a>(pieces: impl IntoIterator<Item = &'a PiecePlanes>) -> Vec<PlacedPlanes> {
    let mut all: Vec<(RowClass, i64, usize, &PiecePlacement)> = vec![];
    let mut seen = std::collections::HashSet::new();
    for p in pieces {
        if seen.insert(p.index) {
            all.extend(p.placed.iter().map(|e| (e.class, p.index, e.row, e)));
        }
    }
    all.sort_by_key(|(c, i, r, _)| (*c, *i, *r));
    all.into_iter().map(|(_, i, _, e)| e.to_placed(i)).collect()
}

/// AUTHORED: HD rectangle `[x0, z0, x1, z1]` of window key `X-Z` (tiles).
pub fn window_bounds(x_tiles: i64, z_tiles: i64) -> [f32; 4] {
    let w = WINDOW_TILES * TILE_HD;
    [(x_tiles * TILE_HD) as f32, (z_tiles * TILE_HD) as f32, (x_tiles * TILE_HD + w) as f32, (z_tiles * TILE_HD + w) as f32]
}

/// Pieces the caller supplies for window `X-Z` in the unbounded world.
pub fn needed_pieces(x_tiles: i64, z_tiles: i64) -> Result<std::ops::RangeInclusive<i64>> {
    match window_piece(x_tiles, z_tiles) {
        Corridor::Inside(p) => Ok(p - 1..=p + 1),
        Corridor::Outside => Err(Error::Unresolved(format!("window {x_tiles}-{z_tiles} outside the generated corridor"))),
    }
}

/// The 893 `in_bounds` test (inclusive rectangle overlap of any source plane).
fn intersects(e: &PlacedPlanes, b: [f32; 4]) -> bool {
    e.planes.iter().any(|s| {
        let (lo, hi) = rp::corners(e, s);
        hi[0] >= b[0] && lo[0] <= b[2] && hi[2] >= b[1] && lo[2] <= b[3]
    })
}

/// Collector entities of window `X-Z` over the supplied pieces, region order.
pub fn window_placed<'a>(pieces: impl IntoIterator<Item = &'a PiecePlanes>, x_tiles: i64, z_tiles: i64) -> Result<Vec<PlacedPlanes>> {
    needed_pieces(x_tiles, z_tiles)?;
    window_placed_with(pieces, x_tiles, z_tiles, PiecePlanes::check_reach)
}

/// Collector entities from the committed sparse 2D piece neighbourhood.
pub fn window_placed_hybrid<'a>(pieces: impl IntoIterator<Item = &'a PiecePlanes>, x_tiles: i64, z_tiles: i64) -> Result<Vec<PlacedPlanes>> {
    window_placed_with(pieces, x_tiles, z_tiles, PiecePlanes::check_hybrid_reach)
}

fn window_placed_with<'a>(pieces: impl IntoIterator<Item = &'a PiecePlanes>, x_tiles: i64, z_tiles: i64, check: fn(&PiecePlanes) -> Result<()>) -> Result<Vec<PlacedPlanes>> {
    let b = window_bounds(x_tiles, z_tiles);
    let pieces: Vec<&PiecePlanes> = pieces.into_iter().collect();
    for p in &pieces {
        check(p)?;
    }
    let reach = |p: &&PiecePlanes| p.x_range.is_some_and(|[lo, hi]| hi >= b[0] && lo <= b[2]);
    Ok(world_placed(pieces.into_iter().filter(reach)).into_iter().filter(|e| intersects(e, b)).collect())
}

/// Original collector over the window's placements, all offered as visible
/// (visibility helper unresolved; frame hosts pass their own decision to
/// [`rp::collect`] over [`world_placed`] instead).
pub fn collect_window<'a>(pieces: impl IntoIterator<Item = &'a PiecePlanes>, x_tiles: i64, z_tiles: i64) -> Result<Collected> {
    rp::collect(window_placed(pieces, x_tiles, z_tiles)?.iter(), |_| true)
}

#[cfg(test)]
mod plane_disk_memo_tests {
    use super::*;

    #[test]
    fn plane_disk_memo_gate() {
        assert!(plane_disk_memo_for(None));
        assert!(plane_disk_memo_for(Some("1")));
        assert!(!plane_disk_memo_for(Some("0")));
        assert!(!plane_disk_memo_for(Some(" 0 ")));
        assert!(piece_planes_fast_for(None));
        assert!(piece_planes_fast_for(Some("1")));
        assert!(!piece_planes_fast_for(Some("0")));
        assert!(!piece_planes_fast_for(Some(" 0 ")));
        assert!(piece_planes_direct_for(None));
        assert!(piece_planes_direct_for(Some("1")));
        assert!(!piece_planes_direct_for(Some("0")));
        assert!(!piece_planes_direct_for(Some(" 0 ")));
    }

    #[test]
    fn piece_planes_direct_matches_legacy() {
        let p_water = SourcePlane { position: [1.5, 0.25, -2.0], normal: [0.0, 1.0, 0.0], size: [10.0, 0.0, 12.0] };
        let p_ground = SourcePlane { position: [0.0, -1.0, 0.5], normal: [0.0, 1.0, 0.0], size: [8.0, 0.0, 8.0] };
        let models = PlaneModels::new(move |m| {
            Ok(match m {
                "a/water.model" => vec![p_water],
                "a/ground.model" => vec![p_ground],
                _ => vec![],
            })
        });
        let identity_link = |x: f64, y: f64, z: f64| {
            json!({
                "source": "s",
                "transform": {
                    "position": {"x": x, "y": y, "z": z},
                    "orientation": {"x": 0.0, "y": 0.0, "z": 0.0, "w": 1.0},
                    "scale": {"x": 1.0, "y": 1.0, "z": 1.0}
                }
            })
        };
        let rotated_link = json!({
            "source": "s",
            "transform": {
                "position": {"x": 5.0, "y": 0.0, "z": 1.0},
                "orientation": {"x": 0.0, "y": 0.707, "z": 0.0, "w": 0.707},
                "scale": {"x": 1.0, "y": 1.0, "z": 1.0}
            }
        });
        let doc = json!({
            "placements": [
                {
                    "resolvedModel": "a\\water.model",
                    "placement": {"kind": "preset"},
                    "transformChain": [identity_link(10.0, 2.0, 3.0), identity_link(-1.5, 0.5, 4.0)],
                    "offsetWorld": [100, 0, 200]
                },
                {
                    "resolvedModel": "a/empty.model",
                    "placement": {"kind": "preset"},
                    "transformChain": [rotated_link],
                    "offsetWorld": [0, 0, 0]
                },
                {
                    "resolvedModel": "a/water.model",
                    "placement": {"kind": "cluster"},
                    "transformChain": [rotated_link],
                    "offsetWorld": [12.5, 0.0, -3.25]
                },
                {
                    "resolvedModel": "a/water.model",
                    "placement": {"kind": "other"},
                    "transformChain": [identity_link(1.0, 0.0, 0.0)],
                    "offsetWorld": [0, 0, 0]
                }
            ],
            "roomGround": [
                {"model": "a\\ground.model", "offsetWorld": [40.0, -2.0, 80.0], "scale": [2.0, 1.0, 3.0]},
                {"model": "a/empty.model", "offsetWorld": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]}
            ]
        });
        let assembled = AssembledPiece::from_json(&doc).unwrap();
        // Withhold mode (Act III / IV / V plan): rotated and other rows withheld identically.
        let legacy_w = PiecePlanes::classify_piece_with(0, &assembled, &models, true, true, false).unwrap();
        let direct_w = PiecePlanes::classify_piece_with(0, &assembled, &models, true, true, true).unwrap();
        assert_eq!(direct_w, legacy_w);
        assert_eq!(direct_w.0.placed.len(), 2);
        assert_eq!(direct_w.1.len(), 2);
        // Strict mode: both refuse identically.
        assert!(PiecePlanes::classify_piece_with(0, &assembled, &models, false, true, false).is_err());
        assert!(PiecePlanes::classify_piece_with(0, &assembled, &models, false, true, true).is_err());
    }

    #[test]
    fn plane_disk_memo_roundtrip_and_truncation_safe() {
        let dir = std::env::temp_dir().join(format!("plane-disk-memo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("planes1204-v1.bin");
        let k_empty = [0x11u8; 16];
        let k_two = [0x22u8; 16];
        let k_after = [0x33u8; 16];
        let p1 = SourcePlane { position: [1.25, -0.5, 42.75], normal: [0.0, 1.0, 0.0], size: [12.0, 0.0, 8.5] };
        let p2 = SourcePlane { position: [-99.0, 0.125, 3.0], normal: [0.0, 1.0, -0.0], size: [4.25, 0.0, 6.75] };
        {
            let memo = PlaneDiskMemo::open_at(&path);
            assert!(memo.get(&k_empty).is_none());
            memo.note(k_empty, &Arc::from(Vec::new()));
            memo.note(k_two, &Arc::from(vec![p1, p2]));
            assert_eq!(memo.get(&k_empty).unwrap().len(), 0);
            assert_eq!(&*memo.get(&k_two).unwrap(), &[p1, p2]);
        }
        // Append a torn trailing record -> cleanly ignored and truncated so subsequent notes persist.
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
            f.write_all(&[0x44u8; 16]).unwrap();
            f.write_all(&2u16.to_le_bytes()).unwrap();
            f.write_all(&[0x99u8; 17]).unwrap();
        }
        {
            let memo = PlaneDiskMemo::open_at(&path);
            assert_eq!(memo.get(&k_empty).unwrap().len(), 0);
            let got = memo.get(&k_two).unwrap();
            assert_eq!(got.len(), 2);
            assert_eq!(got[0], p1);
            assert_eq!(got[1], p2);
            assert_eq!(got[1].normal[2].to_bits(), p2.normal[2].to_bits());
            assert!(memo.get(&[0x44u8; 16]).is_none());
            memo.note(k_after, &Arc::from(vec![p1]));
        }
        let memo3 = PlaneDiskMemo::open_at(&path);
        assert_eq!(&*memo3.get(&k_after).unwrap(), &[p1]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn piece_planes_par_matches_serial_exact() {
        assert!(planes_par_for(None));
        assert!(planes_par_for(Some("1")));
        assert!(!planes_par_for(Some("0")));

        let plane_a = SourcePlane { position: [1.0, 0.0, 2.0], normal: [0.0, 1.0, 0.0], size: [6.0, 0.0, 4.0] };
        let plane_b = SourcePlane { position: [-3.0, 0.5, 4.0], normal: [0.0, 1.0, 0.0], size: [10.0, 0.0, 8.0] };
        let models = PlaneModels::new(move |m| match m {
            "a/water.model" => Ok(vec![plane_a]),
            "a/ground.model" => Ok(vec![plane_b]),
            _ => Ok(vec![]),
        });
        let identity_link = |tx: f64, ty: f64, tz: f64| {
            json!({
                "source": "s",
                "transform": {
                    "position": {"x": tx, "y": ty, "z": tz},
                    "orientation": {"x": 0.0, "y": 0.0, "z": 0.0, "w": 1.0},
                    "scale": {"x": 1.0, "y": 1.0, "z": 1.0}
                }
            })
        };
        let rotated_link = json!({
            "source": "s",
            "transform": {
                "position": {"x": 5.0, "y": 0.0, "z": 1.0},
                "orientation": {"x": 0.0, "y": 0.707, "z": 0.0, "w": 0.707},
                "scale": {"x": 1.0, "y": 1.0, "z": 1.0}
            }
        });
        // Build > 10,000 placements to exercise the multi-threaded sharded path (PAR_MIN = 8192).
        let mut placements = Vec::with_capacity(10_240);
        for i in 0..10_240usize {
            let row = match i % 256 {
                17 => json!({
                    "resolvedModel": "a\\water.model",
                    "placement": {"kind": "preset"},
                    "transformChain": [identity_link(2.0, 0.5, -1.0)],
                    "offsetWorld": [i as i64, 0, (i as i64) * 2]
                }),
                89 => json!({
                    "resolvedModel": "a/water.model",
                    "placement": {"kind": "cluster"},
                    "transformChain": [rotated_link],
                    "offsetWorld": [i as i64, 0, 5]
                }),
                193 => json!({
                    "resolvedModel": "a/water.model",
                    "placement": {"kind": "other"},
                    "transformChain": [identity_link(1.0, 0.0, 0.0)],
                    "offsetWorld": [0, 0, 0]
                }),
                _ => json!({
                    "resolvedModel": "a/empty.model",
                    "placement": {"kind": "preset"},
                    "transformChain": [identity_link(0.0, 0.0, 0.0)],
                    "offsetWorld": [i as i64, 0, 0]
                }),
            };
            placements.push(row);
        }
        let doc = json!({
            "placements": placements,
            "roomGround": [
                {"model": "a\\ground.model", "offsetWorld": [40.0, -2.0, 80.0], "scale": [2.0, 1.0, 3.0]},
                {"model": "a/empty.model", "offsetWorld": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]}
            ]
        });
        let assembled = AssembledPiece::from_json(&doc).unwrap();
        let serial_w = PiecePlanes::classify_piece_with(0, &assembled, &models, true, true, true).unwrap();
        let par_w = PiecePlanes::classify_piece_par(0, &assembled, &models, true).unwrap();
        assert_eq!(par_w, serial_w);
        assert_eq!(par_w.0.placed.len(), 41); // 40 water + 1 roomGround
        assert_eq!(par_w.1.len(), 80); // 40 rotated + 40 other
        // Strict mode: both refuse identically.
        assert!(PiecePlanes::classify_piece_with(0, &assembled, &models, false, true, true).is_err());
        assert!(PiecePlanes::classify_piece_par(0, &assembled, &models, false).is_err());
    }

    #[test]
    fn plane_models_global_and_arc_loader_zero_vec() {
        assert!(plane_models_global_for(None));
        assert!(plane_models_global_for(Some("1")));
        assert!(!plane_models_global_for(Some("0")));
        assert!(!plane_models_global_for(Some(" 0 ")));

        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let calls_c = calls.clone();
        let shared_planes: Arc<[SourcePlane]> = Arc::from(vec![SourcePlane {
            position: [1.0, 2.0, 3.0],
            normal: [0.0, 1.0, 0.0],
            size: [4.0, 0.0, 6.0],
        }]);
        let sp_c = shared_planes.clone();
        let models = PlaneModels::new_arc(move |m| {
            calls_c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(if m == "a/water.model" { sp_c.clone() } else { Arc::from(Vec::new()) })
        });
        let (map1, (ch1, dh1, cm1)) = models.resolve_many_stats(&["a\\water.model", "a/empty.model"]).unwrap();
        assert_eq!((ch1, dh1, cm1), (0, 0, 2));
        assert!(Arc::ptr_eq(&map1["a\\water.model"], &shared_planes), "ArcLoader must preserve exact Arc pointer with zero to_vec");
        let (map2, (ch2, dh2, cm2)) = models.resolve_many_stats(&["a/water.model", "a/empty.model"]).unwrap();
        assert_eq!((ch2, dh2, cm2), (2, 0, 0));
        assert!(Arc::ptr_eq(&map2["a/water.model"], &shared_planes));
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
    }
}

#[cfg(test)]
mod environment_regression_tests {
    use super::*;

    #[test]
    fn horizontal_rotated_and_scaled_reflective_planes_retained_in_hybrid_plan() {
        let s = std::f64::consts::FRAC_1_SQRT_2;
        // Placement 0: 90 deg Y-rotation + scale (2, 1, 3) + offset (100, 2, 200) -> horizontal plane retained!
        // Placement 1: 45 deg X-tilt -> non-horizontal plane still safely withheld!
        let fixture = json!({
            "placements": [
                {
                    "resolvedModel": "ice_floor.model",
                    "offsetWorld": [100.0, 2.0, 200.0],
                    "placement": {"kind": "preset"},
                    "transformChain": [{
                        "transform": {
                            "position": {"x": 0.0, "y": 0.0, "z": 0.0},
                            "orientation": {"x": 0.0, "y": s, "z": 0.0, "w": s},
                            "scale": {"x": 2.0, "y": 1.0, "z": 3.0}
                        }
                    }]
                },
                {
                    "resolvedModel": "tilted.model",
                    "offsetWorld": [0.0, 0.0, 0.0],
                    "placement": {"kind": "preset"},
                    "transformChain": [{
                        "transform": {
                            "position": {"x": 0.0, "y": 0.0, "z": 0.0},
                            "orientation": {"x": s, "y": 0.0, "z": 0.0, "w": s},
                            "scale": {"x": 1.0, "y": 1.0, "z": 1.0}
                        }
                    }]
                }
            ],
            "roomGround": []
        });
        let assembly = AssembledPiece::from_json(&fixture).unwrap();
        let models = PlaneModels::new(|_| Ok(vec![SourcePlane { position: [0., 0., 0.], normal: [0., 1., 0.], size: [4., 0., 10.] }]));
        let (planes, withheld) = PiecePlanes::from_hybrid_plan(0, &assembly, &models).unwrap();
        assert_eq!(planes.placed.len(), 1, "horizontal rotated/scaled plane retained");
        assert_eq!(withheld.len(), 1, "tilted plane still withheld");
        assert!(withheld[0].contains("tilted.model"));
        let p = &planes.placed[0].planes[0];
        // Local 4x10 scaled by (2, 3) = 8x30, then rotated 90 deg about Y -> world 30x8 at (100, 2, 200).
        assert!((p.position[0] - 100.0).abs() < 1e-3 && (p.position[1] - 2.0).abs() < 1e-3 && (p.position[2] - 200.0).abs() < 1e-3, "{p:?}");
        assert!((p.size[0] - 30.0).abs() < 1e-3 && (p.size[2] - 8.0).abs() < 1e-3, "{p:?}");
    }

    /// Batch 27 rebase: the legacy, fast, direct and parallel-timed paths keep the same rotated rows.
    #[test]
    fn rotated_planes_same_in_all_classify_paths() {
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let fixture = json!({
            "placements": [
                {"resolvedModel": "a/water.model", "offsetWorld": [10.0, 0.0, 20.0], "placement": {"kind": "preset"},
                 "transformChain": [{"transform": {"position": {"x": 0.0, "y": 0.0, "z": 0.0}, "orientation": {"x": 0.0, "y": 0.0, "z": 0.0, "w": 1.0}, "scale": {"x": 1.0, "y": 1.0, "z": 1.0}}}]},
                {"resolvedModel": "ice_floor.model", "offsetWorld": [100.0, 2.0, 200.0], "placement": {"kind": "preset"},
                 "transformChain": [{"transform": {"position": {"x": 0.0, "y": 0.0, "z": 0.0}, "orientation": {"x": 0.0, "y": s, "z": 0.0, "w": s}, "scale": {"x": 2.0, "y": 1.0, "z": 3.0}}}]},
                {"resolvedModel": "tilted.model", "offsetWorld": [0.0, 0.0, 0.0], "placement": {"kind": "preset"},
                 "transformChain": [{"transform": {"position": {"x": 0.0, "y": 0.0, "z": 0.0}, "orientation": {"x": s, "y": 0.0, "z": 0.0, "w": s}, "scale": {"x": 1.0, "y": 1.0, "z": 1.0}}}]}
            ],
            "roomGround": []
        });
        let assembly = AssembledPiece::from_json(&fixture).unwrap();
        let models = PlaneModels::new(|_| Ok(vec![SourcePlane { position: [0., 0., 0.], normal: [0., 1., 0.], size: [4., 0., 10.] }]));
        let legacy = PiecePlanes::classify_piece_with_rot(0, &assembly, &models, true, true, false, false).unwrap();
        let fast = PiecePlanes::classify_piece_with_rot(0, &assembly, &models, true, true, true, false).unwrap();
        let direct = PiecePlanes::classify_piece_with_rot(0, &assembly, &models, true, true, true, true).unwrap();
        let (par_p, par_w, _) = PiecePlanes::classify_piece_par_timed(0, &assembly, &models, true, true).unwrap();
        assert_eq!(legacy.0.placed.len(), 2, "translation-only + horizontal rotated");
        assert_eq!(legacy.1.len(), 1);
        assert!(legacy.1[0].contains("tilted.model"));
        for (name, (p, w)) in [("fast", fast), ("direct", direct), ("par", (par_p, par_w))] {
            assert_eq!(p.placed, legacy.0.placed, "{name} placed");
            assert_eq!(p.x_range, legacy.0.x_range, "{name} x_range");
            assert_eq!(w, legacy.1, "{name} withheld");
        }
        // Off (allow = false): the rotated row is withheld again in every path.
        for (fast, direct) in [(false, false), (true, false), (true, true)] {
            let (p, w) = PiecePlanes::classify_piece_with_rot(0, &assembly, &models, true, false, fast, direct).unwrap();
            assert_eq!((p.placed.len(), w.len()), (1, 2), "off fast={fast} direct={direct}");
        }
        let (p, w, _) = PiecePlanes::classify_piece_par_timed(0, &assembly, &models, true, false).unwrap();
        assert_eq!((p.placed.len(), w.len()), (1, 2), "off par");
    }

    #[test]
    fn plane_disk_memo_uses_v2_filename() {
        assert_eq!(PLANE_DISK_FILE, "planes1204-v2.bin");
    }
}
