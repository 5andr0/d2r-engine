//! Portable immutable snapshots, distinct from physical filesystem leases.
//! A snapshot authenticates the acquired bytes against an expected reference.
//! It does not assert that the pathname still contains those bytes afterward.
use crate::authority::Error;
use d2r_assets::source::AssetBytes;
use sha2::{Digest, Sha256};
use std::{
    io::Cursor,
    ops::Range,
    sync::{Arc, OnceLock},
};

/// Per-snapshot allocation bound.
pub const MAX_SNAPSHOT_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct Snapshot {
    backing: Backing,
    sha: [u8; 32],
    provenance: Arc<str>,
}

#[derive(Clone, Debug)]
enum Backing {
    Contiguous(Arc<[u8]>),
    Segmented(Arc<Segments>),
    /// perfb PF3: a range of an immutable allocation another owner also holds (a source
    /// texture file or a restored stage-level arena), admitted without a copy.
    Ranged(SharedOwner, Range<usize>),
    /// perfb PF3: two such ranges of two allocations, read as one payload (a two-level ring
    /// output whose levels are separate compute outputs). Materialized once only if a caller
    /// asks for contiguous bytes; chunked reads borrow both ranges.
    RangedPair(Arc<RangedPair>),
    /// perfb PF3: a produced packet thin read as one stream of ranges of immutable
    /// allocations (its own written bytes and the source rows and constant blocks it repeats).
    /// Chunked reads borrow every range; contiguous bytes are materialized once only on request.
    Rope(Arc<Rope>),
}

/// perfb PF3: the pieces of a [`Backing::Rope`] in stream order and where each starts.
#[derive(Debug)]
struct Rope {
    pieces: Box<[(SharedOwner, Range<usize>)]>,
    starts: Box<[usize]>,
    len: usize,
    contiguous: OnceLock<Box<[u8]>>,
}
impl Rope {
    fn piece(&self, i: usize) -> &[u8] {
        let (owner, range) = &self.pieces[i];
        &owner.all()[range.clone()]
    }
}
/// perfb PF3: bytes of rope snapshots materialized for a contiguous reader (expected 0:
/// packet readers go through `chunks`).
static ROPE_MATERIALIZED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub(crate) fn rope_materialized_bytes() -> u64 {
    ROPE_MATERIALIZED.load(std::sync::atomic::Ordering::Relaxed)
}

/// The nonempty slices of a checked range of a snapshot, in order.
enum Chunks<'a> {
    Two([&'a [u8]; 2], usize),
    /// The rope, the next piece, the position and the end of the range.
    Rope(&'a Rope, usize, usize, usize),
}
impl<'a> Iterator for Chunks<'a> {
    type Item = &'a [u8];
    fn next(&mut self) -> Option<&'a [u8]> {
        match self {
            Self::Two(parts, i) => {
                while *i < 2 {
                    let part = parts[*i];
                    *i += 1;
                    if !part.is_empty() {
                        return Some(part);
                    }
                }
                None
            }
            Self::Rope(rope, i, at, end) => {
                while *at < *end && *i < rope.pieces.len() {
                    let start = rope.starts[*i];
                    let piece = rope.piece(*i);
                    let to = (*end - start).min(piece.len());
                    let out = &piece[*at - start..to];
                    *i += 1;
                    *at = start + to;
                    if !out.is_empty() {
                        return Some(out);
                    }
                }
                None
            }
        }
    }
}

#[derive(Debug)]
struct RangedPair {
    parts: [(SharedOwner, Range<usize>); 2],
    contiguous: OnceLock<Box<[u8]>>,
}
impl RangedPair {
    fn part(&self, i: usize) -> &[u8] {
        let (owner, range) = &self.parts[i];
        &owner.all()[range.clone()]
    }
    fn len(&self) -> usize {
        self.parts[0].1.len() + self.parts[1].1.len()
    }
}
/// perfb PF3: bytes of two-range payloads materialized for a contiguous reader (expected 0:
/// renderer reads go through `chunks`).
static PAIR_MATERIALIZED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub(crate) fn ranged_pair_materialized_bytes() -> u64 {
    PAIR_MATERIALIZED.load(std::sync::atomic::Ordering::Relaxed)
}

/// perfb PF3: an immutable allocation a ranged snapshot borrows. Holding the snapshot keeps
/// the whole allocation alive, so callers only borrow allocations the payload mostly fills.
#[derive(Clone)]
pub(crate) enum SharedOwner {
    Bytes(Arc<[u8]>),
    Owner(Arc<dyn AsRef<[u8]> + Send + Sync>),
}
impl SharedOwner {
    pub(crate) fn all(&self) -> &[u8] {
        match self {
            Self::Bytes(bytes) => bytes,
            Self::Owner(owner) => (**owner).as_ref(),
        }
    }
    pub(crate) fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Bytes(a), Self::Bytes(b)) => Arc::ptr_eq(a, b),
            (Self::Owner(a), Self::Owner(b)) => std::ptr::addr_eq(Arc::as_ptr(a), Arc::as_ptr(b)),
            _ => false,
        }
    }
}
impl std::fmt::Debug for SharedOwner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SharedOwner({} B)", self.all().len())
    }
}

#[derive(Debug)]
struct Segments {
    prefix: Arc<[u8]>,
    suffix: Arc<[u8]>,
    len: usize,
    contiguous: OnceLock<Box<[u8]>>,
}

