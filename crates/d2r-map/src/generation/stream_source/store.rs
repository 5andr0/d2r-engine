//! Content-addressed immutable byte store. Identity is (SHA-256, length) computed
//! when the bytes are produced; the Reference path is a label only (the encoded
//! Resolver contract: paths may change, admitted bytes may not).
//! deps 1209 loadhash: one other scheme shares the 32-byte address space: a generated
//! window's thin is named by its keyed thin name (`convert`, [`KEYED_THIN_PREFIX`]), never by
//! a SHA-256 over all of its bytes. Entries carry their scheme in their label; a keyed name and a
//! SHA-256 name never resolve to each other's entry (see [`ContentStore::insert`] and the
//! [`Resolver`] implementation).
use super::{Result, hex, invalid};
use crate::{authority::parse_sha, encoded::{Reference, Resolver}, snapshot::Snapshot};
use d2r_assets::source::AssetBytes;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, OnceLock},
};

/// Canonical label for produced bytes with this SHA-256.
pub fn content_label(sha: &[u8; 32]) -> String {
    format!("{CONTENT_PREFIX}{}", hex(sha))
}
/// Prefix of content labels (also recognised by `renderer_prep` grass binding).
pub(crate) const CONTENT_PREFIX: &str = "generated://sha256/";

/// deps 1209 loadhash: prefix of the label (snapshot provenance and `packet.json` thin path)
/// of a thin named by its keyed thin name (scheme `d2rvs/thin-keyed/v1`, `convert`). It is
/// not a SHA-256 of the thin bytes and never takes [`CONTENT_PREFIX`].
pub(crate) const KEYED_THIN_PREFIX: &str = "generated://thin-keyed/";
/// deps 1209 loadhash: the label of a thin with keyed thin name `name`.
pub(crate) fn keyed_thin_label(name: &[u8; 32]) -> String {
    format!("{KEYED_THIN_PREFIX}{}", hex(name))
}
/// deps 1209 loadhash: whether `label` names a keyed thin.
pub(crate) fn is_keyed_thin_label(label: &str) -> bool {
    label.starts_with(KEYED_THIN_PREFIX)
}

struct Entry {
    snapshot: Snapshot,
    holders: usize,
}
#[derive(Default)]
struct State {
    items: HashMap<[u8; 32], Entry>,
    bytes: u64,
    segmented: HashSet<[u8; 32]>,
    last_segmented_receipt: Option<SegmentedStats>,
    peak_avoided_suffix_bytes: u64,
}
/// Cheap clonable handle; clones share the same entries. Thread safe.
#[derive(Clone, Default)]
pub struct ContentStore {
    state: Arc<Mutex<State>>,
}

/// Backing bytes for the segmented packets currently held by this store.
/// Snapshots pinned outside the store can outlive these counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SegmentedStats {
    pub packets: usize,
    pub logical_bytes: u64,
    pub suffix_bytes: u64,
    pub unique_suffixes: usize,
    pub unique_suffix_bytes: u64,
    pub materialized_packets: usize,
    pub materialized_bytes: u64,
}

impl State {
    fn segmented_stats(&self) -> SegmentedStats {
        let mut stats = SegmentedStats::default();
        let mut suffixes = HashSet::new();
        for key in &self.segmented {
            let snapshot = &self.items[key].snapshot;
            let suffix = snapshot.suffix().expect("segmented entry");
            let suffix_bytes = suffix.len() as u64;
            let materialized = snapshot.materialized_bytes();
            stats.packets += 1;
            stats.logical_bytes += snapshot.len();
            stats.suffix_bytes += suffix_bytes;
            stats.materialized_packets += usize::from(materialized > 0);
            stats.materialized_bytes += materialized;
            if !suffix.is_empty() && suffixes.insert(suffix.as_ptr()) {
                stats.unique_suffixes += 1;
                stats.unique_suffix_bytes += suffix_bytes;
            }
        }
        stats
    }
}

// deps 1209 loadhash test probe: bytes this thread's [`ContentStore::admit`] hashed.
#[cfg(test)]
thread_local! {
    pub(crate) static ADMIT_HASHED_TEST: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn segmented_receipts_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("D2R_GRASS_SEGMENT_STATS").is_some_and(|v| v == "1"))
}

