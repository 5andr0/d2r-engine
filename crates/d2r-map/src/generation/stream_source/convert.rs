//! Lossless texture-reference split of a produced BMMP2101 packet into thin bytes
//! (everything except texture subresource pixels) and typed texture payloads,
//! emitting `d2r-texture-packet/v1` metadata with the same assets, spans and
//! texture uses as the pinned offline converter (verified value-equal by the
//! 908 stream-source test on the 8 pinned windows). The walk follows the packet
//! grammar already parsed by `renderer_prep::packet`.
use super::{ContentStore, Result, content_label, hex, invalid};
use crate::{authority::AssetSpec, snapshot::Snapshot};
use crate::generation::window_packets::packet::{MeshIds, PacketSpans, ThinRope};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicU64, Ordering};

/// perfb PF3: an admitted texture payload borrows the packet's source allocation (the
/// catalogue's texture file, or a restored stage arena) when its levels lie there back to back,
/// instead of a second copy. `D2R_PAYLOAD_SHARE=0` copies every payload, as before.
pub fn payload_share_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = payload_share_switch(std::env::var("D2R_PAYLOAD_SHARE").ok().as_deref());
        println!("906 PAYLOADSHARE texture payloads borrow their source allocation: {} (D2R_PAYLOAD_SHARE=0 off)", if on { "ON" } else { "OFF" });
        on
    })
}
pub(crate) fn payload_share_switch(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}
/// perfb PF3: a payload whose levels lie in two allocations (a ring output's two levels) borrows
/// both ranges. `D2R_PAYLOAD_SHARE_PAIRS=0` copies such payloads, as with one-range sharing only.
pub fn payload_share_pairs_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = payload_share_switch(std::env::var("D2R_PAYLOAD_SHARE_PAIRS").ok().as_deref());
        println!("906 PAYLOADSHARE two-allocation payloads (ring outputs) borrow both ranges: {} (D2R_PAYLOAD_SHARE_PAIRS=0 off)", if on { "ON" } else { "OFF" });
        on
    })
}
fn payload_share_stats_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_PAYLOAD_SHARE_STATS").is_ok_and(|v| v.trim() == "1"))
}
/// Payloads admitted from span packets since start: `[shared count, shared bytes, copied count, copied bytes]`.
/// The fifth count: shared payloads borrowing two ranges (ring outputs).
static SHARE_STATS: [AtomicU64; 5] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];
pub fn payload_share_stats() -> [u64; 5] {
    SHARE_STATS.each_ref().map(|n| n.load(Ordering::Relaxed))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PacketKind {
    /// Bank packet (model vertex stride 20, `Profile::SourceBank`).
    Bank,
    /// Foliage packet (model vertex stride 24, `Profile::SourceFoliage`).
    Foliage,
}
impl PacketKind {
    fn model_stride(self) -> u64 {
        match self {
            Self::Bank => 20,
            Self::Foliage => 24,
        }
    }
}

/// Output of [`convert_packet`]. `payloads` lists every declared asset with its
/// admitted bytes, or `None` when the caller already retains that payload.
pub struct ConvertedPacket {
    pub metadata: Value,
    pub thin: Snapshot,
    pub payloads: Vec<([u8; 32], Option<Snapshot>)>,
    /// The SHA-256 of
    /// `serde_json::to_vec(&metadata)` when the split took stored stage digests (computed at cache
    /// build time); admission names `packet.json` by it instead of hashing the JSON. `None` otherwise.
    pub(crate) metadata_sha: Option<[u8; 32]>,
}

/// perfb PF3: the bytes [`split`] walks: a contiguous logical packet, or a span packet's thin
/// (one allocation, or the pieces of a borrowing thin).
#[derive(Clone, Copy)]
enum Src<'a> {
    Flat(&'a [u8]),
    Thin(&'a ThinRope),
}
impl<'a> Src<'a> {
    fn of(thin: &'a ThinRope) -> Self {
        thin.contiguous_bytes().map_or(Self::Thin(thin), |b| Self::Flat(b))
    }
    fn len(&self) -> usize {
        match self {
            Self::Flat(b) => b.len(),
            Self::Thin(t) => t.len(),
        }
    }
    /// `N` bytes at `at` (within bounds: checked by `Walk::take`).
    fn read<const N: usize>(&self, at: usize) -> [u8; N] {
        match self {
            Self::Flat(b) => b[at..at + N].try_into().unwrap(),
            Self::Thin(t) => {
                let mut out = [0; N];
                assert!(t.read(at, &mut out), "thin read within bounds");
                out
            }
        }
    }
    /// deps 1209 loadhash: feeds bytes `from..to` (within bounds) to `hash`, piece by piece.
    fn feed(&self, from: usize, to: usize, hash: &mut Sha256) {
        match self {
            Self::Flat(b) => hash.update(&b[from..to]),
            Self::Thin(t) => {
                for bytes in t.range(from, to) {
                    hash.update(bytes);
                }
            }
        }
    }
}

struct Walk<'a> {
    b: Src<'a>,
    at: u64, // position in the contiguous input or the thin buffer
    spans: Option<&'a PacketSpans>,
    level: usize,
    external_bytes: u64,
}
impl<'a> Walk<'a> {
    fn logical_at(&self) -> u64 {
        self.at + self.external_bytes
    }

    fn pixel(&mut self, len: u64) -> Result<(u64, &'a [u8])> {
        let logical = self.logical_at();
        let bytes = match self.spans {
            Some(_) if len == 0 => &[][..],
            Some(packet) => {
                let (at, bytes) = packet.level(self.level)
                    .ok_or(crate::encoded::Error::Invalid("missing emitted level"))?;
                if at as u64 != self.at || bytes.len() as u64 != len {
                    return invalid("emitted level disagrees with packet grammar");
                }
                self.level += 1;
                self.external_bytes += len;
                bytes
            }
            None => {
                let at = self.take(len)? as usize;
                match self.b {
                    Src::Flat(b) => &b[at..self.at as usize],
                    Src::Thin(_) => return invalid("pixel bytes of a thin without its packet"),
                }
            }
        };
        Ok((logical, bytes))
    }

    fn take(&mut self, n: u64) -> Result<u64> {
        let start = self.at;
        let end = start.checked_add(n).filter(|e| *e <= self.b.len() as u64);
        self.at = end.ok_or(crate::encoded::Error::Invalid("packet grammar bounds"))?;
        Ok(start)
    }
    fn u32(&mut self) -> Result<u32> {
        let i = self.take(4)? as usize;
        Ok(u32::from_le_bytes(self.b.read(i)))
    }
    fn u64(&mut self) -> Result<u64> {
        let i = self.take(8)? as usize;
        Ok(u64::from_le_bytes(self.b.read(i)))
    }
}
struct Use<'a> {
    header_at: u64,
    header: [u32; 8],
    subresources: Vec<(u64, &'a [u8])>,
    /// Index of the first emitted level of this use in a span packet.
    first_level: Option<usize>,
}
fn mesh(w: &mut Walk, stride: u64, nv: u32, ni: u32) -> Result<()> {
    if nv == 0 || nv > 4_000_000 || ni > 12_000_000 || ni % 3 != 0 {
        return invalid("packet geometry counts");
    }
    w.take(28 * 1536)?;
    w.take(u64::from(nv) * stride)?;
    w.take(u64::from(ni) * 4)?;
    Ok(())
}
fn textures<'a>(w: &mut Walk<'a>, uses: &mut Vec<Use<'a>>) -> Result<()> {
    let count = w.u32()?;
    if count > 128 {
        return invalid("texture binding count");
    }
    for _ in 0..count {
        let header_at = w.logical_at();
        let mut header = [0u32; 8];
        for h in &mut header {
            *h = w.u32()?;
        }
        if header[2] == 0 {
            continue;
        }
        let n = if header[2] == 3 { u64::from(header[6]) } else { u64::from(header[5]) * u64::from(header[6]) };
        if n == 0 || n > 3584 {
            return invalid("texture subresource count");
        }
        let mut subresources = Vec::new();
        let first_level = w.spans.map(|_| w.level);
        for _ in 0..n {
            let len = w.u64()?;
            subresources.push(w.pixel(len)?);
        }
        uses.push(Use { header_at, header, subresources, first_level });
    }
    Ok(())
}
fn view_dimension(kind: u32, layers: u32) -> &'static str {
    match kind {
        6 => "cube",
        3 => "texture3d",
        _ if layers > 1 => "texture2darray",
        _ => "texture2d",
    }
}

/// Gather a texture's source levels in subresource order into its admitted allocation.
fn gather(spans: &[(u64, &[u8])]) -> std::sync::Arc<[u8]> {
    let total: usize = spans.iter().map(|s| s.1.len()).sum();
    let mut out = std::sync::Arc::<[u8]>::new_uninit_slice(total);
    let dst = std::sync::Arc::get_mut(&mut out).expect("new allocation is unique");
    let mut at = 0;
    for &(_, src) in spans {
        let d = &mut dst[at..at + src.len()];
        // SAFETY: `d` and `src` have the same length and do not overlap (`src` borrows the
        // packet, `d` the new allocation); `u8` and `MaybeUninit<u8>` have the same layout.
        unsafe { std::ptr::copy_nonoverlapping(src.as_ptr(), d.as_mut_ptr().cast::<u8>(), src.len()) };
        at += src.len();
    }
    assert_eq!(at, total, "payload spans fill the allocation");
    // SAFETY: the spans wrote every byte `0..total` (asserted above).
    unsafe { out.assume_init() }
}

/// The payload SHA-256 of a texture use is taken from a memo when the same bytes
/// were hashed before: one range of a live shared source owner (a catalogue texture file, shared
/// by every window that draws it) process wide, any other use by the addresses of its
/// subresources within the packet being split. The SHA is the one the hash would give (same
/// immutable bytes), so the metadata, payloads and row are unchanged.
/// `D2R_PAYLOAD_SHA_MEMO=0` hashes every use, as before.
pub fn payload_sha_memo_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = payload_share_switch(std::env::var("D2R_PAYLOAD_SHA_MEMO").ok().as_deref());
        println!("906 LOADPERF texture payload SHA memo: {} (D2R_PAYLOAD_SHA_MEMO=0 off)", if on { "ON" } else { "OFF" });
        on
    })
}
/// Bytes hashed for payload SHAs and bytes whose SHA came from the memo, since process start.
pub fn payload_sha_memo_stats() -> [u64; 2] {
    [PAYLOAD_HASHED.load(Ordering::Relaxed), PAYLOAD_MEMOISED.load(Ordering::Relaxed)]
}
static PAYLOAD_HASHED: AtomicU64 = AtomicU64::new(0);
static PAYLOAD_MEMOISED: AtomicU64 = AtomicU64::new(0);
/// Counts payload bytes hashed by the calling thread (a split counts its hash workers' bytes itself).
fn count_payload_hashed(bytes: u64) {
    PAYLOAD_HASHED.fetch_add(bytes, Ordering::Relaxed);
    #[cfg(test)]
    THREAD_PAYLOAD_STATS.with(|c| c.set([c.get()[0] + bytes, c.get()[1]]));
}
/// Counts payload bytes whose SHA the calling thread took from a memo or a single-flight gate.
fn count_payload_memoised(bytes: u64) {
    PAYLOAD_MEMOISED.fetch_add(bytes, Ordering::Relaxed);
    #[cfg(test)]
    THREAD_PAYLOAD_STATS.with(|c| c.set([c.get()[0], c.get()[1] + bytes]));
}
#[cfg(test)]
thread_local! {
    static THREAD_PAYLOAD_STATS: std::cell::Cell<[u64; 2]> = const { std::cell::Cell::new([0; 2]) };
}
/// [`payload_sha_memo_stats`] of the calling thread only. The process counters also take the payloads that other
/// tests of the same binary hash on their own threads at the same time, so a count check reads these.
#[cfg(test)]
fn thread_payload_sha_memo_stats() -> [u64; 2] {
    THREAD_PAYLOAD_STATS.with(|c| c.get())
}
static PAYLOAD_TEX_CACHE: AtomicU64 = AtomicU64::new(0);
enum WeakSharedOwner {
    Bytes(std::sync::Weak<[u8]>),
    Owner(std::sync::Weak<dyn AsRef<[u8]> + Send + Sync>),
}
impl WeakSharedOwner {
    fn is_alive(&self) -> bool {
        match self {
            Self::Bytes(w) => w.strong_count() != 0,
            Self::Owner(w) => w.strong_count() != 0,
        }
    }
}
fn shared_owner_key_weak(
    owner: &crate::snapshot::SharedOwner,
    range: &std::ops::Range<usize>,
) -> ((usize, usize, usize), WeakSharedOwner) {
    match owner {
        crate::snapshot::SharedOwner::Bytes(b) => (
            (std::sync::Arc::as_ptr(b) as *const u8 as usize, range.start, range.end),
            WeakSharedOwner::Bytes(std::sync::Arc::downgrade(b)),
        ),
        crate::snapshot::SharedOwner::Owner(o) => (
            (std::sync::Arc::as_ptr(o) as *const () as usize, range.start, range.end),
            WeakSharedOwner::Owner(std::sync::Arc::downgrade(o)),
        ),
    }
}
/// (owner allocation address, range start, range end) -> (the owner, kept weakly so its address is
/// not reused while the entry exists; payload SHA-256 of that range).
type OwnerMemo = std::collections::HashMap<(usize, usize, usize), (WeakSharedOwner, [u8; 32])>;
static OWNER_MEMO: std::sync::Mutex<Option<OwnerMemo>> = std::sync::Mutex::new(None);
const OWNER_MEMO_SWEEP: usize = 16384;

/// loadperf Report 74: extend SHA-256 memoisation in `split()` to sub-ranges of `base.globals`
/// (`SharedOwner::Bytes` < 7/8 of its container) and multi-run payloads (2-run ring outputs `[u4,u6]`,
/// `[u5,u7]` and non-contiguous multi-level textures) using weak references swept on misses
/// and, for multi-run entries, after deferred releases. `D2R_SPLIT_MEMO_ALL=0`: 1-run 7/8-gated only.
pub fn split_memo_all_on() -> bool {
    #[cfg(test)]
    {
        SPLIT_MEMO_ALL_TEST.with(|c| c.get())
    }
    #[cfg(not(test))]
    {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| payload_share_switch(std::env::var("D2R_SPLIT_MEMO_ALL").ok().as_deref()))
    }
}
#[cfg(test)]
thread_local! {
    static SPLIT_MEMO_ALL_TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// Single-flight gate for concurrent `split()` threads racing on the same `base.globals` slice
/// or 2-run `[u4, u6]`/`[u5, u7]` ring output (Bank vs Foliage, or parallel seed windows).
struct ShaGate {
    state: std::sync::Mutex<Option<[u8; 32]>>,
    cv: std::sync::Condvar,
}
impl ShaGate {
    fn new() -> Self {
        Self { state: std::sync::Mutex::new(None), cv: std::sync::Condvar::new() }
    }
    fn complete(&self, sha: [u8; 32]) {
        if let Ok(mut g) = self.state.lock() {
            *g = Some(sha);
            self.cv.notify_all();
        }
    }
    fn wait(&self) -> [u8; 32] {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(sha) = *g {
                return sha;
            }
            g = self.cv.wait(g).unwrap_or_else(|e| e.into_inner());
        }
    }
}
enum MemoSlot {
    Ready([u8; 32]),
    InFlight(std::sync::Arc<ShaGate>),
}
enum ClaimResult {
    Ready([u8; 32]),
    Wait(std::sync::Arc<ShaGate>),
    Claimed(std::sync::Arc<ShaGate>),
}

type MultiOwnerKey = Vec<(usize, usize, usize)>;
type BytesOwnerMemo = std::collections::HashMap<(usize, usize, usize), (WeakSharedOwner, MemoSlot)>;
type MultiOwnerMemo = std::collections::HashMap<MultiOwnerKey, (Vec<WeakSharedOwner>, MemoSlot)>;
static BYTES_OWNER_MEMO: std::sync::Mutex<Option<BytesOwnerMemo>> = std::sync::Mutex::new(None);
static MULTI_OWNER_MEMO: std::sync::Mutex<Option<MultiOwnerMemo>> = std::sync::Mutex::new(None);
const BYTES_MEMO_CAP: usize = 512;