impl Snapshot {
    /// AssetBytes owns and hashes its private immutable allocation. Admission
    /// compares that hash to the independently supplied expected reference.
    pub fn admit(
        asset: &AssetBytes,
        expected_bytes: u64,
        expected_sha: [u8; 32],
    ) -> Result<Self, Error> {
        Self::admit_bounded(asset, expected_bytes, expected_sha, MAX_SNAPSHOT_BYTES)
    }
    /// [`Self::admit`] with an explicit allocation bound (generated content uses
    /// [`crate::authority::MAX_BYTES`]: a self-hashed production payload, e.g. a BMMP2101
    /// bank packet that inlines every draw's vertices, may exceed 512 MiB).
    pub fn admit_bounded(
        asset: &AssetBytes,
        expected_bytes: u64,
        expected_sha: [u8; 32],
        bound: u64,
    ) -> Result<Self, Error> {
        if expected_bytes > bound
            || asset.bytes().len() as u64 != expected_bytes
            || asset.sha256() != expected_sha
        {
            return Err(Error::Snapshot {
                path: asset.original_path().to_string(),
                got: asset.bytes().len() as u64,
                expected: expected_bytes,
                bound,
                sha: if asset.sha256() == expected_sha { "match" } else { "mismatch" },
            });
        }
        Ok(Self {
            backing: Backing::Contiguous(asset.shared_bytes()),
            sha: expected_sha,
            provenance: asset.original_path().into(),
        })
    }
    /// bank_template: generated content whose SHA-256 the caller has just computed over these exact
    /// bytes in this process (a texture payload hashed span by span while it is split out of
    /// a produced packet, then copied), or as computed at cache build time and read back from the
    /// cache (the Bestiary stage manifest). Same bound as [`Self::admit_bounded`]; the bytes are not
    /// hashed. deps 1209 (user decision 2026-12-09: no integrity hashing on load): the digest is
    /// trusted as given; there is no check, in any build.
    pub(crate) fn hashed_in_process(
        provenance: impl Into<Arc<str>>,
        bytes: Arc<[u8]>,
        sha: [u8; 32],
        bound: u64,
    ) -> Result<Self, Error> {
        let provenance: Arc<str> = provenance.into();
        if bytes.len() as u64 > bound {
            return Err(Error::Snapshot { path: provenance.to_string(), got: bytes.len() as u64, expected: bytes.len() as u64, bound, sha: "unchecked" });
        }
        Ok(Self { backing: Backing::Contiguous(bytes), sha, provenance })
    }

    /// perfb PF3: [`Self::hashed_in_process`] for bytes that already lie back to back in
    /// `range` of `owner` (the caller hashed exactly these bytes just before). No copy is made;
    /// the snapshot keeps `owner` alive. The digest is trusted as given (deps 1209: no check).
    pub(crate) fn hashed_in_process_range(
        provenance: impl Into<Arc<str>>,
        owner: SharedOwner,
        range: Range<usize>,
        sha: [u8; 32],
        bound: u64,
    ) -> Result<Self, Error> {
        let provenance: Arc<str> = provenance.into();
        let len = range.end.saturating_sub(range.start) as u64;
        if range.start > range.end || range.end > owner.all().len() || len > bound {
            return Err(Error::Snapshot { path: provenance.to_string(), got: len, expected: len, bound, sha: "unchecked" });
        }
        Ok(Self { backing: Backing::Ranged(owner, range), sha, provenance })
    }

    /// perfb PF3: [`Self::hashed_in_process_range`] for bytes that lie in two ranges of two
    /// allocations, in this order (the caller hashed exactly these bytes just before). The digest is
    /// trusted as given (deps 1209: no check).
    pub(crate) fn hashed_in_process_ranges(
        provenance: impl Into<Arc<str>>,
        parts: [(SharedOwner, Range<usize>); 2],
        sha: [u8; 32],
        bound: u64,
    ) -> Result<Self, Error> {
        let provenance: Arc<str> = provenance.into();
        let len = parts.iter().map(|(_, r)| r.end.saturating_sub(r.start) as u64).sum::<u64>();
        if parts.iter().any(|(o, r)| r.start > r.end || r.end > o.all().len()) || len > bound {
            return Err(Error::Snapshot { path: provenance.to_string(), got: len, expected: len, bound, sha: "unchecked" });
        }
        let pair = RangedPair { parts, contiguous: OnceLock::new() };
        Ok(Self { backing: Backing::RangedPair(Arc::new(pair)), sha, provenance })
    }

    /// loadperf Report 86: composite segmented identity for `grass-runtime` (`D2GRRUN1`),
    /// memoizing `Sha256(suffix)` once per immutable `Arc<[u8]>` biome tail (~56 MiB) via
    /// singleflight `OnceLock` instead of re-hashing 56 MiB on every seed window.
    /// Off: `D2R_GRASS_COMPOSITE_SHA=0` (legacy whole-stream SHA-256 over `prefix || suffix`).
    /// Unit tests keep whole-stream SHA-256 unless opted in on their thread.
    pub(crate) fn grass_composite_sha_on() -> bool {
        #[cfg(test)]
        {
            GRASS_COMPOSITE_TEST.with(|c| c.get())
        }
        #[cfg(not(test))]
        {
            static ON: OnceLock<bool> = OnceLock::new();
            *ON.get_or_init(|| std::env::var("D2R_GRASS_COMPOSITE_SHA").map_or(true, |v| v.trim() != "0"))
        }
    }