impl ContentStore {
    pub fn new() -> Self {
        Self::default()
    }
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, State>> {
        self.state.lock().map_err(|_| crate::encoded::Error::Invalid("content store poisoned"))
    }
    /// Hashes `bytes` (production-time content address) and admits them. deps 1209: a
    /// generation path; the Bestiary stage-cache load path admits with build-time digests
    /// (`Snapshot::hashed_in_process`, [`Self::admit_segments_hashed`]).
    pub fn admit(label: impl Into<Arc<str>>, bytes: impl Into<Arc<[u8]>>) -> Result<Snapshot> {
        let asset = AssetBytes::new(label, bytes);
        let n = asset.bytes().len() as u64;
        if n > crate::snapshot::MAX_SNAPSHOT_BYTES {
            eprintln!("content store: {} is {n} bytes (over the 512 MiB snapshot bound; admitted up to {})", asset.original_path(), crate::authority::MAX_BYTES);
        }
        #[cfg(test)]
        ADMIT_HASHED_TEST.with(|c| c.set(c.get() + n));
        Ok(Snapshot::admit_bounded(&asset, n, asset.sha256(), crate::authority::MAX_BYTES)?)
    }
    /// deps 1209 loadhash: admits a generated window's contiguous thin under its keyed thin
    /// name `name` (computed by `convert` from the bytes the draws' upload keys do not cover and
    /// those keys) without hashing it. `label` must be [`keyed_thin_label`]`(name)`.
    pub(crate) fn admit_keyed_thin(label: String, bytes: Arc<[u8]>, name: [u8; 32]) -> Result<Snapshot> {
        if !is_keyed_thin_label(&label) {
            return invalid("keyed thin label");
        }
        Ok(Snapshot::hashed_in_process(label, bytes, name, crate::authority::MAX_BYTES)?)
    }
    /// deps 1209 loadhash: [`Self::admit_keyed_thin`] of a borrowing thin, admitted as its
    /// pieces without copying and without hashing ([`Snapshot::from_rope_named`]).
    pub(crate) fn admit_keyed_thin_rope(
        label: String,
        pieces: Vec<(crate::snapshot::SharedOwner, std::ops::Range<usize>)>,
        name: [u8; 32],
    ) -> Result<Snapshot> {
        if !is_keyed_thin_label(&label) {
            return invalid("keyed thin label");
        }
        Ok(Snapshot::from_rope_named(label, pieces, name, crate::authority::MAX_BYTES)?)
    }