fn bytes_memo_claim(map: &mut BytesOwnerMemo, key: (usize, usize, usize), weak: WeakSharedOwner) -> ClaimResult {
    if let Some((w, slot)) = map.get(&key) {
        if w.is_alive() {
            return match slot {
                MemoSlot::Ready(sha) => ClaimResult::Ready(*sha),
                MemoSlot::InFlight(g) => ClaimResult::Wait(g.clone()),
            };
        }
    }
    map.retain(|_, (w, s)| matches!(s, MemoSlot::InFlight(_)) || w.is_alive());
    if map.len() >= BYTES_MEMO_CAP {
        map.retain(|_, (_, s)| matches!(s, MemoSlot::InFlight(_)));
    }
    let gate = std::sync::Arc::new(ShaGate::new());
    map.insert(key, (weak, MemoSlot::InFlight(gate.clone())));
    ClaimResult::Claimed(gate)
}
fn bytes_memo_publish(key: (usize, usize, usize), weak: WeakSharedOwner, gate: &ShaGate, sha: [u8; 32]) {
    if let Ok(mut guard) = BYTES_OWNER_MEMO.lock() {
        let map = guard.get_or_insert_with(Default::default);
        map.insert(key, (weak, MemoSlot::Ready(sha)));
    }
    gate.complete(sha);
}
fn dead_multi_ready(owners: &[WeakSharedOwner], slot: &MemoSlot) -> bool {
    matches!(slot, MemoSlot::Ready(_)) && !owners.iter().all(WeakSharedOwner::is_alive)
}

fn multi_memo_claim(map: &mut MultiOwnerMemo, key: MultiOwnerKey, weaks: Vec<WeakSharedOwner>) -> ClaimResult {
    if let Some((ws, slot)) = map.get(&key) {
        if ws.iter().all(WeakSharedOwner::is_alive) {
            return match slot {
                MemoSlot::Ready(sha) => ClaimResult::Ready(*sha),
                MemoSlot::InFlight(g) => ClaimResult::Wait(g.clone()),
            };
        }
    }
    map.retain(|_, (ws, s)| !dead_multi_ready(ws, s));
    if map.len() >= BYTES_MEMO_CAP {
        map.retain(|_, (_, s)| matches!(s, MemoSlot::InFlight(_)));
    }
    let gate = std::sync::Arc::new(ShaGate::new());
    map.insert(key, (weaks, MemoSlot::InFlight(gate.clone())));
    ClaimResult::Claimed(gate)
}
fn multi_memo_publish(key: MultiOwnerKey, weaks: Vec<WeakSharedOwner>, gate: &ShaGate, sha: [u8; 32]) {
    if let Ok(mut guard) = MULTI_OWNER_MEMO.lock() {
        let map = guard.get_or_insert_with(Default::default);
        map.insert(key, (weaks, MemoSlot::Ready(sha)));
    }
    gate.complete(sha);
}

/// Retire expired multi-run entries on the source release worker. A weak slice keeps
/// its inline allocation reserved even after its last strong owner leaves.
/// `D2R_SPLIT_MEMO_SWEEP=0` disables release sweeps. `D2R_SPLIT_MEMO_STATS=1`
/// enables diagnostics independently.
pub struct SplitMemoRelease {
    sweep: bool,
    stats: bool,
}

#[derive(Default)]
struct MultiMemoCounts {
    live_ready: usize,
    dead_ready: usize,
    in_flight: usize,
    removed: usize,
    truncated: bool,
    // (in flight, address) -> (slice length including header, has strong owners)
    planes: std::collections::HashMap<(bool, usize), (usize, bool)>,
}

impl SplitMemoRelease {
    pub fn from_env() -> Option<Self> {
        Self::from_switches(
            std::env::var("D2R_SPLIT_MEMO_SWEEP").ok().as_deref(),
            std::env::var("D2R_SPLIT_MEMO_STATS").ok().as_deref(),
        )
    }

    fn from_switches(sweep: Option<&str>, stats: Option<&str>) -> Option<Self> {
        let sweep = payload_share_switch(sweep);
        let stats = stats.is_some_and(|v| v.trim() == "1");
        (sweep || stats).then_some(Self { sweep, stats })
    }

    /// Returns whether another pass could catch a late pin drop or publication.
    pub fn after_release(&self) -> bool {
        self.after_release_in(&MULTI_OWNER_MEMO)
    }

    fn after_release_in(&self, memo: &std::sync::Mutex<Option<MultiOwnerMemo>>) -> bool {
        static REPORTS: AtomicU64 = AtomicU64::new(0);
        let report = self.stats && REPORTS.fetch_add(1, Ordering::Relaxed) < 96;
        if !self.sweep && !report {
            return false;
        }
        let counts = inspect_multi_memo(memo, self.sweep, report);
        if report {
            let mut sizes = std::collections::BTreeMap::<usize, [usize; 4]>::new();
            for ((flight, _), (len, live)) in counts.planes {
                sizes.entry(len).or_default()[2 * flight as usize + live as usize] += 1;
            }
            let omitted = sizes.len().saturating_sub(8);
            let bins: Vec<_> = sizes.into_iter().rev().take(8).collect();
            let [hashed, reused] = payload_sha_memo_stats();
            println!(
                "906 SPLITMEMO sweep={} live_ready={} dead_ready={} in_flight={} removed={} \
                 planes_by_len[ready_dead,ready_live,flight_dead,flight_live]={bins:?} \
                 truncated={} omitted_sizes={omitted} hashed={hashed} reused={reused}",
                self.sweep, counts.live_ready, counts.dead_ready, counts.in_flight, counts.removed, counts.truncated,
            );
        }
        counts.live_ready != 0 || counts.in_flight != 0
    }
}

fn inspect_multi_memo(
    memo: &std::sync::Mutex<Option<MultiOwnerMemo>>,
    sweep: bool,
    report: bool,
) -> MultiMemoCounts {
    let mut counts = MultiMemoCounts::default();
    let Ok(mut guard) = memo.lock() else { return counts };
    let Some(map) = guard.as_mut() else { return counts };
    let retired: Vec<_> = map.extract_if(|key, (owners, slot)| {
        let flight = matches!(slot, MemoSlot::InFlight(_));
        let dead = dead_multi_ready(owners, slot);
        if flight {
            counts.in_flight += 1;
        } else if dead {
            counts.dead_ready += 1;
        } else {
            counts.live_ready += 1;
        }
        if report && key.len() == 2 {
            for (&(addr, start, end), owner) in key.iter().zip(owners.iter()) {
                // Slice pointer metadata remains available without upgrading or reading the bytes.
                if let WeakSharedOwner::Bytes(w) = owner && start == 16 && end == w.as_ptr().len() {
                    // Pending claims can exceed the normal memo cap.
                    if counts.planes.len() >= 2 * BYTES_MEMO_CAP && !counts.planes.contains_key(&(flight, addr)) {
                        counts.truncated = true;
                        continue;
                    }
                    counts.planes.insert((flight, addr), (end, owner.is_alive()));
                }
            }
        }
        sweep && dead
    }).collect();
    drop(guard);
    counts.removed = retired.len();
    drop(retired);
    counts
}

#[cfg(test)]
fn bytes_memo_get(key: &(usize, usize, usize)) -> Option<[u8; 32]> {
    let guard = BYTES_OWNER_MEMO.lock().ok()?;
    let (w, slot) = guard.as_ref()?.get(key)?;
    if !w.is_alive() {
        return None;
    }
    match slot {
        MemoSlot::Ready(sha) => Some(*sha),
        MemoSlot::InFlight(_) => None,
    }
}
#[cfg(test)]
fn bytes_memo_insert(key: (usize, usize, usize), weak: WeakSharedOwner, sha: [u8; 32]) {
    if let Ok(mut guard) = BYTES_OWNER_MEMO.lock() {
        let map = guard.get_or_insert_with(Default::default);
        map.retain(|_, (w, s)| matches!(s, MemoSlot::InFlight(_)) || w.is_alive());
        if map.len() >= BYTES_MEMO_CAP {
            map.retain(|_, (_, s)| matches!(s, MemoSlot::InFlight(_)));
        }
        map.insert(key, (weak, MemoSlot::Ready(sha)));
    }
}

fn payload_sha(
    u: &Use,
    runs: Option<&[(crate::snapshot::SharedOwner, std::ops::Range<usize>)]>,
    local: &mut std::collections::HashMap<Vec<(usize, usize)>, [u8; 32]>,
    memo: bool,
) -> [u8; 32] {
    let total: u64 = u.subresources.iter().map(|s| s.1.len() as u64).sum();
    let hash = || -> [u8; 32] {
        let mut hash = Sha256::new();
        for (_, bytes) in &u.subresources {
            hash.update(bytes);
        }
        count_payload_hashed(total);
        hash.finalize().into()
    };
    if !memo {
        return hash();
    }
    let memo_all = split_memo_all_on();
    // One range of a shared owner (either `Owner` or `Bytes`): `shared_source` / `memo_source`
    // checked, address for address, that the subresources are exactly this range of immutable bytes.
    if let Some([(owner, range)]) = runs {
        let (key, weak) = shared_owner_key_weak(owner, range);
        if memo_all && matches!(owner, crate::snapshot::SharedOwner::Bytes(_)) {
            let claim = BYTES_OWNER_MEMO.lock().ok().map(|mut g| {
                let map = g.get_or_insert_with(Default::default);
                let (_, weak2) = shared_owner_key_weak(owner, range);
                bytes_memo_claim(map, key, weak2)
            });
            return match claim {
                Some(ClaimResult::Ready(sha)) => {
                    count_payload_memoised(total);
                    sha
                }
                Some(ClaimResult::Wait(gate)) => {
                    count_payload_memoised(total);
                    gate.wait()
                }
                Some(ClaimResult::Claimed(gate)) => {
                    let sha = hash();
                    bytes_memo_publish(key, weak, &gate, sha);
                    sha
                }
                None => hash(),
            };
        }
        if let Some(sha) = OWNER_MEMO.lock().ok().and_then(|m| m.as_ref().and_then(|m| m.get(&key).map(|e| e.1))) {
            count_payload_memoised(total);
            return sha;
        }
        let sha = hash();
        if let Ok(mut m) = OWNER_MEMO.lock() {
            let m = m.get_or_insert_with(Default::default);
            if m.len() >= OWNER_MEMO_SWEEP {
                m.retain(|_, e| e.0.is_alive());
            }
            m.insert(key, (weak, sha));
        }
        return sha;
    }
    if memo_all {
        if let Some(multi) = runs.filter(|r| r.len() >= 2) {
            let mut key = Vec::with_capacity(multi.len());
            let mut weaks = Vec::with_capacity(multi.len());
            let mut weaks2 = Vec::with_capacity(multi.len());
            for (owner, range) in multi {
                let (k, w) = shared_owner_key_weak(owner, range);
                let (_, w2) = shared_owner_key_weak(owner, range);
                key.push(k);
                weaks.push(w);
                weaks2.push(w2);
            }
            let claim = MULTI_OWNER_MEMO.lock().ok().map(|mut g| {
                let map = g.get_or_insert_with(Default::default);
                multi_memo_claim(map, key.clone(), weaks2)
            });
            return match claim {
                Some(ClaimResult::Ready(sha)) => {
                    count_payload_memoised(total);
                    sha
                }
                Some(ClaimResult::Wait(gate)) => {
                    count_payload_memoised(total);
                    gate.wait()
                }
                Some(ClaimResult::Claimed(gate)) => {
                    let sha = hash();
                    multi_memo_publish(key, weaks, &gate, sha);
                    sha
                }
                None => hash(),
            };
        }
    }
    // Within one split the borrowed subresource slices are immutable, so equal addresses and
    // lengths are equal bytes.
    let key: Vec<(usize, usize)> = u.subresources.iter().map(|s| (s.1.as_ptr() as usize, s.1.len())).collect();
    if let Some(sha) = local.get(&key) {
        count_payload_memoised(total);
        return *sha;
    }
    let sha = hash();
    local.insert(key, sha);
    sha
}

/// loadperf build 15: the payload SHA-256 of `range` of a shared source owner, computed ahead and left in the
/// owner memo, so that a later [`payload_sha`] of exactly that range of that owner takes it from there. Called
/// where a catalogue texture file is loaded (on the packet source threads, beside the window's terrain compute).
/// The split of the window's packets then walks their texture uses without hashing them: in the build-14 join
/// profile that hash was 0.65 of 1.16 CPU-seconds of the five seed windows' splits, on each window's own chain.
/// The SHA is the one the split computes (same immutable bytes); a range no split asks for costs its hash and
/// nothing else. `D2R_PAYLOAD_SHA_AHEAD=0`: hashed by the split, as before.
pub(crate) fn payload_sha_ahead(owner: &std::sync::Arc<dyn AsRef<[u8]> + Send + Sync>, range: std::ops::Range<usize>) {
    let _ = payload_sha_ahead_get(owner, range);
}

/// loadperf Report 72: registers a pre-verified persistent SHA-256 for `range` of `owner` in
/// `OWNER_MEMO` without hashing `bytes` on CPU.
pub(crate) fn payload_sha_insert(owner: &std::sync::Arc<dyn AsRef<[u8]> + Send + Sync>, range: std::ops::Range<usize>, sha: [u8; 32]) {
    if !payload_sha_memo_enabled() {
        return;
    }
    let Some(bytes) = (**owner).as_ref().get(range.clone()).filter(|b| !b.is_empty()) else { return };
    let key = (std::sync::Arc::as_ptr(owner) as *const () as usize, range.start, range.end);
    PAYLOAD_TEX_CACHE.fetch_add(bytes.len() as u64, Ordering::Relaxed);
    if let Ok(mut m) = OWNER_MEMO.lock() {
        let m = m.get_or_insert_with(Default::default);
        if m.len() >= OWNER_MEMO_SWEEP {
            m.retain(|_, e| e.0.is_alive());
        }
        m.insert(key, (WeakSharedOwner::Owner(std::sync::Arc::downgrade(owner)), sha));
    }
}

/// loadperf Report 72: [`payload_sha_ahead`] returning the computed SHA-256 so the caller
/// can persist it keyed by immutable CASC content key.
pub(crate) fn payload_sha_ahead_get(owner: &std::sync::Arc<dyn AsRef<[u8]> + Send + Sync>, range: std::ops::Range<usize>) -> Option<[u8; 32]> {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| payload_share_switch(std::env::var("D2R_PAYLOAD_SHA_AHEAD").ok().as_deref())) || !payload_sha_memo_enabled() {
        return None;
    }
    let bytes = (**owner).as_ref().get(range.clone()).filter(|b| !b.is_empty())?;
    let key = (std::sync::Arc::as_ptr(owner) as *const () as usize, range.start, range.end);
    if let Some(sha) = OWNER_MEMO.lock().ok().and_then(|m| m.as_ref().and_then(|m| m.get(&key).map(|e| e.1))) {
        return Some(sha);
    }
    let sha: [u8; 32] = Sha256::digest(bytes).into();
    count_payload_hashed(bytes.len() as u64);
    PAYLOAD_AHEAD.fetch_add(bytes.len() as u64, Ordering::Relaxed);
    if let Ok(mut m) = OWNER_MEMO.lock() {
        let m = m.get_or_insert_with(Default::default);
        if m.len() >= OWNER_MEMO_SWEEP {
            m.retain(|_, e| e.0.is_alive());
        }
        m.insert(key, (WeakSharedOwner::Owner(std::sync::Arc::downgrade(owner)), sha));
    }
    Some(sha)
}
/// Bytes whose payload SHA [`payload_sha_ahead`] computed, since process start.
pub fn payload_sha_ahead_bytes() -> u64 {
    PAYLOAD_AHEAD.load(Ordering::Relaxed)
}
/// Bytes whose payload SHA came from the persistent CASC texture SHA cache (`D2R_TEX_SHA_CACHE`), since process start.
pub fn payload_sha_tex_cache_bytes() -> u64 {
    PAYLOAD_TEX_CACHE.load(Ordering::Relaxed)
}
static PAYLOAD_AHEAD: AtomicU64 = AtomicU64::new(0);

fn verify_runs(
    runs: Vec<(crate::snapshot::SharedOwner, std::ops::Range<usize>)>,
    u: &Use,
) -> Option<Vec<(crate::snapshot::SharedOwner, std::ops::Range<usize>)>> {
    let mut spans = u.subresources.iter().map(|s| s.1).peekable();
    for (owner, range) in &runs {
        let run = &owner.all()[range.clone()];
        let end = run.as_ptr_range().end;
        let mut at = run.as_ptr();
        while !std::ptr::eq(at, end) {
            let bytes = spans.next()?;
            if !std::ptr::eq(at, bytes.as_ptr()) || bytes.len() > end as usize - at as usize {
                return None;
            }
            at = at.wrapping_add(bytes.len());
        }
    }
    spans.peek().is_none().then_some(runs)
}

/// perfb PF3: the source ranges a payload may borrow: the use's emitted levels form one
/// contiguous run, or two (a ring output's two levels, `PacketSpans::shared_runs`), and those
/// runs are, address for address and in order, the subresource spans the payload SHA was
/// computed over.
fn shared_source(packet: Option<&PacketSpans>, u: &Use) -> Option<Vec<(crate::snapshot::SharedOwner, std::ops::Range<usize>)>> {
    if u.subresources.is_empty() || u.subresources.iter().any(|s| s.1.is_empty()) {
        return None;
    }
    let runs = packet?.shared_runs(u.first_level?, u.subresources.len(), if payload_share_pairs_enabled() { 2 } else { 1 })?;
    verify_runs(runs, u)
}