    /// Admits two immutable spans as one produced packet with one content address.
    /// A generation path (it hashes the spans, the suffix once per allocation);
    /// the stage-cache load path uses [`Self::from_segments_hashed`] instead.
    pub(crate) fn from_segments(
        provenance: impl Into<Arc<str>>,
        prefix: Arc<[u8]>,
        suffix: Arc<[u8]>,
        bound: u64,
    ) -> Result<Self, Error> {
        let provenance = provenance.into();
        let bound = bound.min(isize::MAX as u64);
        let Some(len) = prefix.len().checked_add(suffix.len()).filter(|&n| n as u64 <= bound) else {
            let got = (prefix.len() as u64).saturating_add(suffix.len() as u64);
            return Err(Error::Snapshot {
                path: provenance.to_string(),
                got,
                expected: got,
                bound,
                sha: "unchecked",
            });
        };
        let sha: [u8; 32] = if Self::grass_composite_sha_on() && !suffix.is_empty() {
            let suffix_sha = memoized_suffix_sha(&suffix);
            composite_segment_sha(prefix.len(), &<[u8; 32]>::from(Sha256::digest(&prefix)), suffix.len(), &suffix_sha)
        } else {
            let mut digest = Sha256::new();
            digest.update(&prefix);
            digest.update(&suffix);
            digest.finalize().into()
        };
        Ok(Self {
            backing: Backing::Segmented(Arc::new(Segments {
                prefix,
                suffix,
                len,
                contiguous: OnceLock::new(),
            })),
            sha,
            provenance,
        })
    }

    /// [`Self::from_segments`]
    /// with the SHA-256 of each span supplied by the caller, as computed at cache build time over
    /// these spans' bytes (the Bestiary stage manifest). The composite identity is formed from the
    /// two digests without reading either span, and `suffix_sha` seeds the suffix memo, so a later
    /// [`Self::from_segments`] of the same suffix allocation does not hash it either. This is the
    /// stage-cache load path and never hashes: an empty suffix takes `prefix_sha` (the whole-stream
    /// identity of the prefix alone, as [`Self::from_segments`] gives it); otherwise the identity is
    /// always the composite one, also when `D2R_GRASS_COMPOSITE_SHA=0` selects the whole-stream
    /// identity for generated packets (the span digests cannot form that one without reading the
    /// spans). Such a packet then differs in content address, not in bytes, from the generated
    /// packet. The digests are trusted as given (user decision 2026-12-09: no integrity check).
    pub(crate) fn from_segments_hashed(
        provenance: impl Into<Arc<str>>,
        prefix: Arc<[u8]>,
        suffix: Arc<[u8]>,
        prefix_sha: [u8; 32],
        suffix_sha: [u8; 32],
        bound: u64,
    ) -> Result<Self, Error> {
        let provenance: Arc<str> = provenance.into();
        let bound = bound.min(isize::MAX as u64);
        let Some(len) = prefix.len().checked_add(suffix.len()).filter(|&n| n as u64 <= bound) else {
            let got = (prefix.len() as u64).saturating_add(suffix.len() as u64);
            return Err(Error::Snapshot { path: provenance.to_string(), got, expected: got, bound, sha: "unchecked" });
        };
        let sha = if suffix.is_empty() {
            prefix_sha
        } else {
            seed_suffix_sha(&suffix, suffix_sha);
            composite_segment_sha(prefix.len(), &prefix_sha, suffix.len(), &suffix_sha)
        };
        Ok(Self {
            backing: Backing::Segmented(Arc::new(Segments { prefix, suffix, len, contiguous: OnceLock::new() })),
            sha,
            provenance,
        })
    }

    /// perfb PF3: admits the concatenation of `pieces` (ranges of immutable allocations) as
    /// one produced packet without copying; the content address is the SHA-256 of the stream.
    /// deps 1209 loadhash: a generation path for a thin without stored upload keys; a
    /// generated window's thin with them is named by [`Self::from_rope_named`] instead.
    pub(crate) fn from_rope(
        provenance: impl Into<Arc<str>>,
        pieces: Vec<(SharedOwner, Range<usize>)>,
        bound: u64,
    ) -> Result<Self, Error> {
        Self::rope(provenance.into(), pieces, bound, None)
    }

    /// deps 1209 loadhash (user decision 2026-12-09: no hashing of large data on load):
    /// [`Self::from_rope`] with the content address `name` supplied by the caller; no byte of the
    /// pieces is read or hashed. The caller derives `name` from the stream (the keyed thin name of
    /// `convert`: SHA-256 over the bytes the draws' upload keys do not cover and those keys), so
    /// equal names mean equal streams as far as that derivation guarantees. The name is trusted as
    /// given (no check, in any build).
    pub(crate) fn from_rope_named(
        provenance: impl Into<Arc<str>>,
        pieces: Vec<(SharedOwner, Range<usize>)>,
        name: [u8; 32],
        bound: u64,
    ) -> Result<Self, Error> {
        Self::rope(provenance.into(), pieces, bound, Some(name))
    }