    /// Hashes the two spans in wire order and admits them without copying their bytes (deps
    /// A generation path; the stage-cache load path is [`Self::admit_segments_hashed`]).
    pub fn admit_segments(
        label: impl Into<Arc<str>>,
        prefix: Arc<[u8]>,
        suffix: Arc<[u8]>,
    ) -> Result<Snapshot> {
        Ok(Snapshot::from_segments(label, prefix, suffix, crate::authority::MAX_BYTES)?)
    }
    /// [`Self::admit_segments`] with each span's SHA-256 computed at cache build
    /// time (`Snapshot::from_segments_hashed`); the spans are not hashed again, in any build
    /// and with either grass identity switch (the stage-cache load path).
    pub(crate) fn admit_segments_hashed(
        label: impl Into<Arc<str>>,
        prefix: Arc<[u8]>,
        suffix: Arc<[u8]>,
        prefix_sha: [u8; 32],
        suffix_sha: [u8; 32],
    ) -> Result<Snapshot> {
        Ok(Snapshot::from_segments_hashed(label, prefix, suffix, prefix_sha, suffix_sha, crate::authority::MAX_BYTES)?)
    }
    /// perfb PF3: hashes the pieces in stream order and admits them without copying (deps
    /// A generation path; a thin restored from the stage cache is one allocation, never a rope).
    pub(crate) fn admit_rope(
        label: impl Into<Arc<str>>,
        pieces: Vec<(crate::snapshot::SharedOwner, std::ops::Range<usize>)>,
    ) -> Result<Snapshot> {
        Ok(Snapshot::from_rope(label, pieces, crate::authority::MAX_BYTES)?)
    }
    /// Retains one holder of `snapshot`. An existing equal entry keeps its
    /// allocation (returned), so identical payloads are shared, never copied.
    pub fn insert(&self, snapshot: Snapshot) -> Result<Snapshot> {
        let mut st = self.lock()?;
        if let Some(e) = st.items.get_mut(&snapshot.sha256()) {
            // deps 1209 loadhash: a keyed thin name and a SHA-256 name are different schemes;
            // equal 32 bytes across them are a collision, never shared content.
            if e.snapshot.len() != snapshot.len()
                || is_keyed_thin_label(e.snapshot.provenance()) != is_keyed_thin_label(snapshot.provenance())
            {
                return invalid("content address collision");
            }
            e.holders += 1;
            return Ok(e.snapshot.clone());
        }
        st.bytes += snapshot.len();
        let sha = snapshot.sha256();
        if snapshot.suffix().is_some() {
            st.segmented.insert(sha);
        }
        st.items.insert(sha, Entry { snapshot: snapshot.clone(), holders: 1 });
        Ok(snapshot)
    }
    /// Adds a holder to an already present entry (no bytes needed).
    pub fn retain(&self, sha: &[u8; 32]) -> Result<bool> {
        let mut st = self.lock()?;
        Ok(st.items.get_mut(sha).map(|e| e.holders += 1).is_some())
    }
    /// Drops one holder; the allocation is released with its last holder (and
    /// any outstanding Snapshot clones, e.g. pins of prepared windows).
    pub fn release(&self, sha: &[u8; 32]) -> Result<()> {
        drop(self.take(sha)?);
        Ok(())
    }
    /// perf/bank_template: [`Self::release`] that hands the store's own copy back when this was the
    /// last holder, instead of dropping it under the store lock. The caller decides on which
    /// thread the (possibly last) allocation holder drops; the entry and its byte count are gone
    /// from the store when this returns.
    pub fn take(&self, sha: &[u8; 32]) -> Result<Option<Snapshot>> {
        let mut st = self.lock()?;
        let Some(e) = st.items.get_mut(sha) else { return invalid("release of absent content") };
        e.holders -= 1;
        if e.holders > 0 {
            return Ok(None);
        }
        let e = st.items.remove(sha).expect("entry present");
        st.bytes -= e.snapshot.len();
        if e.snapshot.suffix().is_some() {
            st.segmented.remove(sha);
        }
        drop(st);
        Ok(Some(e.snapshot))
    }
    /// loadperf Report 80: batch variant of [`Self::take`] acquiring the store mutex once across
    /// all released holds of a window (avoids 500–800 frame-thread mutex acquires contending with
    /// background producer/prepare workers).
    pub fn take_batch(&self, shas: &[[u8; 32]]) -> Result<Vec<Snapshot>> {
        if shas.is_empty() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        let mut st = self.lock()?;
        for sha in shas {
            let Some(e) = st.items.get_mut(sha) else { return invalid("release of absent content") };
            e.holders -= 1;
            if e.holders > 0 {
                continue;
            }
            let e = st.items.remove(sha).expect("entry present");
            st.bytes -= e.snapshot.len();
            if e.snapshot.suffix().is_some() {
                st.segmented.remove(sha);
            }
            out.push(e.snapshot);
        }
        drop(st);
        Ok(out)
    }
    pub fn contains(&self, sha: &[u8; 32]) -> Result<bool> {
        Ok(self.lock()?.items.contains_key(sha))
    }
    pub fn get(&self, sha: &[u8; 32]) -> Result<Option<Snapshot>> {
        Ok(self.lock()?.items.get(sha).map(|e| e.snapshot.clone()))
    }
    /// Retained bytes and entry count.
    pub fn stats(&self) -> Result<(u64, usize)> {
        let mut st = self.lock()?;
        let logical = (st.bytes, st.items.len());
        if segmented_receipts_enabled() {
            let stats = st.segmented_stats();
            let avoided = stats.suffix_bytes - stats.unique_suffix_bytes;
            st.peak_avoided_suffix_bytes = st.peak_avoided_suffix_bytes.max(avoided);
            if st.last_segmented_receipt != Some(stats) {
                st.last_segmented_receipt = Some(stats);
                let peak = st.peak_avoided_suffix_bytes;
                drop(st);
                eprintln!(
                    "GRASS_SEGMENTS scope=store packets={} logical_bytes={} suffix_bytes={} unique_suffixes={} unique_suffix_bytes={} materialized_packets={} materialized_bytes={} avoided_suffix_bytes={} sampled_peak_avoided_suffix_bytes={}",
                    stats.packets, stats.logical_bytes, stats.suffix_bytes, stats.unique_suffixes,
                    stats.unique_suffix_bytes, stats.materialized_packets, stats.materialized_bytes,
                    avoided, peak,
                );
            }
        }
        Ok(logical)
    }