/// loadperf Report 74: ungated source ranges for SHA-256 memoisation (covers `base.globals`
/// slices, 2-run ring outputs, and multi-run textures without changing payload borrowing).
fn memo_source(packet: Option<&PacketSpans>, u: &Use) -> Option<Vec<(crate::snapshot::SharedOwner, std::ops::Range<usize>)>> {
    if u.subresources.is_empty() || u.subresources.iter().any(|s| s.1.is_empty()) {
        return None;
    }
    let runs = packet?.memo_runs(u.first_level?, u.subresources.len(), 16)?;
    verify_runs(runs, u)
}

/// Splits `logical` (exact produced BMMP2101 bytes). `have(payload_sha)` reports
/// payloads the caller already retains so they are hashed but not copied.
pub fn convert_packet(
    logical: &Snapshot,
    kind: PacketKind,
    have: &dyn Fn(&[u8; 32]) -> bool,
) -> Result<ConvertedPacket> {
    convert_packet_with(logical, kind, have, None)
}
/// [`convert_packet`] of a packet whose ring slots 35/36 are GPU-resident (b3ring S1b):
/// their 0-byte levels become resident declarations (`bytes` 0) whose payload SHA is the ring
/// texture identity `resident[slot - 35]`. Any other 0-byte texture use is refused.
pub fn convert_packet_with(
    logical: &Snapshot,
    kind: PacketKind,
    have: &dyn Fn(&[u8; 32]) -> bool,
    resident: Option<[[u8; 32]; 2]>,
) -> Result<ConvertedPacket> {
    split(Src::Flat(logical.bytes()), None, logical.len(), Some(logical.sha256()), kind, have, resident, false, SplitMode::Live)
}

/// A window produced in this process names its logical packet by a composite
/// identity (`encoded::CompositeIdentity`: the thin SHA-256 and the ordered span list with
/// every payload SHA-256) instead of a SHA-256 over the whole logical stream, which hashed every
/// texture byte of every draw a second time at admission and a third time at validation. The
/// identity is a function of the logical bytes and the resident ring identities only.
/// `D2R_LOGICAL_SHA=bytes` keeps the whole-stream SHA-256. Unit tests of this crate keep the
/// whole-stream SHA unless they ask for the composite on their own thread.
/// deps 1209 loadhash (user decision 2026-12-09: no hashing of large data on load): the
/// whole-stream mode hashes every logical byte at admission and again in
/// `encoded::resolve_packet` (about 245-380 ms per Act), so it is a debug-build diagnostic only.
/// A release build ignores `D2R_LOGICAL_SHA=bytes` (and says so) and always uses the
/// composite identity.
pub fn composite_identity() -> bool {
    #[cfg(test)]
    {
        COMPOSITE_TEST.with(|c| c.get())
    }
    #[cfg(not(test))]
    {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| {
            let bytes = std::env::var("D2R_LOGICAL_SHA").ok().is_some_and(|v| v.trim() == "bytes");
            let on = !(bytes && cfg!(debug_assertions));
            if bytes && on {
                println!("906 LOADPERF D2R_LOGICAL_SHA=bytes ignored: the whole-stream SHA-256 identity is debug-build only (deps 1209 loadhash)");
            }
            println!("906 LOADPERF generated packet identity: {} (D2R_LOGICAL_SHA=bytes for the whole-stream SHA-256 in debug builds)", if on { "composite" } else { "whole-stream SHA-256" });
            on
        })
    }
}
#[cfg(test)]
thread_local! {
    pub(crate) static COMPOSITE_TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl PacketSpans {
    /// Admit the patched logical wire and reuse its thin allocation. Source levels
    /// stay owned by the packet, including when a concurrent release requires retry.
    pub fn convert(&self, kind: PacketKind, have: &dyn Fn(&[u8; 32]) -> bool) -> Result<ConvertedPacket> {
        self.convert_sharing(kind, have, payload_share_enabled())
    }
    /// [`Self::convert`] with the payload borrowing of perfb PF3 set explicitly.
    /// A packet restored from the Bestiary stage cache takes the digests stored at
    /// build time (the stage-cache load path: no hash); any other packet is a generation path.
    pub(crate) fn convert_sharing(&self, kind: PacketKind, have: &dyn Fn(&[u8; 32]) -> bool, share: bool) -> Result<ConvertedPacket> {
        if self.len() as u64 > crate::authority::MAX_BYTES {
            return invalid("logical packet exceeds admission bound");
        }
        if let Some(d) = stored_digests(Some(self), kind) {
            return self.split_stored(kind, have, share, d, false);
        }
        let mut hash = Sha256::new();
        for chunk in self.chunks() { hash.update(chunk); }
        split(Src::of(self.thin()), Some(self), self.len() as u64, Some(hash.finalize().into()), kind, have, self.resident, share, SplitMode::Live)
    }
    /// [`Self::convert`] of a window produced in this process. With `composite`
    /// ([`composite_identity`]) the logical packet is named by its composite identity and the
    /// whole stream is not hashed.
    /// A packet restored from the Bestiary stage cache takes the digests stored at
    /// build time, whose logical identity must be the requested one (`composite`).
    pub fn convert_generated(&self, kind: PacketKind, have: &dyn Fn(&[u8; 32]) -> bool, composite: bool) -> Result<ConvertedPacket> {
        if self.len() as u64 > crate::authority::MAX_BYTES {
            return invalid("logical packet exceeds admission bound");
        }
        if let Some(d) = stored_digests(Some(self), kind) {
            return self.split_stored(kind, have, payload_share_enabled(), d, composite);
        }
        if !composite {
            return self.convert(kind, have);
        }
        split(Src::of(self.thin()), Some(self), self.len() as u64, None, kind, have, self.resident, payload_share_enabled(), SplitMode::Live)
    }
    /// The split of a packet
    /// restored from the stage cache with the digests stored at build time. Digests built for the
    /// other logical identity, or of another shape, are an error (a cache misfit), never a hash.
    fn split_stored(
        &self, kind: PacketKind, have: &dyn Fn(&[u8; 32]) -> bool, share: bool, d: std::sync::Arc<StageDigests>, composite: bool,
    ) -> Result<ConvertedPacket> {
        if d.composite != composite {
            return invalid("stored stage digests name the other logical identity");
        }
        split(Src::of(self.thin()), Some(self), self.len() as u64, None, kind, have, self.resident, share, SplitMode::Stored(d))
    }
}

/// loadperf Report 70: parallel uncached payload hashing + duplicate-Use zero-JSON fast path
/// inside `split()` (`D2R_SPLIT_FAST_DEDUP=0`: sequential per-use hash and full JSON rebuild).
fn split_fast_dedup_on() -> bool {
    #[cfg(test)]
    {
        SPLIT_FAST_DEDUP_TEST.with(|c| c.get())
    }
    #[cfg(not(test))]
    {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| std::env::var("D2R_SPLIT_FAST_DEDUP").map_or(true, |v| v.trim() != "0"))
    }
}
#[cfg(test)]
thread_local! {
    static SPLIT_FAST_DEDUP_TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

#[derive(Hash, PartialEq, Eq)]
enum LengthsKey {
    Inline(u8, [u64; 16]),
    Heap(Vec<u64>),
}

impl LengthsKey {
    fn from_subresources(subresources: &[(u64, &[u8])]) -> Self {
        if subresources.len() <= 16 {
            let mut arr = [0u64; 16];
            for (i, (_, bytes)) in subresources.iter().enumerate() {
                arr[i] = bytes.len() as u64;
            }
            Self::Inline(subresources.len() as u8, arr)
        } else {
            Self::Heap(subresources.iter().map(|s| s.1.len() as u64).collect())
        }
    }

    fn to_vec(&self) -> Vec<u64> {
        match self {
            Self::Inline(n, arr) => arr[..*n as usize].to_vec(),
            Self::Heap(v) => v.clone(),
        }
    }
}

fn hash_use_subresources(u: &Use) -> ([u8; 32], u64) {
    let mut hash = Sha256::new();
    let mut total = 0u64;
    for (_, bytes) in &u.subresources {
        hash.update(bytes);
        total += bytes.len() as u64;
    }
    (hash.finalize().into(), total)
}

/// The revision of what [`StageDigests`] stores. Bump it with any change to
/// the metadata [`split`] writes (its JSON, the asset id name space or the logical identity): the
/// stored metadata and asset ids are read back on load, not recomputed, so stored digests of
/// another revision do not fit (a misfit is an error; a cache that checks them first rebuilds).
pub(crate) const STAGE_DIGESTS_REVISION: u32 = 1;

/// Everything a split of one span
/// packet hashes, computed once when the Bestiary stage cache is built (by running that split) and
/// stored in its manifest: the thin bytes; per texture use in packet order its byte total and
/// payload SHA-256 (the hash of its subresources in order, as [`hash_use_subresources`]) and
/// its asset id (`d2rvs/texture-asset49/v1` name space); the logical packet identity and whether
/// it is the composite one; the resident ring identities the split saw; and the SHA-256 of the
/// metadata JSON as admission stores it (`serde_json::to_vec`). Every field is required: a manifest
/// written before these fields fails to parse, so such a stage is rebuilt once.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct StageDigests {
    pub(crate) thin: [u8; 32],
    pub(crate) uses: Vec<(u64, [u8; 32])>,
    pub(crate) ids: Vec<[u8; 32]>,
    pub(crate) logical: [u8; 32],
    pub(crate) composite: bool,
    pub(crate) resident: Option<[[u8; 32]; 2]>,
    pub(crate) metadata: [u8; 32],
    pub(crate) revision: u32,
}

/// Cache build time only: runs the split of `p` read as `kind` (no payload copied) with the
/// process's logical identity ([`composite_identity`]) and records what it hashed.
pub(crate) fn stage_digests(p: &PacketSpans, kind: PacketKind) -> Result<StageDigests> {
    if p.len() as u64 > crate::authority::MAX_BYTES {
        return invalid("logical packet exceeds admission bound");
    }
    let composite = composite_identity();
    let logical_sha = (!composite).then(|| {
        let mut hash = Sha256::new();
        for chunk in p.chunks() {
            hash.update(chunk);
        }
        <[u8; 32]>::from(hash.finalize())
    });
    let conv = split(Src::of(p.thin()), Some(p), p.len() as u64, logical_sha, kind, &|_| true, p.resident, false, SplitMode::Build)?;
    let sha_of = |v: &Value| -> Result<[u8; 32]> {
        crate::authority::parse_sha(v.as_str().unwrap_or_default()).map_err(|_| crate::encoded::Error::Invalid("stage digest SHA-256"))
    };
    let mut uses = Vec::new();
    let mut ids = Vec::new();
    for u in conv.metadata["textureUses"].as_array().map(Vec::as_slice).unwrap_or_default() {
        let id = &u["asset"];
        let decl = &conv.metadata["assets"][id.as_str().unwrap_or_default()];
        let total = decl["bytes"].as_u64().ok_or(crate::encoded::Error::Invalid("stage digest asset bytes"))?;
        uses.push((total, sha_of(&decl["payloadSHA256"])?));
        ids.push(sha_of(id)?);
    }
    Ok(StageDigests {
        thin: conv.thin.sha256(),
        uses,
        ids,
        logical: sha_of(&conv.metadata["legacy"]["sha256"])?,
        composite,
        resident: p.resident,
        metadata: Sha256::digest(serde_json::to_vec(&conv.metadata)?).into(),
        revision: STAGE_DIGESTS_REVISION,
    })
}

/// Whether `d` fits `p` read as `kind` without hashing anything (the grammar walk
/// only): revision, logical identity of this process, resident ring, use count and every use's
/// byte total. A stage cache reader can call this before [`note_stage_digests`] and rebuild on
/// an error; [`split`] makes the same check and refuses a misfit.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn check_stage_digests(p: &PacketSpans, kind: PacketKind, d: &StageDigests) -> Result<()> {
    let (uses, _) = walk_uses(Src::of(p.thin()), Some(p), p.len() as u64, kind)?;
    if d.composite != composite_identity() || !stored_digests_fit(d, &uses, p.resident) {
        return invalid("stored stage digests do not fit the packet");
    }
    Ok(())
}

/// How [`split`] obtains its digests.
enum SplitMode {
    /// Hashes (a generation path).
    Live,
    /// Hashes, at cache build time ([`stage_digests`]); no payload-share statistics.
    Build,
    /// Takes the digests stored at cache build time and hashes nothing (the stage-cache load path).
    Stored(std::sync::Arc<StageDigests>),
}

/// Stored digests by the thin allocation a stage read restored (a live `Weak`, never an address
/// alone) and the packet kind; at most `STORED_CAP`, dropped thins pruned. Not consumed: a
/// repeated admission of the same packet finds them again.
type Stored = (std::sync::Weak<[u8]>, PacketKind, std::sync::Arc<StageDigests>);
static STORED: std::sync::Mutex<Vec<Stored>> = std::sync::Mutex::new(Vec::new());
const STORED_CAP: usize = 64;
/// Payload bytes whose SHA-256 came from stored stage digests, since process start.
static PAYLOAD_STORED: AtomicU64 = AtomicU64::new(0);

/// Records the digests a stage manifest stored for the packet restored with this thin allocation.
pub(crate) fn note_stage_digests(thin: &std::sync::Arc<[u8]>, kind: PacketKind, digests: StageDigests) {
    if let Ok(mut s) = STORED.lock() {
        s.retain(|(w, k, _)| w.strong_count() > 0 && !(*k == kind && std::ptr::addr_eq(w.as_ptr(), std::sync::Arc::as_ptr(thin))));
        if s.len() >= STORED_CAP {
            s.remove(0);
        }
        s.push((std::sync::Arc::downgrade(thin), kind, std::sync::Arc::new(digests)));
    }
}

/// The stored digests of a span packet whose thin is one recorded allocation.
fn stored_digests(packet: Option<&PacketSpans>, kind: PacketKind) -> Option<std::sync::Arc<StageDigests>> {
    let thin = packet?.thin().contiguous_bytes()?;
    let s = STORED.lock().ok()?;
    s.iter()
        .rev()
        .find(|(w, k, _)| {
            *k == kind
                && std::ptr::addr_eq(w.as_ptr(), std::sync::Arc::as_ptr(thin))
                && w.upgrade().is_some_and(|a| a.len() == thin.len())
        })
        .map(|e| e.2.clone())
}

/// The stored digests are of this revision and resident ring, and their use list has the walked
/// packet's shape: as many uses and asset ids, each use with the same byte total.
fn stored_digests_fit(d: &StageDigests, uses: &[Use], resident: Option<[[u8; 32]; 2]>) -> bool {
    d.revision == STAGE_DIGESTS_REVISION
        && d.resident == resident
        && d.uses.len() == uses.len()
        && d.ids.len() == uses.len()
        && d.uses.iter().zip(uses).all(|(s, u)| s.0 == u.subresources.iter().map(|x| x.1.len() as u64).sum::<u64>())
}