    fn rope(
        provenance: Arc<str>,
        pieces: Vec<(SharedOwner, Range<usize>)>,
        bound: u64,
        name: Option<[u8; 32]>,
    ) -> Result<Self, Error> {
        let bound = bound.min(isize::MAX as u64);
        let pieces: Box<[(SharedOwner, Range<usize>)]> = pieces.into_iter().filter(|(_, r)| !r.is_empty()).collect();
        let mut starts = Vec::with_capacity(pieces.len());
        let mut len = 0usize;
        let mut digest = name.is_none().then(Sha256::new);
        for (owner, range) in pieces.iter() {
            let bytes = owner.all().get(range.clone()).ok_or_else(|| Error::Snapshot {
                path: provenance.to_string(),
                got: range.end as u64,
                expected: owner.all().len() as u64,
                bound,
                sha: "rope range",
            })?;
            starts.push(len);
            len += bytes.len();
            if let Some(digest) = digest.as_mut() {
                digest.update(bytes);
                #[cfg(test)]
                ROPE_HASHED_TEST.with(|c| c.set(c.get() + bytes.len() as u64));
            }
        }
        if len as u64 > bound {
            return Err(Error::Snapshot { path: provenance.to_string(), got: len as u64, expected: len as u64, bound, sha: "unchecked" });
        }
        let sha = match (name, digest) {
            (Some(name), _) => name,
            (None, Some(digest)) => digest.finalize().into(),
            (None, None) => unreachable!("a rope without a name is hashed"),
        };
        Ok(Self {
            backing: Backing::Rope(Arc::new(Rope { pieces, starts: starts.into(), len, contiguous: OnceLock::new() })),
            sha,
            provenance,
        })
    }

    pub(crate) fn with_provenance(&self, provenance: impl Into<Arc<str>>) -> Self {
        Self { provenance: provenance.into(), ..self.clone() }
    }

    /// Borrows the contiguous packet, materializing a segmented packet once across its clones.
    pub fn bytes(&self) -> &[u8] {
        match &self.backing {
            Backing::Contiguous(bytes) => bytes,
            Backing::Segmented(parts) => parts.contiguous.get_or_init(|| {
                let mut bytes = Vec::with_capacity(parts.len);
                bytes.extend_from_slice(&parts.prefix);
                bytes.extend_from_slice(&parts.suffix);
                bytes.into_boxed_slice()
            }),
            Backing::Ranged(owner, range) => &owner.all()[range.clone()],
            Backing::RangedPair(pair) => pair.contiguous.get_or_init(|| {
                PAIR_MATERIALIZED.fetch_add(pair.len() as u64, std::sync::atomic::Ordering::Relaxed);
                [pair.part(0), pair.part(1)].concat().into_boxed_slice()
            }),
            Backing::Rope(rope) => rope.contiguous.get_or_init(|| {
                ROPE_MATERIALIZED.fetch_add(rope.len as u64, std::sync::atomic::Ordering::Relaxed);
                let mut bytes = Vec::with_capacity(rope.len);
                for i in 0..rope.pieces.len() {
                    bytes.extend_from_slice(rope.piece(i));
                }
                bytes.into_boxed_slice()
            }),
        }
    }