    /// Reports logical packet bytes and unique physical suffix bytes separately.
    pub fn segmented_stats(&self) -> Result<SegmentedStats> {
        Ok(self.lock()?.segmented_stats())
    }
}
impl Resolver for ContentStore {
    fn resolve(&mut self, r: &Reference) -> Result<Snapshot> {
        let sha = parse_sha(&r.sha256)?;
        let s = self.get(&sha)?.ok_or(crate::encoded::Error::Invalid("generated content absent"))?;
        if s.len() != r.bytes {
            return invalid("generated content length");
        }
        // deps 1209 loadhash: a keyed thin reference resolves only to a keyed thin, and a
        // content label (SHA-256 name) never to one. Other labels stay labels only.
        let keyed = is_keyed_thin_label(s.provenance());
        if (is_keyed_thin_label(&r.path) && !keyed) || (r.path.starts_with(CONTENT_PREFIX) && keyed) {
            return invalid("generated content naming scheme");
        }
        Ok(s)
    }
}

#[cfg(test)]
mod take_tests {
    use super::*;
    /// perf/bank_template: `take` drops one holder and hands the entry back only with its last.
    #[test]
    fn take_returns_the_entry_with_its_last_holder() {
        let store = ContentStore::new();
        let a = ContentStore::admit("t", vec![7u8; 4096]).unwrap();
        let sha = a.sha256();
        store.insert(a.clone()).unwrap();
        store.insert(a).unwrap();
        assert!(store.take(&sha).unwrap().is_none(), "one holder left");
        assert_eq!(store.stats().unwrap(), (4096, 1));
        let s = store.take(&sha).unwrap().expect("last holder hands the entry back");
        assert_eq!((s.len(), store.stats().unwrap()), (4096, (0, 0)));
        assert!(store.take(&sha).is_err(), "absent content");
    }

    #[test]
    fn segmented_store_deduplicates_whole_packets_and_counts_unique_suffix_allocations() {
        let mut store = ContentStore::new();
        let suffix: Arc<[u8]> = Arc::from(&b"tail"[..]);
        let other_source: Arc<[u8]> = Arc::from(&b"tail"[..]);
        let suffix_life = Arc::downgrade(&suffix);
        let other_life = Arc::downgrade(&other_source);
        let prefix: Arc<[u8]> = Arc::from(&b"a"[..]);
        let prefix_life = Arc::downgrade(&prefix);
        let a = ContentStore::admit_segments("first", prefix, suffix.clone()).unwrap();
        let b = ContentStore::admit_segments("second", Arc::from(&b"b"[..]), suffix).unwrap();
        let c = ContentStore::admit_segments("third", Arc::from(&b"c"[..]), other_source).unwrap();
        let digest = a.sha256();
        let duplicate = ContentStore::admit("duplicate", Arc::<[u8]>::from(&b"atail"[..])).unwrap();
        assert_eq!(duplicate.sha256(), digest);
        assert_ne!(b.sha256(), digest);
        assert!(!a.same_allocation(&b));

        let canonical = store.insert(a).unwrap();
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..4).map(|_| scope.spawn(|| {
                let shared = store.insert(duplicate.clone()).unwrap();
                let mut bytes = [0; 3];
                assert!(shared.read_exact_at(0, &mut bytes));
                assert_eq!(&bytes, b"ata");
                assert!(shared.same_allocation(&canonical));
            })).collect();
            for handle in handles {
                handle.join().unwrap();
            }
        });
        let b = store.insert(b).unwrap().sha256();
        let c = store.insert(c).unwrap().sha256();
        assert_eq!(store.stats().unwrap(), (15, 3));
        assert_eq!(store.segmented_stats().unwrap(), SegmentedStats {
            packets: 3, logical_bytes: 15, suffix_bytes: 12, unique_suffixes: 2,
            unique_suffix_bytes: 8, materialized_packets: 0, materialized_bytes: 0,
        });

        let mut reference = Reference { path: "resolver label".into(), sha256: hex(digest), bytes: 5 };
        let pinned = store.resolve(&reference).unwrap();
        assert_eq!(pinned.provenance(), "first");
        assert!(store.get(&digest).unwrap().unwrap().same_allocation(&pinned));
        reference.bytes += 1;
        assert!(store.resolve(&reference).is_err());
        reference.bytes -= 1;
        reference.sha256 = hex([0; 32]);
        assert!(store.resolve(&reference).is_err());
        assert!(store.retain(&digest).unwrap());

        assert_eq!(pinned.bytes(), b"atail");
        assert_eq!(store.segmented_stats().unwrap().materialized_bytes, 5);
        for _ in 0..5 {
            assert!(store.take(&digest).unwrap().is_none());
        }
        let taken = store.take(&digest).unwrap().unwrap();
        assert!(taken.same_allocation(&pinned));
        assert_eq!(store.segmented_stats().unwrap().materialized_bytes, 0);
        store.release(&b).unwrap();
        assert_eq!(store.segmented_stats().unwrap().unique_suffix_bytes, 4);
        store.release(&c).unwrap();
        assert_eq!(store.stats().unwrap(), (0, 0));
        assert_eq!(store.segmented_stats().unwrap(), SegmentedStats::default());
        drop((canonical, taken, store));
        assert!(other_life.upgrade().is_none());
        assert!(prefix_life.upgrade().is_some() && suffix_life.upgrade().is_some());
        assert_eq!(pinned.bytes(), b"atail");
        drop(pinned);
        assert!(prefix_life.upgrade().is_none() && suffix_life.upgrade().is_none());
    }
}