/// deps 1209 test probe: payload bytes this thread's splits took from stored digests.
#[cfg(test)]
thread_local! {
    static STORED_TEST: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The texture uses of a packet, in packet order: the grammar walk of [`split`] (deps 1209:
/// shared with [`stage_digests`], which hashes the same uses at cache build time).
/// deps 1209 loadhash: also returns, per model draw in packet order, the range
/// `[start, end)` of the walked input (the thin of a span packet) that holds the draw's constant
/// bank, vertex rows and index rows: the bytes its upload keys ([`MeshIds`]) name.
fn walk_uses<'a>(b: Src<'a>, packet: Option<&'a PacketSpans>, logical_len: u64, kind: PacketKind) -> Result<(Vec<Use<'a>>, Vec<[u64; 2]>)> {
    let mut w = Walk { b, at: 0, spans: packet, level: 0, external_bytes: 0 };
    let magic = w.take(8)? as usize;
    if &b.read::<8>(magic) != b"BMMP2101" {
        return invalid("BMMP2101 magic");
    }
    let extent = [w.u32()?, w.u32()?];
    if extent.iter().any(|n| *n == 0 || *n > 4096) {
        return invalid("packet extent");
    }
    let (nv, ni, count) = (w.u32()?, w.u32()?, w.u32()?);
    if count > 7500 {
        return invalid("model count");
    }
    let mut uses = Vec::new();
    // An empty terrain mesh (no vertex and no index; a stage scene without a
    // TerrainMaterial model, the character-create stage) keeps its whole bank and image walk. Every
    // other count takes the unchanged rule.
    if crate::renderer_prep::empty_terrain(nv, ni) {
        w.take(28 * 1536)?;
    } else {
        mesh(&mut w, 28, nv, ni)?;
    }
    textures(&mut w, &mut uses)?;
    // light1124 foliage20: bit 31 of a foliage packet draw's vertex-count word marks a stride-20
    // FoliageMaterial draw (AUTHORED host-container extension, not game data); the same rule as
    // `renderer_prep::model_draw_word` (bit only in the foliage packet, flagged draws contiguous
    // at the end). The thin bytes keep the word unchanged.
    let profile = match kind {
        PacketKind::Bank => crate::renderer_prep::Profile::SourceBank,
        PacketKind::Foliage => crate::renderer_prep::Profile::SourceFoliage,
    };
    let mut foliage20_first = None;
    let mut covered = Vec::with_capacity(count as usize);
    for draw in 0..count as usize {
        let (word, ni) = (w.u32()?, w.u32()?);
        let (nv, foliage20) = crate::renderer_prep::model_draw_word(word, profile, draw, &mut foliage20_first)
            .map_err(|e| match e {
                // Name the rule that refused the word (bank_template review note).
                crate::renderer_prep::Error::Invalid(why) => crate::encoded::Error::Invalid(why),
                _ => crate::encoded::Error::Invalid("packet stride-20 draw word (foliage20 bit 31)"),
            })?;
        let start = w.at;
        mesh(&mut w, if foliage20 { 20 } else { kind.model_stride() }, nv, ni)?;
        covered.push([start, w.at]);
        textures(&mut w, &mut uses)?;
    }
    let points = w.u32()?;
    if points > 256 {
        return invalid("point record count");
    }
    w.take(u64::from(points) * 48)?;
    if w.at != b.len() as u64 || w.logical_at() != logical_len {
        return invalid("unconsumed packet bytes");
    }
    Ok((uses, covered))
}

/// deps 1209 loadhash: domain tag and revision (`v1`) of the keyed thin name
/// ([`keyed_thin_name`]). Bump the revision with any change to what the name covers.
const KEYED_THIN_TAG: &[u8] = b"d2rvs/thin-keyed1209/v1\0";

/// Keyed thin naming (no hashing of large data on load): the name of a generated window's thin
/// without hashing every byte. It is the
/// SHA-256 of: the domain tag `d2rvs/thin-keyed/v1`, the thin length, the packet kind, the
/// [`MeshIds`] revision, the draw count, and the thin in stream order where each draw's
/// covered range `[start, end)` (constant bank, vertex rows, index rows; from [`walk_uses`]) is
/// replaced by its start, its end and the draw's three upload keys `[vertex rows, index rows,
/// constant bank]`. Every other byte (header, root constants, terrain mesh, draw words, texture
/// records, points: about 0.2-1 MiB per window) is hashed; the covered bytes (about 38 MiB per
/// window, most of them borrowed from shared buffers) are not read.
///
/// Equal names mean equal thins as far as the keys name their bytes: the message encodes the
/// length, the position and extent of every covered range and every uncovered byte, so two thins
/// with one name agree on all uncovered bytes and on the keys of every covered range; equal keys
/// name equal bytes up to a 64-bit XXH3 collision, which the user accepted for the mesh
/// upload keys (no fallback compare). The keys are assigned at emit for this exact packet
/// (`packet::MeshNames`) and travel with it (the stage manifest stores them with the stats).
///
/// `None` (the caller then hashes the whole thin, as before) when the ids do not fit the walked
/// packet: another revision, another draw count, an id out of range, or covered ranges out of
/// order. The name is a different scheme from a SHA-256 of the thin bytes and is labelled so
/// ([`super::store::KEYED_THIN_PREFIX`]); it is never stored as, or compared with, a
/// build-time stage digest.
fn keyed_thin_name(b: Src, kind: PacketKind, covered: &[[u64; 2]], ids: &MeshIds) -> Option<[u8; 32]> {
    if ids.check(covered.len()).is_err() {
        return None;
    }
    let len = b.len() as u64;
    let mut hash = Sha256::new();
    hash.update(KEYED_THIN_TAG);
    hash.update(len.to_le_bytes());
    hash.update([match kind {
        PacketKind::Bank => 1u8,
        PacketKind::Foliage => 2u8,
    }]);
    hash.update(ids.revision.to_le_bytes());
    hash.update((covered.len() as u64).to_le_bytes());
    let mut at = 0u64;
    let mut hashed = 0u64;
    for (draw, &[start, end]) in covered.iter().enumerate() {
        if start < at || end < start || end > len {
            return None;
        }
        b.feed(at as usize, start as usize, &mut hash);
        hashed += start - at;
        hash.update(start.to_le_bytes());
        hash.update(end.to_le_bytes());
        for key in ids.draw_keys(draw)? {
            hash.update(key.to_le_bytes());
        }
        at = end;
    }
    b.feed(at as usize, len as usize, &mut hash);
    hashed += len - at;
    KEYED_THIN_STATS[0].fetch_add(1, Ordering::Relaxed);
    KEYED_THIN_STATS[1].fetch_add(hashed, Ordering::Relaxed);
    KEYED_THIN_STATS[2].fetch_add(len - hashed, Ordering::Relaxed);
    #[cfg(test)]
    KEYED_HASHED_TEST.with(|c| c.set(c.get() + hashed));
    Some(hash.finalize().into())
}

/// deps 1209 loadhash: `[thins named, uncovered bytes hashed, covered bytes not read]` by
/// [`keyed_thin_name`] since process start.
static KEYED_THIN_STATS: [AtomicU64; 3] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn keyed_thin_stats() -> [u64; 3] {
    KEYED_THIN_STATS.each_ref().map(|n| n.load(Ordering::Relaxed))
}
// deps 1209 loadhash test probe: bytes this thread's keyed thin names hashed.
#[cfg(test)]
thread_local! {
    static KEYED_HASHED_TEST: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[allow(clippy::too_many_arguments)]
fn split(
    b: Src, packet: Option<&PacketSpans>, logical_len: u64, logical_sha: Option<[u8; 32]>,
    kind: PacketKind, have: &dyn Fn(&[u8; 32]) -> bool, resident: Option<[[u8; 32]; 2]>, share: bool,
    mode: SplitMode,
) -> Result<ConvertedPacket> {
    let (uses, covered) = walk_uses(b, packet, logical_len, kind)?;
    // Digests a Bestiary stage cache
    // stored at build time for this exact thin allocation. A misfit (another revision, resident
    // ring or use list) is an error: the load path never falls back to hashing.
    let build = matches!(mode, SplitMode::Build);
    let stored = match mode {
        SplitMode::Stored(d) => {
            if packet.is_none() || !stored_digests_fit(&d, &uses, resident) {
                return invalid("stored stage digests do not fit the packet");
            }
            Some(d)
        }
        SplitMode::Live | SplitMode::Build => None,
    };

    let fast_dedup = split_fast_dedup_on();
    let mut assets = Map::new();
    let mut payloads = Vec::new();
    let mut counts = [0u64; 5];
    let mut texture_uses = Vec::with_capacity(if fast_dedup { uses.len() } else { 0 });
    let mut pixels = Vec::with_capacity(if fast_dedup { uses.len().saturating_mul(4) } else { 0 });
    let memo = payload_sha_memo_enabled();
    let mut local_memo = std::collections::HashMap::new();
    let mut seen_decl: std::collections::HashMap<([u32; 6], LengthsKey, [u8; 32]), String> =
        std::collections::HashMap::new();

    // loadperf Report 70 + Report 74: 3-phase single-flight claim -> parallel hash + publish ->
    // wait on sibling-claimed gates (eliminates concurrent Bank-vs-Foliage and parallel seed-window
    // thundering-herd SHA-256 on `base.globals` and 2-run `[u4,u6]`/`[u5,u7]` ring outputs;
    // deadlock-free because Phase 2 publishes every claimed gate before Phase 3 waits).
    let memo_all = split_memo_all_on();
    let mut pre_source_runs: Vec<Option<Vec<(crate::snapshot::SharedOwner, std::ops::Range<usize>)>>> = Vec::new();
    let mut pre_shas: Vec<Option<[u8; 32]>> = Vec::new();
    // With stored digests no payload is hashed, so the parallel hash pass is skipped.
    if stored.is_none() && fast_dedup && memo && !uses.is_empty() {
        pre_source_runs = Vec::with_capacity(uses.len());
        pre_shas = vec![None; uses.len()];
        let mut owner_misses: Vec<(usize, (usize, usize, usize), WeakSharedOwner, u64)> = Vec::new();
        let mut bytes_misses: Vec<(usize, (usize, usize, usize), WeakSharedOwner, Option<std::sync::Arc<ShaGate>>, u64)> = Vec::new();
        let mut multi_misses: Vec<(usize, MultiOwnerKey, Vec<WeakSharedOwner>, Option<std::sync::Arc<ShaGate>>, u64)> = Vec::new();
        let mut slice_misses: Vec<(usize, Vec<(usize, usize)>, u64)> = Vec::new();
        let mut pending_waits: Vec<(usize, std::sync::Arc<ShaGate>, u64)> = Vec::new();
        let mut seen_owner_jobs: std::collections::HashMap<(usize, usize, usize), usize> = std::collections::HashMap::new();
        let mut seen_bytes_jobs: std::collections::HashMap<(usize, usize, usize), usize> = std::collections::HashMap::new();
        let mut seen_multi_jobs: std::collections::HashMap<MultiOwnerKey, usize> = std::collections::HashMap::new();
        let mut seen_slice_jobs: std::collections::HashMap<Vec<(usize, usize)>, usize> = std::collections::HashMap::new();
        let mut job_indices: Vec<usize> = Vec::new();
        let mut job_bytes: u64 = 0;

        {
            let owner_guard = OWNER_MEMO.lock().ok();
            let owner_map = owner_guard.as_ref().and_then(|g| g.as_ref());
            let mut bytes_guard = memo_all.then(|| BYTES_OWNER_MEMO.lock().ok()).flatten();
            let mut multi_guard = memo_all.then(|| MULTI_OWNER_MEMO.lock().ok()).flatten();
            for (idx, u) in uses.iter().enumerate() {
                let zero = u.subresources.iter().all(|s| s.1.is_empty());
                let runs = if zero || (!share && !memo) { None } else { shared_source(packet, u) };
                if !zero {
                    let total: u64 = u.subresources.iter().map(|s| s.1.len() as u64).sum();
                    let extra_memo = (memo_all && runs.is_none()).then(|| memo_source(packet, u)).flatten();
                    let memo_runs = runs.as_deref().or(extra_memo.as_deref());
                    if let Some([(owner, range)]) = memo_runs {
                        let (key, weak) = shared_owner_key_weak(owner, range);
                        if memo_all && matches!(owner, crate::snapshot::SharedOwner::Bytes(_)) {
                            if let Some(&first_job) = seen_bytes_jobs.get(&key) {
                                count_payload_memoised(total);
                                bytes_misses.push((idx, key, weak, None, first_job as u64));
                            } else if let Some(ref mut g) = bytes_guard {
                                let map = g.get_or_insert_with(Default::default);
                                let (_, weak2) = shared_owner_key_weak(owner, range);
                                match bytes_memo_claim(map, key, weak2) {
                                    ClaimResult::Ready(sha) => {
                                        count_payload_memoised(total);
                                        pre_shas[idx] = Some(sha);
                                    }
                                    ClaimResult::Wait(gate) => {
                                        pending_waits.push((idx, gate, total));
                                    }
                                    ClaimResult::Claimed(gate) => {
                                        let job_id = job_indices.len();
                                        seen_bytes_jobs.insert(key, job_id);
                                        job_indices.push(idx);
                                        job_bytes += total;
                                        bytes_misses.push((idx, key, weak, Some(gate), job_id as u64));
                                    }
                                }
                            } else {
                                let job_id = job_indices.len();
                                seen_bytes_jobs.insert(key, job_id);
                                job_indices.push(idx);
                                job_bytes += total;
                                bytes_misses.push((idx, key, weak, None, job_id as u64));
                            }
                        } else if let Some(sha) = owner_map.and_then(|m| m.get(&key).map(|e| e.1)) {
                            count_payload_memoised(total);
                            pre_shas[idx] = Some(sha);
                        } else if let Some(&first_job) = seen_owner_jobs.get(&key) {
                            count_payload_memoised(total);
                            owner_misses.push((idx, key, weak, first_job as u64));
                        } else {
                            let job_id = job_indices.len();
                            seen_owner_jobs.insert(key, job_id);
                            job_indices.push(idx);
                            job_bytes += total;
                            owner_misses.push((idx, key, weak, job_id as u64));
                        }
                    } else if let Some(multi) = memo_runs.filter(|r| memo_all && r.len() >= 2) {
                        let mut key = Vec::with_capacity(multi.len());
                        let mut weaks = Vec::with_capacity(multi.len());
                        let mut weaks2 = Vec::with_capacity(multi.len());
                        for (owner, range) in multi {
                            let (k, w) = shared_owner_key_weak(owner, range);
                            let (_, w2) = shared_owner_key_weak(owner, range);
                            key.push(k);
                            weaks.push(w);
                            weaks2.push(w2);
                        }
                        if let Some(&first_job) = seen_multi_jobs.get(&key) {
                            count_payload_memoised(total);
                            multi_misses.push((idx, key, weaks, None, first_job as u64));
                        } else if let Some(ref mut g) = multi_guard {
                            let map = g.get_or_insert_with(Default::default);
                            match multi_memo_claim(map, key.clone(), weaks2) {
                                ClaimResult::Ready(sha) => {
                                    count_payload_memoised(total);
                                    pre_shas[idx] = Some(sha);
                                }
                                ClaimResult::Wait(gate) => {
                                    pending_waits.push((idx, gate, total));
                                }
                                ClaimResult::Claimed(gate) => {
                                    let job_id = job_indices.len();
                                    seen_multi_jobs.insert(key.clone(), job_id);
                                    job_indices.push(idx);
                                    job_bytes += total;
                                    multi_misses.push((idx, key, weaks, Some(gate), job_id as u64));
                                }
                            }
                        } else {
                            let job_id = job_indices.len();
                            seen_multi_jobs.insert(key.clone(), job_id);
                            job_indices.push(idx);
                            job_bytes += total;
                            multi_misses.push((idx, key, weaks, None, job_id as u64));
                        }
                    } else {
                        let key: Vec<(usize, usize)> = u.subresources.iter().map(|s| (s.1.as_ptr() as usize, s.1.len())).collect();
                        if let Some(&first_job) = seen_slice_jobs.get(&key) {
                            count_payload_memoised(total);
                            slice_misses.push((idx, key, first_job as u64));
                        } else {
                            let job_id = job_indices.len();
                            seen_slice_jobs.insert(key.clone(), job_id);
                            job_indices.push(idx);
                            job_bytes += total;
                            slice_misses.push((idx, key, job_id as u64));
                        }
                    }
                }
                pre_source_runs.push(runs);
            }
        }

        if !job_indices.is_empty() {
            let mut job_results: Vec<[u8; 32]> = vec![[0u8; 32]; job_indices.len()];
            let n_threads = if job_indices.len() >= 2 && job_bytes >= 262_144 {
                job_indices.len().min(4)
            } else {
                1
            };
            if n_threads > 1 {
                let next = std::sync::atomic::AtomicUsize::new(0);
                let out_cells: Vec<std::sync::Mutex<[u8; 32]>> = (0..job_indices.len())
                    .map(|_| std::sync::Mutex::new([0u8; 32]))
                    .collect();
                let uses_ref = &uses;
                let jobs_ref = &job_indices;
                let cells_ref = &out_cells;
                // The workers' bytes are counted once on the splitting thread, which owns the split.
                let hashed = std::sync::atomic::AtomicU64::new(0);
                let hashed_ref = &hashed;
                std::thread::scope(|scope| {
                    for _ in 0..n_threads {
                        scope.spawn(|| {
                            loop {
                                let j = next.fetch_add(1, Ordering::Relaxed);
                                if j >= jobs_ref.len() {
                                    break;
                                }
                                let (sha, total) = hash_use_subresources(&uses_ref[jobs_ref[j]]);
                                hashed_ref.fetch_add(total, Ordering::Relaxed);
                                *cells_ref[j].lock().unwrap_or_else(|e| e.into_inner()) = sha;
                            }
                        });
                    }
                });
                count_payload_hashed(hashed.into_inner());
                for (j, cell) in out_cells.into_iter().enumerate() {
                    job_results[j] = cell.into_inner().unwrap_or_else(|e| e.into_inner());
                }
            } else {
                for (j, &use_idx) in job_indices.iter().enumerate() {
                    let (sha, total) = hash_use_subresources(&uses[use_idx]);
                    count_payload_hashed(total);
                    job_results[j] = sha;
                }
            }

            if !owner_misses.is_empty() {
                if let Ok(mut guard) = OWNER_MEMO.lock() {
                    let map = guard.get_or_insert_with(Default::default);
                    if map.len() >= OWNER_MEMO_SWEEP {
                        map.retain(|_, e| e.0.is_alive());
                    }
                    for (use_idx, key, weak, job_id) in owner_misses {
                        let sha = job_results[job_id as usize];
                        pre_shas[use_idx] = Some(sha);
                        map.entry(key).or_insert((weak, sha));
                    }
                } else {
                    for (use_idx, _, _, job_id) in owner_misses {
                        pre_shas[use_idx] = Some(job_results[job_id as usize]);
                    }
                }
            }
            if !bytes_misses.is_empty() {
                let mut gates_to_wake: Vec<(std::sync::Arc<ShaGate>, [u8; 32])> = Vec::new();
                if let Ok(mut guard) = BYTES_OWNER_MEMO.lock() {
                    let map = guard.get_or_insert_with(Default::default);
                    for (use_idx, key, weak, gate, job_id) in bytes_misses {
                        let sha = job_results[job_id as usize];
                        pre_shas[use_idx] = Some(sha);
                        if let Some(g) = gate {
                            map.insert(key, (weak, MemoSlot::Ready(sha)));
                            gates_to_wake.push((g, sha));
                        }
                    }
                } else {
                    for (use_idx, _, _, gate, job_id) in bytes_misses {
                        let sha = job_results[job_id as usize];
                        pre_shas[use_idx] = Some(sha);
                        if let Some(g) = gate {
                            gates_to_wake.push((g, sha));
                        }
                    }
                }
                for (g, sha) in gates_to_wake {
                    g.complete(sha);
                }
            }
            if !multi_misses.is_empty() {
                let mut gates_to_wake: Vec<(std::sync::Arc<ShaGate>, [u8; 32])> = Vec::new();
                if let Ok(mut guard) = MULTI_OWNER_MEMO.lock() {
                    let map = guard.get_or_insert_with(Default::default);
                    for (use_idx, key, weaks, gate, job_id) in multi_misses {
                        let sha = job_results[job_id as usize];
                        pre_shas[use_idx] = Some(sha);
                        if let Some(g) = gate {
                            map.insert(key, (weaks, MemoSlot::Ready(sha)));
                            gates_to_wake.push((g, sha));
                        }
                    }
                } else {
                    for (use_idx, _, _, gate, job_id) in multi_misses {
                        let sha = job_results[job_id as usize];
                        pre_shas[use_idx] = Some(sha);
                        if let Some(g) = gate {
                            gates_to_wake.push((g, sha));
                        }
                    }
                }
                for (g, sha) in gates_to_wake {
                    g.complete(sha);
                }
            }
            for (use_idx, key, job_id) in slice_misses {
                let sha = job_results[job_id as usize];
                pre_shas[use_idx] = Some(sha);
                local_memo.entry(key).or_insert(sha);
            }
        }
        // Phase 3: wait on any keys claimed by sibling threads (deadlock-free: Phase 2 already published ours).
        for (use_idx, gate, total) in pending_waits {
            let sha = gate.wait();
            count_payload_memoised(total);
            pre_shas[use_idx] = Some(sha);
        }
    }

    for (use_idx, u) in uses.iter().enumerate() {
        let h = u.header;
        let zero = u.subresources.iter().all(|s| s.1.is_empty());
        // The source ranges of this use (checked by address); they key the SHA memo and, with
        // `share`, are what the payload borrows.
        let source_runs = if !pre_source_runs.is_empty() {
            pre_source_runs[use_idx].take()
        } else if zero || (!share && !memo) {
            None
        } else {
            shared_source(packet, u)
        };
        let payload: [u8; 32] = if zero {
            match (resident, h[1]) {
                (Some(ids), 35 | 36) => ids[(h[1] - 35) as usize],
                _ => return invalid("0-byte texture use outside a resident ring slot"),
            }
        } else if let Some(d) = &stored {
            // The payload SHA-256 the stage cache computed over these bytes at build time.
            let (total, sha) = d.uses[use_idx];
            PAYLOAD_STORED.fetch_add(total, Ordering::Relaxed);
            #[cfg(test)]
            STORED_TEST.with(|c| c.set(c.get() + total));
            sha
        } else if let Some(sha) = pre_shas.get(use_idx).and_then(|s| *s) {
            sha
        } else {
            let extra_memo = (memo_all && memo && source_runs.is_none()).then(|| memo_source(packet, u)).flatten();
            let memo_runs = source_runs.as_deref().or(extra_memo.as_deref());
            payload_sha(u, memo_runs, &mut local_memo, memo)
        };
        let id = if fast_dedup {
            let shape_key = [h[2], h[3], h[4], h[5], h[6], h[7]];
            let lengths_key = LengthsKey::from_subresources(&u.subresources);
            if let Some(cached_id) = seen_decl.get(&(shape_key, lengths_key, payload)) {
                cached_id.clone()
            } else {
                let lengths_key = LengthsKey::from_subresources(&u.subresources);
                let (kind, width, height, layers, mips, format) = (h[2], h[3], h[4], h[5], h[6], h[7]);
                let shape = json!({"kind":kind,"width":width,"height":height,"layers":layers,"mips":mips,"format":format,
                    "resourceDimension":if kind == 3 {"texture3d"} else {"texture2d"},"sampleCount":1,"sampleQuality":0,
                    "resourceFlags":0,"viewDimension":view_dimension(kind, layers),
                    "componentMapping":"D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING","mostDetailedMip":0,
                    "firstArraySlice":0,"arraySize":if kind == 2 {json!(layers)} else {Value::Null},"planeSlice":0,"minLODClamp":0});
                let lengths: Vec<u64> = lengths_key.to_vec();
                let payload_hex = hex(payload);
                let id = match &stored {
                    // The asset id the stage cache computed at build time (same name space).
                    Some(d) => hex(d.ids[use_idx]),
                    None => {
                        let identity = json!({"shape":shape,"lengths":lengths,"payloadSHA256":payload_hex});
                        let mut idh = Sha256::new();
                        idh.update(b"d2rvs/texture-asset49/v1\0");
                        idh.update(serde_json::to_vec(&identity)?);
                        hex(idh.finalize())
                    }
                };
                let total: u64 = lengths.iter().sum();
                let decl = json!({"id":id,"path":format!("assets/{}/{}.bin",&id[..2],id),"shape":shape,
                    "lengths":lengths,"payloadSHA256":payload_hex,"bytes":total});
                if zero {
                    AssetSpec::from_resident_declaration(&decl)?;
                } else {
                    AssetSpec::from_declaration(&decl)?;
                }
                if let Some(prior) = assets.get(&id) {
                    if *prior != decl {
                        return invalid("texture asset alias");
                    }
                } else if zero {
                    // b3ring S1b: a resident declaration has no payload snapshot.
                    assets.insert(id.clone(), decl);
                } else {
                    let bytes = if have(&payload) {
                        None
                    } else if let Some(mut runs) = source_runs.filter(|_| share) {
                        // perfb PF3: the hashed spans are these ranges of their source allocations
                        // (checked by address in `shared_source`); the payload borrows them.
                        counts[0] += 1;
                        counts[1] += runs.iter().map(|r| r.1.len() as u64).sum::<u64>();
                        Some(match (runs.pop(), runs.pop()) {
                            (Some((owner, range)), None) => Snapshot::hashed_in_process_range(content_label(&payload), owner, range, payload, crate::authority::MAX_BYTES)?,
                            (Some(second), Some(first)) => {
                                counts[4] += 1;
                                Snapshot::hashed_in_process_ranges(content_label(&payload), [first, second], payload, crate::authority::MAX_BYTES)?
                            }
                            _ => unreachable!("shared_source returns one or two runs"),
                        })
                    } else {
                        // bank_template: `payload` was hashed over exactly these spans just above; the copy
                        // (made once, in place) is not hashed a second time.
                        counts[2] += 1;
                        counts[3] += total;
                        Some(Snapshot::hashed_in_process(content_label(&payload), gather(&u.subresources), payload, crate::authority::MAX_BYTES)?)
                    };
                    payloads.push((payload, bytes));
                    assets.insert(id.clone(), decl);
                }
                seen_decl.insert((shape_key, lengths_key, payload), id.clone());
                id
            }
        } else {
            let (kind, width, height, layers, mips, format) = (h[2], h[3], h[4], h[5], h[6], h[7]);
            let shape = json!({"kind":kind,"width":width,"height":height,"layers":layers,"mips":mips,"format":format,
                "resourceDimension":if kind == 3 {"texture3d"} else {"texture2d"},"sampleCount":1,"sampleQuality":0,
                "resourceFlags":0,"viewDimension":view_dimension(kind, layers),
                "componentMapping":"D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING","mostDetailedMip":0,
                "firstArraySlice":0,"arraySize":if kind == 2 {json!(layers)} else {Value::Null},"planeSlice":0,"minLODClamp":0});
            let lengths: Vec<u64> = u.subresources.iter().map(|s| s.1.len() as u64).collect();
            let payload_hex = hex(payload);
            let id = match &stored {
                // The asset id the stage cache computed at build time (same name space).
                Some(d) => hex(d.ids[use_idx]),
                None => {
                    let identity = json!({"shape":shape,"lengths":lengths,"payloadSHA256":payload_hex});
                    let mut idh = Sha256::new();
                    idh.update(b"d2rvs/texture-asset49/v1\0");
                    idh.update(serde_json::to_vec(&identity)?);
                    hex(idh.finalize())
                }
            };
            let total: u64 = lengths.iter().sum();
            let decl = json!({"id":id,"path":format!("assets/{}/{}.bin",&id[..2],id),"shape":shape,
                "lengths":lengths,"payloadSHA256":payload_hex,"bytes":total});
            if zero {
                AssetSpec::from_resident_declaration(&decl)?;
            } else {
                AssetSpec::from_declaration(&decl)?;
            }
            if let Some(prior) = assets.get(&id) {
                if *prior != decl {
                    return invalid("texture asset alias");
                }
            } else if zero {
                // b3ring S1b: a resident declaration has no payload snapshot.
                assets.insert(id.clone(), decl);
            } else {
                let bytes = if have(&payload) {
                    None
                } else if let Some(mut runs) = source_runs.filter(|_| share) {
                    // perfb PF3: the hashed spans are these ranges of their source allocations
                    // (checked by address in `shared_source`); the payload borrows them.
                    counts[0] += 1;
                    counts[1] += runs.iter().map(|r| r.1.len() as u64).sum::<u64>();
                    Some(match (runs.pop(), runs.pop()) {
                        (Some((owner, range)), None) => Snapshot::hashed_in_process_range(content_label(&payload), owner, range, payload, crate::authority::MAX_BYTES)?,
                        (Some(second), Some(first)) => {
                            counts[4] += 1;
                            Snapshot::hashed_in_process_ranges(content_label(&payload), [first, second], payload, crate::authority::MAX_BYTES)?
                        }
                        _ => unreachable!("shared_source returns one or two runs"),
                    })
                } else {
                    // bank_template: `payload` was hashed over exactly these spans just above; the copy
                    // (made once, in place) is not hashed a second time.
                    counts[2] += 1;
                    counts[3] += total;
                    Some(Snapshot::hashed_in_process(content_label(&payload), gather(&u.subresources), payload, crate::authority::MAX_BYTES)?)
                };
                payloads.push((payload, bytes));
                assets.insert(id.clone(), decl);
            }
            id
        };
        let mut subs = Vec::with_capacity(u.subresources.len());
        let mut asset_offset = 0;
        for (at, bytes) in &u.subresources {
            let len = bytes.len() as u64;
            subs.push(json!({"assetOffset":asset_offset,"length":len,"logicalOffset":at}));
            if len > 0 {
                pixels.push((*at, len, id.clone(), asset_offset));
            }
            asset_offset += len;
        }
        texture_uses.push(json!({"asset":id,"header":h,"logicalHeaderOffset":u.header_at,"subresources":subs}));
    }
    pixels.sort_unstable_by_key(|p| p.0);
    let mut spans = Vec::with_capacity(if fast_dedup { pixels.len().saturating_mul(2) + 1 } else { 0 });
    let mut flat_thin = Vec::new();
    let mut thin_len = 0;
    let mut cursor = 0u64;
    let mut thin_piece = |from: u64, to: u64, spans: &mut Vec<Value>| {
        if to > from {
            spans.push(json!({"source":"thin","offset":thin_len,"length":to - from}));
            thin_len += to - from;
            if let (None, Src::Flat(b)) = (packet, b) {
                flat_thin.extend_from_slice(&b[from as usize..to as usize]);
            }
        }
    };
    for (at, len, id, offset) in &pixels {
        if *at < cursor || *len == 0 {
            return invalid("overlapping or empty texture span");
        }
        thin_piece(cursor, *at, &mut spans);
        spans.push(json!({"source":"asset","asset":id,"offset":offset,"length":len}));
        cursor = at + len;
    }
    thin_piece(cursor, logical_len, &mut spans);
    // deps 1209 loadhash (user decision 2026-12-09: no hashing of large data on load): the
    // thin of a window produced in this process (a Live split of a span packet under the composite
    // logical identity) whose draws carry their upload keys is named by its keyed thin name: the
    // uncovered bytes and the keys are hashed, the draws' constant banks and rows are not read. A
    // whole-stream (byte-reference) split, a cache build (its stored thin digest stays the SHA-256
    // of the bytes) and a packet without keys keep the SHA-256 of the thin.
    let keyed_name = match (build, &stored, logical_sha, packet) {
        (false, None, None, Some(p)) => p.mesh_ids().and_then(|ids| keyed_thin_name(b, kind, &covered, ids)),
        _ => None,
    };
    let label = match (&stored, &logical_sha, &keyed_name) {
        (_, _, Some(name)) => super::store::keyed_thin_label(name),
        (Some(d), _, _) if !d.composite => format!("generated://thin-of/{}", hex(d.logical)),
        (None, Some(sha), _) => format!("generated://thin-of/{}", hex(sha)),
        _ => "generated://thin-of/composite".to_owned(),
    };
    let thin = match packet.map(|p| (p.thin(), p.thin().pieces())) {
        // perfb PF3: a borrowing thin is admitted as its pieces (no copy; the same SHA).
        Some((thin, Some(pieces))) => {
            if thin.len() as u64 != thin_len {
                return invalid("thin packet length");
            }
            match keyed_name {
                // deps 1209 loadhash: no copy and no hash.
                Some(name) => ContentStore::admit_keyed_thin_rope(label, pieces, name)?,
                None => ContentStore::admit_rope(label, pieces)?,
            }
        }
        other => {
            let thin: std::sync::Arc<[u8]> = match other {
                Some((thin, None)) => thin.contiguous_bytes().expect("one allocation").clone(),
                _ => flat_thin.into(),
            };
            if thin.is_empty() || thin.len() as u64 != thin_len {
                return invalid("thin packet length");
            }
            match (&stored, keyed_name) {
                // The thin SHA-256 the stage cache computed at build time.
                (Some(d), _) if packet.is_some() => Snapshot::hashed_in_process(label, thin, d.thin, crate::authority::MAX_BYTES)?,
                // deps 1209 loadhash: the keyed thin name, no hash of the thin.
                (_, Some(name)) => ContentStore::admit_keyed_thin(label, thin, name)?,
                _ => ContentStore::admit(label, thin)?,
            }
        }
    };
    if thin.is_empty() {
        return invalid("thin packet length");
    }
    if packet.is_some() && !build {
        for (n, c) in SHARE_STATS.iter().zip(counts) { n.fetch_add(c, Ordering::Relaxed); }
        if payload_share_stats_enabled() {
            let [sc, sb, cc, cb, pc] = payload_share_stats();
            let mib = |b: u64| b as f64 / 1048576.;
            println!("906 PAYLOADSHARE split {kind:?}: shared {} ({:.1} MiB, {} in two ranges) copied {} ({:.1} MiB); since start shared {sc} ({:.1} MiB, {pc} in two ranges) copied {cc} ({:.1} MiB); two-range bytes materialized since start {:.1} MiB",
                counts[0], mib(counts[1]), counts[4], counts[2], mib(counts[3]), mib(sb), mib(cb), mib(crate::snapshot::ranged_pair_materialized_bytes()));
        }
    }
    let legacy = match (&stored, logical_sha) {
        // The logical identity the stage cache computed at build time.
        (Some(d), _) if d.composite => {
            json!({"path":crate::encoded::composite_label(&d.logical),"sha256":hex(d.logical),"bytes":logical_len})
        }
        (Some(d), _) => json!({"path":content_label(&d.logical),"sha256":hex(d.logical),"bytes":logical_len}),
        (None, Some(sha)) => json!({"path":content_label(&sha),"sha256":hex(sha),"bytes":logical_len}),
        (None, None) => {
            // The composite identity over the thin and the ordered spans.
            let mut id = crate::encoded::CompositeIdentity::new(logical_len, &thin.sha256(), thin.len());
            for span in &spans {
                let asset = span["asset"].as_str();
                let payload = match asset {
                    Some(a) => Some(assets.get(a).and_then(|d| d["payloadSHA256"].as_str()).ok_or(crate::encoded::Error::Invalid("span asset declaration"))?),
                    None => None,
                };
                id.span(asset.zip(payload), span["offset"].as_u64().unwrap_or(0), span["length"].as_u64().unwrap_or(0));
            }
            let sha = id.finish();
            json!({"path":crate::encoded::composite_label(&sha),"sha256":hex(sha),"bytes":logical_len})
        }
    };
    // deps 1209 loadhash: a keyed thin carries its own label, never a SHA-256 content label.
    let thin_path = match keyed_name {
        Some(_) => super::store::keyed_thin_label(&thin.sha256()),
        None => content_label(&thin.sha256()),
    };
    let mut metadata = json!({
        "schema":"d2r-texture-packet151/v1",
        "legacy":legacy,
        "thin":{"path":thin_path,"sha256":hex(thin.sha256()),"bytes":thin.len()},
        "assets":assets,
        "spans":spans,
        "textureUses":texture_uses,
        "qualification":"Runtime texture-only byte-exact conversion of a produced packet (908); no native ownership or GPU execution",
    });
    // mesh: the draws' upload keys travel in packet.json (and in the stored metadata digest).
    if let Some(ids) = packet.and_then(|p| p.mesh_ids()) {
        metadata["meshIds1209"] = serde_json::to_value(&**ids).map_err(|_| crate::encoded::Error::Invalid("mesh ids"))?;
    }
    let metadata_sha = stored.as_ref().map(|d| d.metadata);
    Ok(ConvertedPacket { metadata, thin, payloads, metadata_sha })
}

#[cfg(test)]
mod foliage20_tests {
    use super::*;
    /// light1124 foliage20: the producer's real camp foliage packet (parts dump, window 32-16)
    /// splits. The bit-31 refusal is isolated on the same packet: clearing the bit on its last
    /// draw puts a raw24 draw after the first stride-20 draw, which the foliage walk refuses by
    /// that rule's name. (The bank profile also refuses the packet, but at its row stride too, so
    /// that check does not isolate the bit.)
    #[test]
    #[ignore = "requires the parts camp dump (D2R_F20_PACKET); CPU only"]
    fn real_camp_foliage20_packet_converts() {
        let bytes = std::fs::read(std::env::var("D2R_F20_PACKET").unwrap()).unwrap();
        let a = d2r_assets::source::AssetBytes::new("parts camp foliage20 dump", bytes);
        let snap = Snapshot::admit_bounded(&a, a.bytes().len() as u64, a.sha256(), crate::authority::MAX_BYTES).unwrap();
        let c = convert_packet(&snap, PacketKind::Foliage, &|_| false).unwrap();
        println!("thin {} bytes, {} payloads", c.thin.bytes().len(), c.payloads.len());
        assert!(convert_packet(&snap, PacketKind::Bank, &|_| false).is_err());
        let mut cleared = a.bytes().to_vec();
        let last = *crate::renderer_prep::packet_banks(&cleared, crate::renderer_prep::Profile::SourceFoliage).unwrap().last().unwrap();
        cleared[last - 8 + 3] &= 0x7f; // bit 31 of the last draw's little-endian vertex-count word
        let b = d2r_assets::source::AssetBytes::new("camp dump, last stride-20 bit cleared", cleared);
        let snap = Snapshot::admit_bounded(&b, b.bytes().len() as u64, b.sha256(), crate::authority::MAX_BYTES).unwrap();
        match convert_packet(&snap, PacketKind::Foliage, &|_| false) {
            Err(crate::encoded::Error::Invalid(why)) => assert_eq!(why, "raw24 draw after the first stride-20 foliage draw"),
            other => panic!("expected the bit-31 contiguity refusal, got {:?}", other.map(|_| ())),
        }
    }
}

#[cfg(test)]
mod payload_share_switch_tests {
    #[test]
    fn payload_share_switch_parsing() {
        assert!(super::payload_share_switch(None));
        assert!(super::payload_share_switch(Some("1")));
        assert!(!super::payload_share_switch(Some("0")));
        assert!(!super::payload_share_switch(Some(" 0 ")));
    }
}

#[cfg(test)]
mod empty_terrain_tests {
    use super::*;
    use crate::renderer_prep::{Profile, packet_banks};
    const BANK: usize = 28 * 1536;
    /// A texture-free bank packet: terrain of `tnv` vertices / `tni` indices, one Standard draw of
    /// `mnv` raw20 vertices and 3 indices, no point record.
    fn packet(tnv: u32, tni: u32, mnv: u32) -> Vec<u8> {
        let mut b = b"BMMP2101".to_vec();
        let put = |b: &mut Vec<u8>, v: u32| b.extend(v.to_le_bytes());
        for v in [1920, 1080, tnv, tni, 1] {
            put(&mut b, v);
        }
        b.extend(vec![7u8; BANK]);
        b.extend(vec![1u8; tnv as usize * 28]);
        b.extend(vec![0u8; tni as usize * 4]);
        put(&mut b, 0);
        put(&mut b, mnv);
        put(&mut b, 3);
        b.extend(vec![5u8; BANK]);
        b.extend(vec![2u8; mnv as usize * 20]);
        b.extend(vec![0u8; 12]);
        put(&mut b, 0);
        put(&mut b, 0);
        b
    }
    fn convert(p: &[u8]) -> Result<ConvertedPacket> {
        let a = d2r_assets::source::AssetBytes::new("realm empty terrain test packet", p.to_vec());
        let snap = Snapshot::admit_bounded(&a, a.bytes().len() as u64, a.sha256(), crate::authority::MAX_BYTES).unwrap();
        convert_packet(&snap, PacketKind::Bank, &|_| false)
    }
    /// A normal window's packet (terrain with vertices) converts byte-exact and
    /// walks at the same bank offsets as before the empty-terrain hook; the empty terrain mesh (no
    /// vertex, no index) converts and walks with its whole bank; a terrain with indices but no
    /// vertex and a Standard draw without vertices stay refused.
    #[test]
    fn normal_packets_unchanged_and_only_the_empty_terrain_mesh_is_admitted() {
        let normal = packet(3, 3, 3);
        assert_eq!(convert(&normal).unwrap().thin.bytes(), &normal[..]);
        assert_eq!(packet_banks(&normal, Profile::SourceBank).unwrap(), vec![28, 28 + BANK + 3 * 28 + 12 + 4 + 8]);
        let empty = packet(0, 0, 3);
        assert!(crate::renderer_prep::empty_terrain(0, 0) && !crate::renderer_prep::empty_terrain(0, 3));
        assert_eq!(convert(&empty).unwrap().thin.bytes(), &empty[..]);
        assert_eq!(packet_banks(&empty, Profile::SourceBank).unwrap(), vec![28, 28 + BANK + 4 + 8]);
        for refused in [packet(0, 3, 3), packet(3, 3, 0), packet(0, 0, 0)] {
            assert!(convert(&refused).is_err());
            assert!(packet_banks(&refused, Profile::SourceBank).is_err());
        }
    }
}

#[cfg(test)]
mod loadperf_tests {
    use super::*;
    use crate::snapshot::SharedOwner;
    use std::sync::Arc;

    /// The composite identity names the same split (thin, assets, spans,
    /// texture uses, payloads) as the whole-stream SHA-256 conversion, is stable, and is carried
    /// under its own label.
    #[test]
    fn composite_identity_keeps_the_split_and_is_stable() {
        let packet = PacketSpans::resident_test_packet();
        let bytes = packet.convert(PacketKind::Bank, &|_| false).unwrap();
        let a = packet.convert_generated(PacketKind::Bank, &|_| false, true).unwrap();
        let b = PacketSpans::resident_test_packet().convert_generated(PacketKind::Bank, &|_| false, true).unwrap();
        assert_eq!(a.metadata, b.metadata);
        for key in ["schema", "thin", "assets", "spans", "textureUses", "qualification"] {
            assert_eq!(a.metadata[key], bytes.metadata[key], "{key}");
        }
        assert_eq!(a.thin.sha256(), bytes.thin.sha256());
        assert_eq!(a.payloads.iter().map(|p| p.0).collect::<Vec<_>>(), bytes.payloads.iter().map(|p| p.0).collect::<Vec<_>>());
        assert_eq!(a.metadata["legacy"]["bytes"], bytes.metadata["legacy"]["bytes"]);
        assert_ne!(a.metadata["legacy"]["sha256"], bytes.metadata["legacy"]["sha256"]);
        let sha = crate::authority::parse_sha(a.metadata["legacy"]["sha256"].as_str().unwrap()).unwrap();
        assert_eq!(a.metadata["legacy"]["path"], crate::encoded::composite_label(&sha));
        // Without the switch the generated conversion is the whole-stream one.
        let off = packet.convert_generated(PacketKind::Bank, &|_| false, false).unwrap();
        assert_eq!(off.metadata, bytes.metadata);
    }

    /// The composite identity changes with the thin, a span and a payload.
    #[test]
    fn composite_identity_binds_thin_spans_and_payloads() {
        let id = |thin: u8, payload: &str, offset: u64| {
            let mut id = crate::encoded::CompositeIdentity::new(100, &[thin; 32], 60);
            id.span(None, 0, 60);
            id.span(Some(("asset", payload)), offset, 40);
            id.finish()
        };
        let base = id(1, "aa", 0);
        assert_eq!(base, id(1, "aa", 0));
        assert_ne!(base, id(2, "aa", 0));
        assert_ne!(base, id(1, "ab", 0));
        assert_ne!(base, id(1, "aa", 8));
    }

    /// A memoised payload SHA-256 is the SHA-256 of the subresources in
    /// order, for a use that is one range of a shared owner and for any other use.
    #[test]
    fn memoised_payload_sha_is_the_hash_of_the_subresources() {
        let data: Vec<u8> = (0..4096u32).map(|i| (i * 31 % 251) as u8).collect();
        let want: [u8; 32] = Sha256::digest(&data[16..1040]).into();
        let owner: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(data.clone());
        let all = (*owner).as_ref();
        let u = Use { header_at: 0, header: [0; 8], subresources: vec![(0, &all[16..528]), (520, &all[528..1040])], first_level: None };
        let runs = [(SharedOwner::Owner(owner.clone()), 16..1040)];
        let mut local = std::collections::HashMap::new();
        let before = thread_payload_sha_memo_stats();
        assert_eq!(payload_sha(&u, Some(&runs), &mut local, true), want);
        assert_eq!(payload_sha(&u, Some(&runs), &mut local, true), want);
        assert!(local.is_empty(), "an owner range uses the process memo");
        let after = thread_payload_sha_memo_stats();
        assert!(after[1] - before[1] >= 1024, "the second call is served from the memo");
        // Another range of the same owner is other content.
        let v = Use { header_at: 0, header: [0; 8], subresources: vec![(0, &all[0..1024])], first_level: None };
        let other: [u8; 32] = Sha256::digest(&data[..1024]).into();
        assert_eq!(payload_sha(&v, Some(&[(SharedOwner::Owner(owner.clone()), 0..1024)]), &mut local, true), other);
        // No shared owner: memoised by the subresource addresses within the split.
        assert_eq!(payload_sha(&u, None, &mut local, true), want);
        assert_eq!(local.len(), 1);
        assert_eq!(payload_sha(&u, None, &mut local, true), want);
        assert_eq!(payload_sha(&u, None, &mut local, false), want);
    }

    /// loadperf Report 70 (CPU test): `D2R_SPLIT_FAST_DEDUP` parallel payload SHA prepass +
    /// duplicate-Use zero-JSON fast path produces byte-for-byte identical metadata, thin SHA-256,
    /// and payload snapshots across both resident 0-byte uses and large (>256 KiB) duplicated textures.
    #[test]
    fn split_fast_dedup_matches_legacy_byte_for_byte() {
        // 1) Resident test packet (includes 0-byte ring slots 35/36).
        let pkt = PacketSpans::resident_test_packet();
        let legacy = {
            SPLIT_FAST_DEDUP_TEST.with(|c| c.set(false));
            let res = pkt.convert_generated(PacketKind::Bank, &|_| false, true).unwrap();
            SPLIT_FAST_DEDUP_TEST.with(|c| c.set(true));
            res
        };
        let fast = pkt.convert_generated(PacketKind::Bank, &|_| false, true).unwrap();
        assert_eq!(fast.metadata, legacy.metadata);
        assert_eq!(fast.thin.sha256(), legacy.thin.sha256());
        assert_eq!(
            fast.payloads.iter().map(|(s, b)| (*s, b.as_ref().map(|x| x.sha256()))).collect::<Vec<_>>(),
            legacy.payloads.iter().map(|(s, b)| (*s, b.as_ref().map(|x| x.sha256()))).collect::<Vec<_>>(),
        );

        // 2) Synthetic flat BMMP2101 packet with >256 KiB across 3 distinct textures + duplicates
        //    to exercise both parallel scoped hashing (`n_threads > 1`) and `seen_decl` cache hits.
        let mut raw = Vec::new();
        raw.extend_from_slice(b"BMMP2101");
        for w in [128u32, 128, 3, 3, 2] {
            raw.extend_from_slice(&w.to_le_bytes());
        }
        // Terrain mesh: 28 * 1536 bank + 3 * 28 verts + 3 * 4 indices.
        raw.extend_from_slice(&vec![0u8; 28 * 1536 + 3 * 28 + 3 * 4]);
        let tex_a: Vec<u8> = (0..(256 * 256 * 4u32)).map(|i| (i.wrapping_mul(17) & 0xff) as u8).collect();
        let tex_b: Vec<u8> = (0..(256 * 256 * 4u32)).map(|i| (i.wrapping_mul(31).wrapping_add(7) & 0xff) as u8).collect();
        let tex_c: Vec<u8> = (0..(128 * 128 * 4u32)).map(|i| (i.wrapping_mul(53).wrapping_add(3) & 0xff) as u8).collect();
        let push_tex_block = |buf: &mut Vec<u8>, entries: &[(u32, u32, &[u8])]| {
            buf.extend_from_slice(&(entries.len() as u32).to_le_bytes());
            for &(slot, dim, data) in entries {
                // header: [stage, slot, kind=2(2D), w=dim, h=dim, layers=1, mips=1, format=28(RGBA8)]
                let h = [2u32, slot, 2, dim, dim, 1, 1, 28];
                for word in h {
                    buf.extend_from_slice(&word.to_le_bytes());
                }
                buf.extend_from_slice(&(data.len() as u64).to_le_bytes());
                buf.extend_from_slice(data);
            }
        };
        // Terrain textures: tex_a + duplicate tex_a + tex_b.
        push_tex_block(&mut raw, &[(0, 256, &tex_a), (1, 256, &tex_a), (2, 256, &tex_b)]);
        // 2 model draws reusing tex_a, tex_b, and introducing tex_c twice.
        for draw_tex in [&[(0u32, 256u32, tex_a.as_slice()), (1, 128, tex_c.as_slice())][..], &[(0, 256, tex_b.as_slice()), (1, 128, tex_c.as_slice())][..]] {
            raw.extend_from_slice(&3u32.to_le_bytes());
            raw.extend_from_slice(&3u32.to_le_bytes());
            raw.extend_from_slice(&vec![0u8; 28 * 1536 + 3 * 20 + 3 * 4]);
            push_tex_block(&mut raw, draw_tex);
        }
        // 0 point records.
        raw.extend_from_slice(&0u32.to_le_bytes());
        let snap = ContentStore::admit("test://split_fast_dedup", Arc::<[u8]>::from(raw)).unwrap();

        let legacy2 = {
            SPLIT_FAST_DEDUP_TEST.with(|c| c.set(false));
            let res = convert_packet(&snap, PacketKind::Bank, &|_| false).unwrap();
            SPLIT_FAST_DEDUP_TEST.with(|c| c.set(true));
            res
        };
        let fast2 = convert_packet(&snap, PacketKind::Bank, &|_| false).unwrap();
        assert_eq!(fast2.metadata, legacy2.metadata);
        assert_eq!(fast2.thin.sha256(), legacy2.thin.sha256());
        assert_eq!(fast2.payloads.len(), 3);
        assert_eq!(
            fast2.payloads.iter().map(|(s, b)| (*s, b.as_ref().map(|x| x.sha256()))).collect::<Vec<_>>(),
            legacy2.payloads.iter().map(|(s, b)| (*s, b.as_ref().map(|x| x.sha256()))).collect::<Vec<_>>(),
        );
    }

    /// loadperf Report 74 (CPU test): `D2R_SPLIT_MEMO_ALL` memoises `< 7/8` sub-ranges of
    /// `SharedOwner::Bytes` (e.g. `base.globals` slices) and 2-run `[u4, u6]` ring outputs across
    /// splits with bit-identical SHAs vs `=0`, and immediately sweeps dead `Weak<[u8]>` entries.
    #[test]
    fn split_memo_all_covers_subrange_and_two_run_rings() {
        // 1) Sub-range (< 7/8) of a single `Arc<[u8]>` container (models `base.globals`).
        let big: Arc<[u8]> = Arc::from((0..8192u32).map(|i| ((i * 19 + 5) & 0xff) as u8).collect::<Vec<u8>>());
        let sub_want: [u8; 32] = Sha256::digest(&big[100..1124]).into();
        let u_sub = Use { header_at: 0, header: [0; 8], subresources: vec![(0, &big[100..1124])], first_level: None };
        let sub_runs = [(SharedOwner::Bytes(big.clone()), 100..1124)];
        let mut local1 = std::collections::HashMap::new();
        let mut local2 = std::collections::HashMap::new();
        let before = thread_payload_sha_memo_stats();
        assert_eq!(payload_sha(&u_sub, Some(&sub_runs), &mut local1, true), sub_want);
        assert_eq!(payload_sha(&u_sub, Some(&sub_runs), &mut local2, true), sub_want);
        let after = thread_payload_sha_memo_stats();
        assert_eq!(after[0] - before[0], 1024, "first split hashes the sub-range once");
        assert_eq!(after[1] - before[1], 1024, "second split must hit BYTES_OWNER_MEMO");
        assert!(local2.is_empty(), "cross-split hit must not populate per-split local memo");

        // 2) 2-run ring output (`[u4, u6]`) across two separate splits (Bank + Foliage).
        let u4: Arc<[u8]> = Arc::from((0..2048u32).map(|i| ((i * 7 + 1) & 0xff) as u8).collect::<Vec<u8>>());
        let u6: Arc<[u8]> = Arc::from((0..512u32).map(|i| ((i * 13 + 3) & 0xff) as u8).collect::<Vec<u8>>());
        let mut ring_h = Sha256::new();
        ring_h.update(&u4[16..2048]);
        ring_h.update(&u6[16..512]);
        let ring_want: [u8; 32] = ring_h.finalize().into();
        let u_ring = Use {
            header_at: 0,
            header: [0; 8],
            subresources: vec![(0, &u4[16..2048]), (2032, &u6[16..512])],
            first_level: None,
        };
        let ring_runs = [
            (SharedOwner::Bytes(u4.clone()), 16..2048),
            (SharedOwner::Bytes(u6.clone()), 16..512),
        ];
        let b2 = thread_payload_sha_memo_stats();
        assert_eq!(payload_sha(&u_ring, Some(&ring_runs), &mut std::collections::HashMap::new(), true), ring_want);
        assert_eq!(payload_sha(&u_ring, Some(&ring_runs), &mut std::collections::HashMap::new(), true), ring_want);
        let a2 = thread_payload_sha_memo_stats();
        assert_eq!(a2[0] - b2[0], (2032 + 496) as u64, "first split hashes the ring once");
        assert_eq!(a2[1] - b2[1], (2032 + 496) as u64, "second split must hit MULTI_OWNER_MEMO");

        // 3) Rollback (`SPLIT_MEMO_ALL_TEST=false`) produces the exact same digest.
        SPLIT_MEMO_ALL_TEST.with(|c| c.set(false));
        let off_sub = payload_sha(&u_sub, Some(&sub_runs), &mut std::collections::HashMap::new(), true);
        let off_ring = payload_sha(&u_ring, Some(&ring_runs), &mut std::collections::HashMap::new(), true);
        SPLIT_MEMO_ALL_TEST.with(|c| c.set(true));
        assert_eq!(off_sub, sub_want);
        assert_eq!(off_ring, ring_want);

        // 4) Dropping a temporary `Arc<[u8]>` + inserting another entry sweeps its weak ref immediately.
        let temp: Arc<[u8]> = Arc::from(vec![42u8; 256]);
        let temp_key = (Arc::as_ptr(&temp) as *const u8 as usize, 0, 256);
        let temp_weak = WeakSharedOwner::Bytes(Arc::downgrade(&temp));
        bytes_memo_insert(temp_key, temp_weak, [1u8; 32]);
        assert_eq!(bytes_memo_get(&temp_key), Some([1u8; 32]));
        drop(temp);
        assert_eq!(bytes_memo_get(&temp_key), None, "dropped Arc<[u8]> must never be returned");
        let fresh: Arc<[u8]> = Arc::from(vec![99u8; 64]);
        let fresh_key = (Arc::as_ptr(&fresh) as *const u8 as usize, 0, 64);
        bytes_memo_insert(fresh_key, WeakSharedOwner::Bytes(Arc::downgrade(&fresh)), [2u8; 32]);
        let still_present = BYTES_OWNER_MEMO.lock().unwrap().as_ref().is_some_and(|m| m.contains_key(&temp_key));
        assert!(!still_present, "dead Weak<[u8]> must be swept immediately on next insert");

        // 5) Concurrent single-flight on 2-run `[u4, u6]` (Bank + Foliage racing on barrier):
        //    both threads get the exact SHA-256 and only 1x is hashed!
        //    Each thread reports its own counts: the process counters also take the payloads other tests of this
        //    binary hash at the same time (the former +32 / +80 byte failures).
        let r0: Arc<[u8]> = Arc::from(vec![77u8; 65536]);
        let r1: Arc<[u8]> = Arc::from(vec![88u8; 16384]);
        let mut exp = Sha256::new();
        exp.update(&r0[16..65536]);
        exp.update(&r1[16..16384]);
        let exp_sha: [u8; 32] = exp.finalize().into();
        let barrier = Arc::new(std::sync::Barrier::new(4));
        let per_thread: Vec<[u64; 2]> = std::thread::scope(|sc| {
            let workers: Vec<_> = (0..4)
                .map(|_| {
                    let r0 = r0.clone();
                    let r1 = r1.clone();
                    let b = barrier.clone();
                    sc.spawn(move || {
                        let u = Use {
                            header_at: 0,
                            header: [0; 8],
                            subresources: vec![(0, &r0[16..65536]), (65520, &r1[16..16384])],
                            first_level: None,
                        };
                        let runs = [
                            (SharedOwner::Bytes(r0.clone()), 16..65536),
                            (SharedOwner::Bytes(r1.clone()), 16..16384),
                        ];
                        b.wait();
                        let before = thread_payload_sha_memo_stats();
                        assert_eq!(payload_sha(&u, Some(&runs), &mut std::collections::HashMap::new(), true), exp_sha);
                        let after = thread_payload_sha_memo_stats();
                        [after[0] - before[0], after[1] - before[1]]
                    })
                })
                .collect();
            workers.into_iter().map(|w| w.join().unwrap()).collect()
        });
        let ring_len = (65536 - 16 + 16384 - 16) as u64;
        let hashed: u64 = per_thread.iter().map(|s| s[0]).sum();
        let memoised: u64 = per_thread.iter().map(|s| s[1]).sum();
        assert_eq!(hashed, ring_len, "4 concurrent threads must hash the ring payload exactly ONCE: {per_thread:?}");
        assert_eq!(per_thread.iter().filter(|s| *s == &[ring_len, 0]).count(), 1, "one thread hashes: {per_thread:?}");
        assert_eq!(memoised, 3 * ring_len, "3 waiting threads must hit single-flight memo: {per_thread:?}");
    }

    fn memo_pair() -> [(SharedOwner, std::ops::Range<usize>); 2] {
        [
            (SharedOwner::Bytes(vec![7; 80].into()), 16..80),
            (SharedOwner::Bytes(vec![9; 32].into()), 16..32),
        ]
    }

    #[test]
    fn split_memo_sweep_default_and_opt_out() {
        let default = SplitMemoRelease::from_switches(None, None).unwrap();
        assert!(default.sweep && !default.stats);
        assert!(SplitMemoRelease::from_switches(Some("0"), None).is_none());
        let control = SplitMemoRelease::from_switches(Some(" 0 "), Some(" 1 ")).unwrap();
        assert!(!control.sweep && control.stats);
        let measured = SplitMemoRelease::from_switches(None, Some("1")).unwrap();
        assert!(measured.sweep && measured.stats);
    }

    #[test]
    fn split_memo_sweep_default_stops_retrying_when_empty() {
        let pass = SplitMemoRelease::from_switches(None, None).unwrap();
        let memo = std::sync::Mutex::new(None);
        assert!(!pass.after_release_in(&memo));
        let runs = memo_pair();
        let (key, owners): (MultiOwnerKey, Vec<_>) =
            runs.iter().map(|(o, r)| shared_owner_key_weak(o, r)).unzip();
        let mut map = MultiOwnerMemo::new();
        map.insert(key, (owners, MemoSlot::Ready([1; 32])));
        *memo.lock().unwrap() = Some(map);
        assert!(pass.after_release_in(&memo), "a live pair can expire later");
        assert_eq!(memo.lock().unwrap().as_ref().unwrap().len(), 1);
        drop(runs);
        assert!(!pass.after_release_in(&memo), "the last expired pair needs no retry");
        assert!(memo.lock().unwrap().as_ref().unwrap().is_empty());
        assert!(!pass.after_release_in(&memo));
    }

    #[test]
    fn split_memo_sweep_last_view_and_readmission() {
        let store = ContentStore::new();
        let expected = [[7u8; 64].as_slice(), &[9; 16]].concat();
        let digest: [u8; 32] = Sha256::digest(&expected).into();
        for _ in 0..2 {
            let runs = memo_pair();
            let key: MultiOwnerKey = runs.iter().map(|(o, r)| shared_owner_key_weak(o, r).0).collect();
            let u = Use {
                header_at: 0, header: [0; 8], first_level: None,
                subresources: vec![(0, &runs[0].0.all()[16..]), (64, &runs[1].0.all()[16..])],
            };
            let before = thread_payload_sha_memo_stats();
            assert_eq!(payload_sha(&u, Some(&runs), &mut Default::default(), true), digest);
            inspect_multi_memo(&MULTI_OWNER_MEMO, true, false);
            assert_eq!(payload_sha(&u, Some(&runs), &mut Default::default(), true), digest);
            let after = thread_payload_sha_memo_stats();
            assert_eq!([after[0] - before[0], after[1] - before[1]], [80, 80]);

            let snap = Snapshot::hashed_in_process_ranges("pair", runs, digest, 80).unwrap();
            let view = store.insert(snap).unwrap();
            assert!(store.retain(&digest).unwrap());
            assert!(store.take(&digest).unwrap().is_none());
            drop(store.take(&digest).unwrap().unwrap());
            let present = || MULTI_OWNER_MEMO.lock().unwrap().as_ref().unwrap().contains_key(&key);
            inspect_multi_memo(&MULTI_OWNER_MEMO, true, false);
            assert!(present(), "the last snapshot still borrows both runs");
            let mut out = [0; 80];
            assert!(view.read_exact_at(0, &mut out));
            assert_eq!(out.as_slice(), expected.as_slice());
            drop(view);
            inspect_multi_memo(&MULTI_OWNER_MEMO, true, false);
            assert!(!present(), "no further claim is needed to retire this key");
        }
    }

    #[test]
    fn split_memo_sweep_census_and_in_flight_waiter() {
        // Isolate exact counts from concurrent packet tests using the process memo.
        let mut map = MultiOwnerMemo::new();
        let runs = memo_pair();
        let parts = || -> (MultiOwnerKey, Vec<WeakSharedOwner>) {
            runs.iter().map(|(o, r)| shared_owner_key_weak(o, r)).unzip()
        };
        let (key, owners) = parts();
        let ClaimResult::Claimed(gate) = multi_memo_claim(&mut map, key.clone(), owners) else { panic!() };
        let (_, owners) = parts();
        let ClaimResult::Wait(waiter) = multi_memo_claim(&mut map, key.clone(), owners) else { panic!() };
        assert!(Arc::ptr_eq(&gate, &waiter));
        let (mut reversed, mut owners) = parts();
        reversed.reverse();
        owners.reverse();
        map.insert(reversed.clone(), (owners, MemoSlot::Ready([1; 32])));
        // Two ready entries refer to the same plane. Only one owner survives.
        let (mut partial, owners) = parts();
        partial[1].1 += 1;
        map.insert(partial, (owners, MemoSlot::Ready([2; 32])));
        let survivor = runs[0].0.clone();
        drop(runs);
        let memo = std::sync::Mutex::new(Some(map));
        let control = inspect_multi_memo(&memo, false, true);
        assert_eq!((control.live_ready, control.dead_ready, control.in_flight), (0, 2, 1));
        assert_eq!(control.removed, 0);
        assert_eq!(control.planes.len(), 4);
        for flight in [false, true] {
            assert_eq!(control.planes[&(flight, key[0].0)], (80, true));
            assert_eq!(control.planes[&(flight, key[1].0)], (32, false));
        }
        drop(survivor);
        let swept = std::thread::scope(|scope| {
            let worker = scope.spawn(|| waiter.wait());
            let swept = inspect_multi_memo(&memo, true, true);
            gate.complete([3; 32]);
            assert_eq!(worker.join().unwrap(), [3; 32]);
            swept
        });
        assert_eq!(swept.dead_ready, 2, "the control pass left both entries in place");
        assert_eq!(swept.removed, 2);
        assert!(swept.planes.values().all(|&(_, live)| !live));
        assert_eq!(inspect_multi_memo(&memo, true, false).dead_ready, 0);
        let pass = SplitMemoRelease::from_switches(None, None).unwrap();
        assert!(pass.after_release_in(&memo), "a pending publication still warrants a retry");
        let guard = memo.lock().unwrap();
        let map = guard.as_ref().unwrap();
        assert!(!map.contains_key(&reversed));
        assert!(matches!(map.get(&key), Some((_, MemoSlot::InFlight(g))) if Arc::ptr_eq(g, &gate)));
    }
}

#[cfg(test)]
mod stage_digests_tests {
    use super::*;

    /// Runs `f` with this thread's logical identity set to `composite` (restored afterwards).
    fn with_composite<T>(composite: bool, f: impl FnOnce() -> T) -> T {
        let prior = COMPOSITE_TEST.with(|c| c.replace(composite));
        let out = f();
        COMPOSITE_TEST.with(|c| c.set(prior));
        out
    }

    /// The digests a stage
    /// cache stores at build time are the split's own (thin, payload per use, asset id per use,
    /// composite logical identity, metadata JSON); recorded for the restored thin allocation, a
    /// split takes all of them instead of hashing and gives the same metadata, thin identity and
    /// payloads, and names the metadata JSON by its stored SHA-256.
    #[test]
    fn stored_stage_digests_give_the_same_split_without_hashing() {
        let packet = PacketSpans::resident_test_packet();
        let thin = packet.thin().contiguous_bytes().expect("test packet thin is one allocation").clone();
        let live = packet.convert_generated(PacketKind::Bank, &|_| false, true).unwrap();
        assert_eq!(live.metadata_sha, None, "a split that hashed carries no stored metadata digest");
        let digests = with_composite(true, || stage_digests(&packet, PacketKind::Bank)).unwrap();
        assert_eq!(digests.thin, live.thin.sha256());
        assert_eq!((digests.composite, digests.resident, digests.revision), (true, packet.resident, STAGE_DIGESTS_REVISION));
        assert_eq!(hex(digests.logical), live.metadata["legacy"]["sha256"].as_str().unwrap());
        assert_eq!(digests.uses.len(), 3, "two resident ring uses and one texture");
        let ids: Vec<String> = digests.ids.iter().map(hex).collect();
        let live_ids: Vec<&str> = live.metadata["textureUses"].as_array().unwrap().iter().map(|u| u["asset"].as_str().unwrap()).collect();
        assert_eq!(ids, live_ids, "the asset ids of the split, in use order");
        let carried: Vec<[u8; 32]> = digests.uses.iter().filter(|u| u.0 > 0).map(|u| u.1).collect();
        assert_eq!(carried, live.payloads.iter().map(|p| p.0).collect::<Vec<_>>());
        assert_eq!(carried, vec![<[u8; 32]>::from(Sha256::digest([71u8; 16]))]);
        assert_eq!(digests.metadata, <[u8; 32]>::from(Sha256::digest(serde_json::to_vec(&live.metadata).unwrap())));
        check_stage_digests(&packet, PacketKind::Bank, &digests).expect_err("built for the composite identity; this thread uses the whole stream");
        with_composite(true, || check_stage_digests(&packet, PacketKind::Bank, &digests)).unwrap();

        note_stage_digests(&thin, PacketKind::Bank, digests.clone());
        let before = STORED_TEST.with(|c| c.get());
        let stored = packet.convert_generated(PacketKind::Bank, &|_| false, true).unwrap();
        assert_eq!(STORED_TEST.with(|c| c.get()) - before, 16, "the texture payload SHA-256 is the stored one");
        assert_eq!(stored.metadata, live.metadata);
        assert_eq!(stored.metadata_sha, Some(digests.metadata));
        assert_eq!(stored.thin.sha256(), live.thin.sha256());
        for ((a, pa), (b, pb)) in stored.payloads.iter().zip(&live.payloads) {
            assert_eq!((a, pa.as_ref().map(|s| s.bytes().to_vec())), (b, pb.as_ref().map(|s| s.bytes().to_vec())));
        }
        // Built for the composite identity: a whole-stream request is a misfit, not a hash.
        assert!(packet.convert_generated(PacketKind::Bank, &|_| false, false).is_err());
        assert!(packet.convert(PacketKind::Bank, &|_| false).is_err());
        // Recorded for another kind only: not used.
        assert!(stored_digests(Some(&packet), PacketKind::Foliage).is_none());
    }

    /// With the whole-stream logical identity the build records the
    /// whole-stream SHA-256, and a restored packet's split takes it (no whole-stream hash).
    #[test]
    fn stored_whole_stream_identity_is_taken_without_hashing() {
        let packet = PacketSpans::resident_test_packet();
        let thin = packet.thin().contiguous_bytes().unwrap().clone();
        let live = packet.convert(PacketKind::Bank, &|_| false).unwrap();
        let digests = with_composite(false, || stage_digests(&packet, PacketKind::Bank)).unwrap();
        assert!(!digests.composite);
        let mut whole = Sha256::new();
        for chunk in packet.chunks() {
            whole.update(chunk);
        }
        assert_eq!(digests.logical, <[u8; 32]>::from(whole.finalize()));
        note_stage_digests(&thin, PacketKind::Bank, digests.clone());
        let stored = packet.convert(PacketKind::Bank, &|_| false).unwrap();
        assert_eq!(stored.metadata, live.metadata);
        assert_eq!(stored.metadata_sha, Some(digests.metadata));
        let generated = packet.convert_generated(PacketKind::Bank, &|_| false, false).unwrap();
        assert_eq!(generated.metadata, live.metadata);
        assert!(packet.convert_generated(PacketKind::Bank, &|_| false, true).is_err(), "composite requested");
    }

    /// Stored digests that do not fit the walked packet (a use of
    /// another byte total, a missing use or asset id, another revision or resident ring) are an
    /// error on the load path, never a fallback to hashing; digests recorded for another
    /// allocation of equal bytes are not found.
    #[test]
    fn stored_stage_digests_of_another_shape_are_refused() {
        let packet = PacketSpans::resident_test_packet();
        let thin = packet.thin().contiguous_bytes().unwrap().clone();
        let good = with_composite(true, || stage_digests(&packet, PacketKind::Bank)).unwrap();
        let mut longer = good.clone();
        longer.uses[2].0 += 1;
        let mut fewer = good.clone();
        fewer.uses.pop();
        let mut fewer_ids = good.clone();
        fewer_ids.ids.pop();
        let mut revision = good.clone();
        revision.revision += 1;
        let mut ring = good.clone();
        ring.resident = None;
        for wrong in [longer, fewer, fewer_ids, revision, ring] {
            with_composite(true, || check_stage_digests(&packet, PacketKind::Bank, &wrong)).expect_err("misfit");
            note_stage_digests(&thin, PacketKind::Bank, wrong);
            let before = STORED_TEST.with(|c| c.get());
            assert!(packet.convert_generated(PacketKind::Bank, &|_| false, true).is_err(), "a misfit is an error");
            assert_eq!(STORED_TEST.with(|c| c.get()), before);
        }
        note_stage_digests(&thin, PacketKind::Bank, good.clone());
        assert!(packet.convert_generated(PacketKind::Bank, &|_| false, true).is_ok());
        let other = PacketSpans::resident_test_packet();
        assert!(stored_digests(Some(&other), PacketKind::Bank).is_none(), "another allocation of equal bytes");
        let copy: std::sync::Arc<[u8]> = thin.to_vec().into();
        note_stage_digests(&copy, PacketKind::Bank, good);
        assert!(stored_digests(Some(&other), PacketKind::Bank).is_none());
    }
}

#[cfg(test)]
mod keyed_thin_tests {
    use super::*;
    use crate::generation::window_packets::packet::{CB_BYTES, MESH_IDS_REVISION};
    use std::sync::Arc;

    const KEYS: [u64; 4] = [11, 22, 33, 44];
    /// Bytes of one draw the upload keys cover: constant bank, 3 rows of `stride`, 3 index words.
    fn covered(stride: usize) -> u64 {
        (CB_BYTES + 3 * stride + 12) as u64
    }
    fn ids(keys: Vec<u64>, draws: Vec<[u32; 3]>) -> Option<Arc<MeshIds>> {
        Some(Arc::new(MeshIds { revision: MESH_IDS_REVISION, keys, draws }))
    }
    /// A two-draw span packet without textures (rows of `stride`: 20 bank, 24 foliage; 3 vertices
    /// and 3 indices per draw; one thin allocation). `terrain` fills the terrain vertex rows (bytes
    /// the keys do not cover); `bank` and `rows` fill the draws' constant banks and vertex rows
    /// (bytes the keys cover). `ids`: the draws' upload keys the packet carries.
    fn packet_with(stride: usize, terrain: u8, bank: u8, rows: u8, ids: Option<Arc<MeshIds>>) -> PacketSpans {
        let mut b = b"BMMP2101".to_vec();
        let put = |b: &mut Vec<u8>, v: u32| b.extend(v.to_le_bytes());
        for v in [16, 16, 3, 3, 2] {
            put(&mut b, v);
        }
        b.extend(vec![7u8; CB_BYTES]);
        b.extend(vec![terrain; 3 * 28]);
        b.extend(vec![0u8; 3 * 4]);
        put(&mut b, 0); // no global texture
        for draw in 0..2u8 {
            put(&mut b, 3);
            put(&mut b, 3);
            b.extend(vec![bank.wrapping_add(draw); CB_BYTES]);
            b.extend(vec![rows; 3 * stride]);
            for i in 0..3 {
                put(&mut b, i);
            }
            put(&mut b, 0); // no texture
        }
        put(&mut b, 0); // no point record
        PacketSpans::from_cache(Arc::from(b), Vec::new(), None).unwrap().with_mesh_ids(ids)
    }
    fn packet(terrain: u8, bank: u8, rows: u8, keys: Option<Vec<u64>>) -> PacketSpans {
        packet_with(20, terrain, bank, rows, keys.and_then(|k| ids(k, vec![[0, 1, 2], [0, 1, 3]])))
    }
    /// The split of a window produced in this process (composite logical identity).
    fn generated(p: &PacketSpans) -> ConvertedPacket {
        p.convert_generated(PacketKind::Bank, &|_| false, true).unwrap()
    }
    fn thin_sha(p: &PacketSpans) -> [u8; 32] {
        let mut h = Sha256::new();
        for chunk in p.chunks() {
            h.update(chunk);
        }
        h.finalize().into()
    }

    /// deps 1209 loadhash (CPU test): identical generated windows get equal keyed thin
    /// names and metadata; the name is labelled as a keyed thin (snapshot provenance and the
    /// `packet.json` thin path) and is not the SHA-256 of the thin; the thin bytes are unchanged.
    #[test]
    fn identical_windows_get_equal_keyed_thin_names() {
        let a = generated(&packet(1, 5, 9, Some(KEYS.to_vec())));
        let b = generated(&packet(1, 5, 9, Some(KEYS.to_vec())));
        assert_eq!(a.thin.sha256(), b.thin.sha256());
        assert_eq!(a.metadata, b.metadata);
        let label = super::super::store::keyed_thin_label(&a.thin.sha256());
        assert!(label.starts_with(super::super::store::KEYED_THIN_PREFIX));
        assert_eq!(a.thin.provenance(), label);
        assert_eq!(a.metadata["thin"]["path"], label.as_str());
        assert_eq!(a.metadata["thin"]["sha256"], hex(a.thin.sha256()).as_str());
        let plain = packet(1, 5, 9, None);
        assert_ne!(a.thin.sha256(), thin_sha(&plain), "a keyed name is not the SHA-256 of the thin");
        assert_eq!(a.thin.bytes(), &plain.thin().contiguous_bytes().unwrap()[..]);
        // The composite logical identity takes the keyed name.
        let legacy = crate::authority::parse_sha(a.metadata["legacy"]["sha256"].as_str().unwrap()).unwrap();
        assert_eq!(a.metadata["legacy"]["path"], crate::encoded::composite_label(&legacy));
        assert_eq!(a.metadata["meshIds1209"]["keys"], json!(KEYS));
    }

    /// deps 1209 loadhash (CPU test): windows that differ only in bytes the keys do not cover
    /// (terrain rows), or in one draw key, get different names. Bytes a key covers are named by the
    /// key and are not read: equal keys over other covered bytes give the same name (the trust the
    /// mesh upload keys already carry).
    #[test]
    fn windows_differing_in_unkeyed_bytes_get_different_names() {
        let base = generated(&packet(1, 5, 9, Some(KEYS.to_vec()))).thin.sha256();
        assert_ne!(base, generated(&packet(2, 5, 9, Some(KEYS.to_vec()))).thin.sha256(), "terrain rows");
        let mut other = KEYS.to_vec();
        other[3] = 45;
        assert_ne!(base, generated(&packet(1, 5, 9, Some(other))).thin.sha256(), "the second draw's bank key");
        let swapped = packet_with(20, 1, 5, 9, ids(KEYS.to_vec(), vec![[0, 1, 3], [0, 1, 2]]));
        assert_ne!(base, generated(&swapped).thin.sha256(), "keys in another draw order");
        assert_eq!(base, generated(&packet(1, 6, 9, Some(KEYS.to_vec()))).thin.sha256(), "constant banks: named by their keys");
        assert_eq!(base, generated(&packet(1, 5, 8, Some(KEYS.to_vec()))).thin.sha256(), "vertex rows: named by their keys");
        // The same draws read as the foliage kind (rows of 24) are another name space.
        let foliage = packet_with(24, 1, 5, 9, ids(KEYS.to_vec(), vec![[0, 1, 2], [0, 1, 3]]));
        let f = foliage.convert_generated(PacketKind::Foliage, &|_| false, true).unwrap();
        assert!(f.thin.provenance().starts_with(super::super::store::KEYED_THIN_PREFIX));
        assert_ne!(base, f.thin.sha256());
    }

    /// deps 1209 loadhash (CPU test): admission of a generated window's thin with keys never
    /// hashes the whole thin: no rope or content-store hash runs, and the keyed name hashes exactly
    /// the bytes the draws' keys do not cover. Without keys (or with keys that do not fit the
    /// packet) the thin is hashed whole and named by its SHA-256, as before.
    #[test]
    fn keyed_admission_does_not_hash_the_whole_thin() {
        let p = packet(1, 5, 9, Some(KEYS.to_vec()));
        let len = p.thin().len() as u64;
        let rope = || crate::snapshot::ROPE_HASHED_TEST.with(|c| c.get());
        let admit = || super::super::store::ADMIT_HASHED_TEST.with(|c| c.get());
        let keyed = || KEYED_HASHED_TEST.with(|c| c.get());
        let (r0, a0, k0) = (rope(), admit(), keyed());
        let stats0 = keyed_thin_stats();
        let c = generated(&p);
        assert_eq!((rope(), admit()), (r0, a0), "no full-thin SHA-256 on the admission path");
        assert_eq!(keyed() - k0, len - 2 * covered(20), "only the uncovered bytes are hashed");
        let stats = keyed_thin_stats();
        assert!(stats[0] > stats0[0] && stats[2] - stats0[2] >= 2 * covered(20));
        assert_eq!(c.thin.len(), len);

        // Fallbacks: no keys, or keys of another draw count: the SHA-256 of the whole thin.
        let wrong = packet_with(20, 1, 5, 9, ids(KEYS.to_vec(), vec![[0, 1, 2]]));
        for p in [packet(1, 5, 9, None), wrong] {
            let (a0, k0) = (admit(), keyed());
            let c = generated(&p);
            assert_eq!(admit() - a0, len, "hashed whole");
            assert_eq!(keyed(), k0);
            assert_eq!(c.thin.sha256(), thin_sha(&p));
            assert_eq!(c.metadata["thin"]["path"], content_label(&thin_sha(&p)).as_str());
        }
    }

    /// deps 1209 loadhash (CPU test): a borrowing thin (a rope of its own bytes and the
    /// constant blocks and vertex rows it repeats) and the copying thin of the same packet get the
    /// same keyed name, and the borrowing one is admitted without a copy and without a hash.
    #[test]
    fn borrowing_and_copying_thins_get_one_keyed_name() {
        let (copy, borrow, _, _) = crate::generation::window_packets::packet::borrow_test_packets();
        let keys = ids(KEYS.to_vec(), vec![[0, 1, 2], [0, 1, 3]]);
        let (copy, borrow) = (copy.with_mesh_ids(keys.clone()), borrow.with_mesh_ids(keys));
        assert!(borrow.thin().pieces().is_some());
        let r0 = crate::snapshot::ROPE_HASHED_TEST.with(|c| c.get());
        let b = generated(&borrow);
        assert_eq!(crate::snapshot::ROPE_HASHED_TEST.with(|c| c.get()), r0, "the rope is not hashed");
        let c = generated(&copy);
        assert_eq!(b.thin.sha256(), c.thin.sha256());
        assert_eq!(b.metadata, c.metadata);
        assert_eq!(b.thin.materialized_bytes(), 0, "admitted without a copy");
        assert!(b.thin.provenance().starts_with(super::super::store::KEYED_THIN_PREFIX));
    }

    /// deps 1209 loadhash (CPU test): the keyed name is only for a window produced in this
    /// process. A whole-stream (byte-reference) split keeps the SHA-256 thin and content label even
    /// with keys, and a stage cache build stores the SHA-256 of the thin bytes as its thin digest
    /// (never a keyed name).
    #[test]
    fn byte_reference_split_and_stage_build_keep_the_thin_sha() {
        let p = packet(1, 5, 9, Some(KEYS.to_vec()));
        let sha = thin_sha(&p);
        let bytes = p.convert(PacketKind::Bank, &|_| false).unwrap();
        assert_eq!(bytes.thin.sha256(), sha);
        assert_eq!(bytes.metadata["thin"]["path"], content_label(&sha).as_str());
        for composite in [false, true] {
            let prior = COMPOSITE_TEST.with(|c| c.replace(composite));
            let digests = stage_digests(&p, PacketKind::Bank);
            COMPOSITE_TEST.with(|c| c.set(prior));
            assert_eq!(digests.unwrap().thin, sha, "composite {composite}");
        }
    }

    /// deps 1209 loadhash (CPU test): a generated window whose packets carry keys is admitted
    /// with keyed thin names, validates (the composite logical identity is recomputed from the
    /// stored keyed name in `encoded::resolve_packet`), and an identical window shares the thin
    /// entries in the content store.
    #[test]
    fn keyed_window_admits_validates_and_shares_its_thins() {
        use super::super::{GeneratedWindow, GeneratedWorld, StreamPacket, WindowKey};
        let prior = COMPOSITE_TEST.with(|c| c.replace(true));
        let result = (|| -> Result<()> {
            let world = GeneratedWorld::new(&json!("keyed thin 1209"))?;
            let input: Arc<[u8]> = vec![42].into();
            let label = content_label(&Sha256::digest(&input).into());
            let mut runtime = b"D2GRRUN1".to_vec();
            runtime.extend_from_slice(&(label.len() as u32).to_le_bytes());
            runtime.extend_from_slice(label.as_bytes());
            let bank = || packet(1, 5, 9, Some(KEYS.to_vec()));
            let foliage = || packet_with(24, 3, 5, 9, ids(KEYS.to_vec(), vec![[0, 1, 2], [0, 1, 3]]));
            let window = |x| GeneratedWindow {
                key: WindowKey { x, z: 0 },
                bank: StreamPacket::Spans(bank()),
                foliage: StreamPacket::Spans(foliage()),
                grass_runtime: Arc::<[u8]>::from(runtime.as_slice()).into(),
                grass_input: input.clone(),
                source_wind: vec![7].into(),
                grass_input_label: None,
                provenance: json!("fixture"),
            };
            let names = [
                generated(&bank()).thin.sha256(),
                foliage().convert_generated(PacketKind::Foliage, &|_| false, true)?.thin.sha256(),
            ];
            let (key, row) = world.add_stream_window(window(0))?;
            let mut content = world.content();
            for name in &names {
                let thin = content.get(name)?.expect("the keyed thin is held under its name");
                assert!(thin.provenance().starts_with(super::super::store::KEYED_THIN_PREFIX));
            }
            world.validator().validate(&mut content, &key, &row, None)?;
            let (_, entries) = content.stats()?;
            let (key2, row2) = world.add_stream_window(window(16))?;
            world.validator().validate(&mut content, &key2, &row2, None)?;
            assert_eq!(content.stats()?.1, entries, "the identical window shares every entry");
            assert_eq!(row2["inputs"], row["inputs"]);
            Ok(())
        })();
        COMPOSITE_TEST.with(|c| c.set(prior));
        result.unwrap();
    }
}