    /// Borrows the nonempty slices covering a checked logical range without materializing.
    /// An empty range at EOF is valid.
    pub fn chunks(&self, offset: u64, length: u64) -> Option<impl Iterator<Item = &[u8]> + '_> {
        let end = offset.checked_add(length)?;
        if end > self.len() {
            return None;
        }
        let start = offset as usize;
        let end = end as usize;
        if let Backing::Rope(rope) = &self.backing {
            let i = rope.starts.partition_point(|&s| s <= start).saturating_sub(1);
            return Some(Chunks::Rope(rope, i, start, end));
        }
        let (first, second) = match &self.backing {
            Backing::Contiguous(bytes) => (&bytes[start..end], &[][..]),
            Backing::Ranged(owner, range) => (&owner.all()[range.clone()][start..end], &[][..]),
            Backing::RangedPair(pair) => {
                let (prefix, suffix) = (pair.part(0), pair.part(1));
                let split = prefix.len();
                (
                    &prefix[start.min(split)..end.min(split)],
                    &suffix[start.saturating_sub(split)..end.saturating_sub(split)],
                )
            }
            Backing::Segmented(parts) => {
                let split = parts.prefix.len();
                (
                    &parts.prefix[start.min(split)..end.min(split)],
                    &parts.suffix[start.saturating_sub(split)..end.saturating_sub(split)],
                )
            }
            Backing::Rope(_) => unreachable!("handled above"),
        };
        Some(Chunks::Two([first, second], 0))
    }

    /// Reads a checked logical range without materializing. Leaves `out` alone on failure.
    pub fn read_exact_at(&self, offset: u64, out: &mut [u8]) -> bool {
        let Some(chunks) = self.chunks(offset, out.len() as u64) else {
            return false;
        };
        let mut at = 0;
        for bytes in chunks {
            out[at..at + bytes.len()].copy_from_slice(bytes);
            at += bytes.len();
        }
        true
    }

    pub fn len(&self) -> u64 {
        match &self.backing {
            Backing::Contiguous(bytes) => bytes.len() as u64,
            Backing::Segmented(parts) => parts.len as u64,
            Backing::Ranged(_, range) => range.len() as u64,
            Backing::RangedPair(pair) => pair.len() as u64,
            Backing::Rope(rope) => rope.len as u64,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn sha256(&self) -> [u8; 32] {
        self.sha
    }
    /// A source label, never a live physical-store identity or authorization.
    pub fn provenance(&self) -> &str {
        &self.provenance
    }
    pub fn reader(&self) -> Cursor<&[u8]> {
        Cursor::new(self.bytes())
    }
    pub fn same_allocation(&self, other: &Self) -> bool {
        match (&self.backing, &other.backing) {
            (Backing::Contiguous(a), Backing::Contiguous(b)) => Arc::ptr_eq(a, b),
            (Backing::Segmented(a), Backing::Segmented(b)) => Arc::ptr_eq(a, b),
            (Backing::Ranged(a, ra), Backing::Ranged(b, rb)) => a.same(b) && ra == rb,
            (Backing::RangedPair(a), Backing::RangedPair(b)) => Arc::ptr_eq(a, b),
            (Backing::Rope(a), Backing::Rope(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    pub(crate) fn suffix(&self) -> Option<&Arc<[u8]>> {
        match &self.backing {
            Backing::Contiguous(_) | Backing::Ranged(..) | Backing::RangedPair(_) | Backing::Rope(_) => None,
            Backing::Segmented(parts) => Some(&parts.suffix),
        }
    }

    /// loadperf Report 88: returns `(arc, start, len)` when `offset..offset+len` lies wholly
    /// inside one shared `Arc<[u8]>` segment (e.g. a segmented `grass-runtime` 56 MiB atlas suffix).
    pub(crate) fn shared_arc_slice(&self, offset: u64, len: u64) -> Option<(Arc<[u8]>, usize, usize)> {
        let off = usize::try_from(offset).ok()?;
        let n = usize::try_from(len).ok()?;
        match &self.backing {
            Backing::Segmented(parts) => {
                let p = parts.prefix.len();
                if off >= p && off.checked_add(n)? <= parts.len {
                    Some((Arc::clone(&parts.suffix), off - p, n))
                } else {
                    None
                }
            }
            Backing::Contiguous(bytes) if off.checked_add(n)? <= bytes.len() => Some((Arc::clone(bytes), off, n)),
            _ => None,
        }
    }

    /// Extra contiguous bytes retained solely for the compatibility accessors.
    pub fn materialized_bytes(&self) -> u64 {
        match &self.backing {
            Backing::Contiguous(_) | Backing::Ranged(..) => 0,
            Backing::RangedPair(pair) => pair.contiguous.get().map_or(0, |bytes| bytes.len() as u64),
            Backing::Segmented(parts) => parts.contiguous.get().map_or(0, |bytes| bytes.len() as u64),
            Backing::Rope(rope) => rope.contiguous.get().map_or(0, |bytes| bytes.len() as u64),
        }
    }
}

#[cfg(test)]
thread_local! {
    /// deps 1209 loadhash test probe: bytes this thread's [`Snapshot::from_rope`] hashed.
    pub(crate) static ROPE_HASHED_TEST: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    pub(crate) static GRASS_COMPOSITE_TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

static SUFFIX_SHA_HASHES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// loadperf Report 86: the composite identity of a segmented packet from its span lengths and
/// span SHA-256 digests (`d2rvs/grass-seg/v1`).
fn composite_segment_sha(prefix_len: usize, prefix_sha: &[u8; 32], suffix_len: usize, suffix_sha: &[u8; 32]) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(b"d2rvs/grass-seg1204/v1\0");
    digest.update((prefix_len as u64).to_le_bytes());
    digest.update(prefix_sha);
    digest.update((suffix_len as u64).to_le_bytes());
    digest.update(suffix_sha);
    digest.finalize().into()
}

/// The memo cell of one immutable shared suffix allocation.
/// Keyed by live `Weak<[u8]>` pointer identity (`Arc::ptr_eq` after upgrade — ABA-safe and leak-free).
fn suffix_cell(suffix: &Arc<[u8]>) -> Arc<OnceLock<[u8; 32]>> {
    type Entry = (std::sync::Weak<[u8]>, Arc<OnceLock<[u8; 32]>>);
    static CACHE: OnceLock<std::sync::Mutex<Vec<Entry>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| std::sync::Mutex::new(Vec::new()));
    let mut g = cache.lock().unwrap_or_else(|p| p.into_inner());
    g.retain(|(w, _)| w.strong_count() > 0);
    if let Some((_, c)) = g.iter().find(|(w, _)| w.upgrade().is_some_and(|a| Arc::ptr_eq(&a, suffix))) {
        Arc::clone(c)
    } else {
        let c = Arc::new(OnceLock::new());
        g.push((Arc::downgrade(suffix), Arc::clone(&c)));
        c
    }
}

/// Singleflight memoized SHA-256 of an immutable shared `Arc<[u8]>` segment suffix.
pub(crate) fn memoized_suffix_sha(suffix: &Arc<[u8]>) -> [u8; 32] {
    *suffix_cell(suffix).get_or_init(|| {
        SUFFIX_SHA_HASHES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Sha256::digest(suffix).into()
    })
}

/// Records a build-time SHA-256 of this suffix allocation's bytes (read back from
/// the stage manifest), so [`memoized_suffix_sha`] of it costs no hash. A digest already
/// memoized for the allocation is kept.
fn seed_suffix_sha(suffix: &Arc<[u8]>, sha: [u8; 32]) {
    let _ = suffix_cell(suffix).set(sha);
}

#[cfg(test)]
mod segmented_snapshot_tests {
    use super::*;
    use std::io::{Read, Seek, SeekFrom};

    #[test]
    fn segmented_snapshot_reads_checked_ranges_and_uses_one_compatibility_allocation() {
        let prefix: Arc<[u8]> = Arc::from(&b"abcdef"[..]);
        let suffix: Arc<[u8]> = Arc::from(&b"ghijk"[..]);
        let snap = Snapshot::from_segments("test", prefix, suffix, 11).unwrap();
        assert_eq!(snap.len(), 11);
        assert_eq!(snap.sha256(), <[u8; 32]>::from(Sha256::digest(b"abcdefghijk")));
        assert_eq!(snap.chunks(4, 5).unwrap().collect::<Vec<_>>(), [&b"ef"[..], &b"ghi"[..]]);
        assert_eq!(snap.chunks(11, 0).unwrap().count(), 0);
        assert!(snap.chunks(12, 0).is_none());
        assert!(snap.chunks(6, u64::MAX).is_none());
        let mut out = [0; 5];
        assert!(snap.read_exact_at(4, &mut out));
        assert_eq!(&out, b"efghi");
        assert!(!snap.read_exact_at(7, &mut out));
        assert_eq!(&out, b"efghi", "a refused read must leave the output alone");
        assert_eq!(snap.materialized_bytes(), 0);

        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..4).map(|_| scope.spawn(|| {
                let clone = snap.clone();
                let mut reader = clone.reader();
                assert_eq!(reader.seek(SeekFrom::End(-6)).unwrap(), 5);
                let mut tail = [0; 6];
                reader.read_exact(&mut tail).unwrap();
                assert_eq!(&tail, b"fghijk");
                assert_eq!(reader.read(&mut tail).unwrap(), 0);
                assert!(reader.seek(SeekFrom::Start(12)).is_ok());
                assert_eq!(reader.read(&mut tail).unwrap(), 0);
                assert!(reader.seek(SeekFrom::Start(0)).is_ok());
                assert!(reader.seek(SeekFrom::Current(-1)).is_err());
                reader.into_inner().as_ptr() as usize
            })).collect();
            let first = handles.into_iter().map(|handle| handle.join().unwrap());
            assert!(first.into_iter().all(|ptr| ptr == snap.bytes().as_ptr() as usize));
        });
        assert_eq!(snap.materialized_bytes(), 11);
        assert!(snap.same_allocation(&snap.clone()));
    }

    #[test]
    fn segmented_snapshot_checks_bound_before_admission() {
        let prefix: Arc<[u8]> = Arc::from(&b"ab"[..]);
        let suffix: Arc<[u8]> = Arc::from(&b"cd"[..]);
        assert!(matches!(Snapshot::from_segments("test", prefix, suffix, 3),
            Err(Error::Snapshot { got: 4, bound: 3, .. })));
    }

    /// loadperf Report 86: composite segmented identity hashes a shared immutable suffix once
    /// across N windows, remains sensitive to prefix and suffix changes, and preserves full bytes.
    #[test]
    fn grass_composite_sha_memoizes_shared_suffix() {
        let suffix: Arc<[u8]> = Arc::from(vec![0xA5u8; 4096]);
        let p1: Arc<[u8]> = Arc::from(&b"window-1-prefix"[..]);
        let p2: Arc<[u8]> = Arc::from(&b"window-2-prefix"[..]);
        let suffix_other: Arc<[u8]> = Arc::from(vec![0x5Au8; 4096]);
        GRASS_COMPOSITE_TEST.with(|c| c.set(true));
        let before = SUFFIX_SHA_HASHES.load(std::sync::atomic::Ordering::Relaxed);
        let s1a = Snapshot::from_segments("w1", p1.clone(), suffix.clone(), 1 << 20).unwrap();
        let s1b = Snapshot::from_segments("w1", p1.clone(), suffix.clone(), 1 << 20).unwrap();
        let s2 = Snapshot::from_segments("w2", p2.clone(), suffix.clone(), 1 << 20).unwrap();
        let after_shared = SUFFIX_SHA_HASHES.load(std::sync::atomic::Ordering::Relaxed);
        let s3 = Snapshot::from_segments("w3", p1.clone(), suffix_other, 1 << 20).unwrap();
        GRASS_COMPOSITE_TEST.with(|c| c.set(false));

        assert_eq!(after_shared - before, 1, "shared suffix must be hashed exactly once across 3 windows");
        assert_eq!(s1a.sha256(), s1b.sha256(), "identical prefix+suffix must match");
        assert_ne!(s1a.sha256(), s2.sha256(), "different prefix must change identity");
        assert_ne!(s1a.sha256(), s3.sha256(), "different suffix must change identity");
        assert_eq!(s1a.len(), (p1.len() + suffix.len()) as u64);
        assert_eq!(&s1a.bytes()[..p1.len()], &p1[..]);
        assert_eq!(&s1a.bytes()[p1.len()..], &suffix[..]);
    }

    /// Span digests stored at
    /// build time give the same composite identity as hashing the spans, hash neither span, and seed
    /// the suffix memo so a later admission of the same suffix allocation hashes nothing. The load
    /// path never hashes: with the switch off it still forms the composite identity, an empty suffix
    /// takes the prefix digest, and wrong digests are accepted as given (no integrity check).
    #[test]
    fn stored_span_digests_give_the_composite_identity_without_hashing() {
        let sha = |b: &[u8]| <[u8; 32]>::from(Sha256::digest(b));
        let suffix: Arc<[u8]> = Arc::from(vec![0x3Cu8; 8192]);
        let prefix: Arc<[u8]> = Arc::from(&b"stored-prefix"[..]);
        GRASS_COMPOSITE_TEST.with(|c| c.set(true));
        let stored = Snapshot::from_segments_hashed("s", prefix.clone(), suffix.clone(), sha(&prefix), sha(&suffix), 1 << 20).unwrap();
        // The memo cell of this allocation holds the stored digest (set, not computed: a computed
        // digest would also count in SUFFIX_SHA_HASHES, which other test threads share).
        assert_eq!(suffix_cell(&suffix).get().copied(), Some(sha(&suffix)), "the stored suffix digest seeds the memo");
        let again = Snapshot::from_segments("t", Arc::from(&b"other-prefix"[..]), suffix.clone(), 1 << 20).unwrap();
        let copy: Arc<[u8]> = suffix.to_vec().into();
        let hashed = Snapshot::from_segments("u", prefix.clone(), copy, 1 << 20).unwrap();
        GRASS_COMPOSITE_TEST.with(|c| c.set(false));
        assert_eq!(stored.sha256(), hashed.sha256(), "same composite identity as hashing both spans");
        assert_ne!(again.sha256(), stored.sha256());
        assert_eq!((stored.len(), stored.materialized_bytes()), ((prefix.len() + suffix.len()) as u64, 0));
        assert!(Snapshot::from_segments_hashed("b", prefix.clone(), suffix.clone(), sha(&prefix), sha(&suffix), 64).is_err());
        // Switch off (whole-stream identity for generated packets): the load path still forms the
        // composite identity from the stored digests, reading neither span.
        let off_suffix: Arc<[u8]> = Arc::from(vec![0x3Du8; 4096]);
        let off = Snapshot::from_segments_hashed("w", prefix.clone(), off_suffix.clone(), sha(&prefix), [7; 32], 1 << 20).unwrap();
        assert_eq!(off.sha256(), composite_segment_sha(prefix.len(), &sha(&prefix), off_suffix.len(), &[7; 32]));
        assert_eq!(suffix_cell(&off_suffix).get().copied(), Some([7; 32]), "a wrong digest is taken as given");
        assert_eq!(&off.bytes()[prefix.len()..], &off_suffix[..]);
        // An empty suffix takes the prefix digest: the identity from_segments gives (whole stream).
        let empty: Arc<[u8]> = Arc::from(&b""[..]);
        let one = Snapshot::from_segments_hashed("e", prefix.clone(), empty.clone(), sha(&prefix), [0; 32], 1 << 20).unwrap();
        assert_eq!(one.sha256(), Snapshot::from_segments("f", prefix.clone(), empty, 1 << 20).unwrap().sha256());
        // No integrity check in any build: a wrong digest becomes the content address.
        assert_eq!(Snapshot::hashed_in_process("h", prefix.clone(), [9; 32], 1 << 20).unwrap().sha256(), [9; 32]);
    }
}

#[cfg(test)]
mod ranged_snapshot_tests {
    use super::*;

    struct File(Vec<u8>);
    impl AsRef<[u8]> for File {
        fn as_ref(&self) -> &[u8] {
            &self.0
        }
    }

    /// perfb PF3: a ranged snapshot reads its range of the owner without a copy, compares
    /// allocations by owner and range, and refuses a range outside its owner or above the bound.
    #[test]
    fn ranged_snapshot_borrows_its_owner_range() {
        let all: Arc<[u8]> = (0..64u8).collect();
        let sha = |b: &[u8]| <[u8; 32]>::from(Sha256::digest(b));
        let snap = Snapshot::hashed_in_process_range("t", SharedOwner::Bytes(all.clone()), 8..40, sha(&all[8..40]), 64).unwrap();
        assert_eq!(snap.len(), 32);
        assert_eq!(snap.bytes(), &all[8..40]);
        assert_eq!(snap.bytes().as_ptr(), all[8..].as_ptr());
        assert_eq!(snap.chunks(4, 6).unwrap().collect::<Vec<_>>(), [&all[12..18]]);
        assert!(snap.chunks(30, 3).is_none());
        let mut out = [0; 4];
        assert!(snap.read_exact_at(28, &mut out));
        assert_eq!(&out, &all[36..40]);
        assert_eq!((snap.materialized_bytes(), snap.suffix().is_none()), (0, true));
        let same = Snapshot::hashed_in_process_range("u", SharedOwner::Bytes(all.clone()), 8..40, snap.sha256(), 64).unwrap();
        let other = Snapshot::hashed_in_process_range("u", SharedOwner::Bytes(all.clone()), 8..24, sha(&all[8..24]), 64).unwrap();
        assert!(snap.same_allocation(&same) && !snap.same_allocation(&other));
        let copy = Snapshot::hashed_in_process("c", all[8..40].into(), snap.sha256(), 64).unwrap();
        assert!(!snap.same_allocation(&copy));
        assert_eq!(copy.bytes(), snap.bytes());

        let file: Arc<File> = Arc::new(File((100..164u8).collect()));
        let owner = SharedOwner::Owner(file.clone());
        let a = Snapshot::hashed_in_process_range("f", owner.clone(), 0..64, sha(&file.0), 64).unwrap();
        let b = Snapshot::hashed_in_process_range("f", SharedOwner::Owner(file.clone()), 0..64, sha(&file.0), 64).unwrap();
        assert!(a.same_allocation(&b));
        assert_eq!(a.bytes().as_ptr(), file.0.as_ptr());
        drop(file);
        assert_eq!(a.bytes()[0], 100, "the snapshot keeps its owner alive");
        for (range, bound) in [(60..70, 64), (0..64, 63)] {
            assert!(Snapshot::hashed_in_process_range("bad", owner.clone(), range, [0; 32], bound).is_err());
        }
    }

    /// perfb PF3: a two-range snapshot reads both ranges in order without a copy (chunks and
    /// read_exact_at across the split), materializes once only for `bytes`, keeps both owners
    /// alive and refuses a range outside its owner or above the bound.
    #[test]
    fn ranged_pair_snapshot_borrows_two_owners() {
        let a: Arc<[u8]> = (0..40u8).collect();
        let b: Arc<[u8]> = (100..120u8).collect();
        let want = [&a[16..40], &b[16..20]].concat();
        let sha = <[u8; 32]>::from(Sha256::digest(&want));
        let parts = || [(SharedOwner::Bytes(a.clone()), 16..40), (SharedOwner::Bytes(b.clone()), 16..20)];
        let snap = Snapshot::hashed_in_process_ranges("p", parts(), sha, 64).unwrap();
        assert_eq!((snap.len(), snap.sha256(), snap.materialized_bytes()), (28, sha, 0));
        let all = snap.chunks(0, 28).unwrap().collect::<Vec<_>>();
        assert_eq!(all, [&a[16..40], &b[16..20]]);
        assert_eq!((all[0].as_ptr(), all[1].as_ptr()), (a[16..].as_ptr(), b[16..].as_ptr()));
        assert_eq!(snap.chunks(20, 6).unwrap().collect::<Vec<_>>(), [&a[36..40], &b[16..18]]);
        assert_eq!(snap.chunks(26, 2).unwrap().collect::<Vec<_>>(), [&b[18..20]]);
        assert!(snap.chunks(27, 2).is_none());
        let mut out = [0; 6];
        assert!(snap.read_exact_at(21, &mut out));
        assert_eq!(&out[..], &want[21..27]);
        assert_eq!(snap.materialized_bytes(), 0, "chunked reads do not materialize");
        let before = ranged_pair_materialized_bytes();
        assert_eq!(snap.bytes(), &want[..]);
        assert_eq!(snap.bytes().as_ptr(), snap.bytes().as_ptr(), "materialized once");
        assert_eq!(snap.materialized_bytes(), 28);
        assert!(ranged_pair_materialized_bytes() >= before + 28);
        let clone = snap.clone();
        let other = Snapshot::hashed_in_process_ranges("q", parts(), sha, 64).unwrap();
        assert!(snap.same_allocation(&clone) && !snap.same_allocation(&other) && snap.suffix().is_none());
        drop((a, b));
        let mut first = [0; 2];
        assert!(other.read_exact_at(0, &mut first) && first == [16, 17], "the snapshot keeps its owners alive");
        let c: Arc<[u8]> = vec![0; 8].into();
        for (range, bound) in [(4..9, 64), (0..8, 31)] {
            let bad = [(SharedOwner::Bytes(c.clone()), range), (SharedOwner::Bytes(c.clone()), 0..24)];
            assert!(Snapshot::hashed_in_process_ranges("bad", bad, [0; 32], bound).is_err());
        }
    }

    /// perfb PF3: a rope snapshot hashes, reads and chunks its pieces as the one stream they
    /// form, borrows every piece, and materializes only for a contiguous reader.
    #[test]
    fn rope_snapshot_reads_its_pieces_as_one_stream() {
        let a: Arc<[u8]> = (0..40u8).collect();
        let b: Arc<[u8]> = (100..130u8).collect();
        let pieces = vec![
            (SharedOwner::Bytes(a.clone()), 0..10),
            (SharedOwner::Bytes(b.clone()), 5..25),
            (SharedOwner::Bytes(a.clone()), 10..10),
            (SharedOwner::Bytes(a.clone()), 10..40),
        ];
        let expected: Vec<u8> = (0..10u8).chain(105..125).chain(10..40).collect();
        let rope = Snapshot::from_rope("rope", pieces, 1 << 20).unwrap();
        let flat = Snapshot::hashed_in_process("flat", expected.clone().into(), Sha256::digest(&expected).into(), 1 << 20).unwrap();
        assert_eq!((rope.len(), rope.sha256()), (60, flat.sha256()));
        for start in 0..=60u64 {
            for n in 0..=60 - start {
                let got: Vec<u8> = rope.chunks(start, n).unwrap().flatten().copied().collect();
                assert_eq!(got, &expected[start as usize..(start + n) as usize]);
                let mut out = vec![0; n as usize];
                assert!(rope.read_exact_at(start, &mut out));
                assert_eq!(out, got);
            }
        }
        assert!(rope.chunks(0, 61).is_none());
        let parts: Vec<&[u8]> = rope.chunks(5, 30).unwrap().collect();
        assert_eq!(parts.len(), 3);
        assert!(std::ptr::eq(parts[1].as_ptr(), b[5..].as_ptr()), "pieces are borrowed");
        assert_eq!(rope.materialized_bytes(), 0);
        let before = rope_materialized_bytes();
        assert_eq!(rope.bytes(), &expected[..]);
        assert_eq!(rope.materialized_bytes(), 60);
        assert!(rope_materialized_bytes() >= before + 60);
        assert!(rope.same_allocation(&rope.clone()) && !rope.same_allocation(&flat));
        assert!(Snapshot::from_rope("long", vec![(SharedOwner::Bytes(a.clone()), 0..41)], 1 << 20).is_err());
        assert!(Snapshot::from_rope("big", vec![(SharedOwner::Bytes(a), 0..40)], 39).is_err());
    }
}