#[cfg(test)]
mod keyed_scheme_tests {
    use super::*;

    /// deps 1209 loadhash (CPU test): a keyed thin name and a SHA-256 name with the same
    /// 32 bytes never share an entry or resolve to each other's entry; equal keyed names share
    /// one entry; a keyed thin must carry the keyed label.
    #[test]
    fn keyed_thin_names_never_alias_sha256_names() {
        let mut store = ContentStore::new();
        let name = [9u8; 32];
        let keyed = ContentStore::admit_keyed_thin(keyed_thin_label(&name), Arc::from(&b"abcd"[..]), name).unwrap();
        assert_eq!(keyed.sha256(), name);
        let plain = Snapshot::hashed_in_process(content_label(&name), Arc::from(&b"wxyz"[..]), name, crate::authority::MAX_BYTES).unwrap();
        let canonical = store.insert(keyed.clone()).unwrap();
        assert!(store.insert(plain).is_err(), "equal bytes of another scheme are a collision");
        let again = ContentStore::admit_keyed_thin(keyed_thin_label(&name), Arc::from(&b"abcd"[..]), name).unwrap();
        assert!(store.insert(again).unwrap().same_allocation(&canonical), "equal keyed names share one entry");
        let keyed_ref = Reference { path: keyed_thin_label(&name), sha256: hex(name), bytes: 4 };
        assert!(store.resolve(&keyed_ref).unwrap().same_allocation(&canonical));
        let content_ref = Reference { path: content_label(&name), sha256: hex(name), bytes: 4 };
        assert!(store.resolve(&content_ref).is_err(), "a content label never resolves to a keyed thin");
        let other = [3u8; 32];
        store.insert(Snapshot::hashed_in_process(content_label(&other), Arc::from(&b"wxyz"[..]), other, crate::authority::MAX_BYTES).unwrap()).unwrap();
        let wrong = Reference { path: keyed_thin_label(&other), sha256: hex(other), bytes: 4 };
        assert!(store.resolve(&wrong).is_err(), "a keyed reference never resolves to a SHA-256 entry");
        assert!(store.resolve(&Reference { path: content_label(&other), sha256: hex(other), bytes: 4 }).is_ok());
        assert!(ContentStore::admit_keyed_thin(content_label(&name), Arc::from(&b"abcd"[..]), name).is_err(), "a keyed thin needs the keyed label");
        assert!(!is_keyed_thin_label(&content_label(&name)) && is_keyed_thin_label(&keyed_thin_label(&name)));
    }
}
