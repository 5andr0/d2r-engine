//! Pixel levels retain their immutable source allocation across emission and admission.
//! Thin offsets mark where each nonempty level belongs in the patched wire stream.
use super::{BasePacket, PacketOut, Result, TextureFile, err};
use crate::snapshot::SharedOwner;
use std::{ops::Range, sync::Arc};

#[derive(Clone)]
pub(super) enum Level {
    Bytes(Arc<[u8]>, Range<usize>),
    Texture(Arc<TextureFile>, usize),
    Static(&'static [u8]),
    /// perfb PF3: a level restored into the packet's level arena (every level of a cached
    /// stage packet, each texture's levels back to back).
    Arena(Arc<[u8]>, Range<usize>),
}

impl Level {
    pub(super) fn bytes(&self) -> &[u8] {
        match self {
            Self::Bytes(bytes, range) | Self::Arena(bytes, range) => &bytes[range.clone()],
            Self::Texture(texture, index) => texture.level(*index),
            Self::Static(bytes) => bytes,
        }
    }

    /// The allocation holding this level, the level's range in it, and whether a payload may
    /// borrow the allocation only when it fills most of it (`true` except for an arena, which
    /// holds the packet's levels and nothing else).
    fn source(&self) -> Option<(SharedOwner, Range<usize>, bool)> {
        match self {
            Self::Bytes(bytes, range) => Some((SharedOwner::Bytes(bytes.clone()), range.clone(), true)),
            Self::Arena(bytes, range) => Some((SharedOwner::Bytes(bytes.clone()), range.clone(), false)),
            Self::Texture(texture, index) => {
                let (start, len) = *texture.levels.get(*index)?;
                Some((SharedOwner::Owner(texture.clone()), start..start + len, true))
            }
            Self::Static(_) => None,
        }
    }
}

/// perfb PF3: the thin bytes of a streamed packet (the wire stream without its pixel
/// levels). `own` holds the bytes the emitter wrote. When the packet borrows, `pieces` lists the
/// whole thin in stream order as (start, allocation, range): ranges of `own` and ranges of the
/// immutable source allocations whose bytes the thin repeats (a draw's vertex rows, root-constant
/// blocks). The bytes are the same either way; only where they live differs.
#[derive(Clone)]
pub(crate) struct ThinRope {
    own: Arc<[u8]>,
    pieces: Option<Arc<[(usize, SharedOwner, Range<usize>)]>>,
    len: usize,
    /// Bytes before the first borrowed piece (the header lies in `own` at the same offsets).
    header: usize,
}

impl ThinRope {
    fn contiguous(own: Arc<[u8]>) -> Self {
        let len = own.len();
        Self { own, pieces: None, len, header: len }
    }
    pub(crate) fn len(&self) -> usize {
        self.len
    }
    /// The thin as one allocation, when it borrows nothing.
    pub(crate) fn contiguous_bytes(&self) -> Option<&Arc<[u8]>> {
        self.pieces.is_none().then_some(&self.own)
    }
    /// The leading bytes up to the first borrowed piece (at least the packet header).
    pub(crate) fn header(&self) -> &[u8] {
        &self.own[..self.header]
    }
    /// Bytes the thin's own allocation holds, and bytes it borrows.
    pub(crate) fn own_and_borrowed(&self) -> (usize, usize) {
        (self.own.len(), self.len - self.own.len())
    }
    /// The slices covering `start..end` in stream order (one slice, possibly empty, when the
    /// thin borrows nothing; the nonempty slices otherwise).
    pub(crate) fn range(&self, start: usize, end: usize) -> ThinChunks<'_> {
        match &self.pieces {
            None => ThinChunks::Flat(Some(&self.own[start..end])),
            Some(pieces) => {
                assert!(start <= end && end <= self.len, "thin range");
                let i = pieces.partition_point(|p| p.0 <= start).saturating_sub(1);
                ThinChunks::Rope(pieces, i, start, end)
            }
        }
    }
    /// Copies `at..at + out.len()` into `out`; `false` (and `out` unchanged) past the end.
    pub(crate) fn read(&self, at: usize, out: &mut [u8]) -> bool {
        let Some(end) = at.checked_add(out.len()).filter(|e| *e <= self.len) else { return false };
        let mut n = 0;
        for bytes in self.range(at, end) {
            out[n..n + bytes.len()].copy_from_slice(bytes);
            n += bytes.len();
        }
        true
    }
    /// The pieces to admit without copying (`None` when the thin is one allocation).
    pub(crate) fn pieces(&self) -> Option<Vec<(SharedOwner, Range<usize>)>> {
        self.pieces.as_ref().map(|p| p.iter().map(|(_, owner, range)| (owner.clone(), range.clone())).collect())
    }
    /// The thin as one new allocation (the stage cache writer's block input).
    pub(crate) fn materialize(&self) -> Vec<u8> {
        THIN_MATERIALIZED.fetch_add(self.len as u64, std::sync::atomic::Ordering::Relaxed);
        let mut out = Vec::with_capacity(self.len);
        for bytes in self.range(0, self.len) {
            out.extend_from_slice(bytes);
        }
        out
    }
}

/// perfb PF3: borrowing thins copied into one allocation (the stage cache writer).
static THIN_MATERIALIZED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The slices of a [`ThinRope`] range.
pub(crate) enum ThinChunks<'a> {
    Flat(Option<&'a [u8]>),
    /// The pieces, the next piece, the position and the end of the range.
    Rope(&'a [(usize, SharedOwner, Range<usize>)], usize, usize, usize),
}

impl<'a> Iterator for ThinChunks<'a> {
    type Item = &'a [u8];
    fn next(&mut self) -> Option<&'a [u8]> {
        match self {
            Self::Flat(bytes) => bytes.take(),
            Self::Rope(pieces, i, at, end) => {
                while *at < *end && *i < pieces.len() {
                    let (start, owner, range) = &pieces[*i];
                    let piece = &owner.all()[range.clone()];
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

#[derive(Clone)]
pub struct PacketSpans {
    thin: ThinRope,
    levels: Vec<(usize, Level)>,
    len: usize,
    pub(crate) resident: Option<[[u8; 32]; 2]>,
    /// mesh: the draws' upload keys ([`super::MeshIds`]), set by the emitter and by a stage
    /// cache read from the stored stats; `None` for a packet without them.
    mesh_ids: Option<Arc<super::MeshIds>>,
}

impl PacketSpans {
    pub fn len(&self) -> usize {
        self.len
    }
    /// mesh: the draws' upload keys this packet carries into `packet.json`.
    pub fn mesh_ids(&self) -> Option<&Arc<super::MeshIds>> {
        self.mesh_ids.as_ref()
    }
    /// mesh: this packet carrying `ids` (the emitter's or the stage manifest's stats).
    pub fn with_mesh_ids(mut self, ids: Option<Arc<super::MeshIds>>) -> Self {
        self.mesh_ids = ids;
        self
    }
    pub(crate) fn from_cache(thin: Arc<[u8]>, levels: Vec<(usize, Arc<[u8]>)>, resident: Option<[[u8;32];2]>) -> Option<Self> {
        let mut prior = 0;
        let mut len = thin.len();
        let mut restored = Vec::with_capacity(levels.len());
        for (at, bytes) in levels {
            if at < prior || at > thin.len() || bytes.is_empty() { return None; }
            prior = at;
            len = len.checked_add(bytes.len())?;
            let size = bytes.len();
            restored.push((at, Level::Bytes(bytes, 0..size)));
        }
        Some(Self { thin: ThinRope::contiguous(thin), levels: restored, len, resident, mesh_ids: None })
    }

    /// perfb PF3: [`Self::from_cache`] with every level a range of one restored arena.
    pub(crate) fn from_cache_arena(thin: Arc<[u8]>, arena: Arc<[u8]>, levels: Vec<(usize, Range<usize>)>, resident: Option<[[u8;32];2]>) -> Option<Self> {
        let mut prior = 0;
        let mut len = thin.len();
        let mut restored = Vec::with_capacity(levels.len());
        for (at, range) in levels {
            if at < prior || at > thin.len() || range.is_empty() || range.end > arena.len() { return None; }
            prior = at;
            len = len.checked_add(range.len())?;
            restored.push((at, Level::Arena(arena.clone(), range)));
        }
        Some(Self { thin: ThinRope::contiguous(thin), levels: restored, len, resident, mesh_ids: None })
    }

    /// perfb PF3: the allocation and range that hold levels `first..first + count` back to
    /// back in level order, so an admitted payload can borrow them instead of copying. `None`
    /// when they are not one contiguous run of one allocation, or when a source allocation
    /// (a texture file, base globals, a ring output) is not at least 7/8 filled by the run.
    #[cfg(test)]
    pub(crate) fn shared_run(&self, first: usize, count: usize) -> Option<(SharedOwner, Range<usize>)> {
        let mut runs = self.shared_runs(first, count, 1)?;
        runs.pop()
    }

    /// perfb PF3: the levels `first..first + count` as at most `max` runs, each back to back
    /// in one allocation (a texture file, a block or an arena) and, for a texture file or a block,
    /// filling at least 7/8 of it, so a payload never pins much more than itself. A two-level
    /// ring output (two separate compute outputs past their 16-byte headers) is two runs.
    pub(crate) fn shared_runs(&self, first: usize, count: usize, max: usize) -> Option<Vec<(SharedOwner, Range<usize>)>> {
        let levels = self.levels.get(first..first.checked_add(count)?)?;
        let mut runs: Vec<(SharedOwner, Range<usize>, bool)> = Vec::new();
        for (_, level) in levels {
            let (o, range, g) = level.source()?;
            match runs.last_mut() {
                Some((owner, run, gated)) if *gated == g && run.end == range.start && owner.same(&o) => run.end = range.end,
                _ => runs.push((o, range, g)),
            }
        }
        if runs.is_empty() || runs.len() > max {
            return None;
        }
        runs.into_iter()
            .map(|(owner, run, gated)| {
                (!run.is_empty() && !(gated && run.len() * 8 < owner.all().len() * 7)).then_some((owner, run))
            })
            .collect()
    }

    /// loadperf Report 74: like [`Self::shared_runs`], without the 7/8 pinning gate, for
    /// SHA-256 memoisation only (never used for payload borrowing; the memo holds weak refs only,
    /// so sub-ranges of `base.globals` and multi-run textures can be memoised safely across windows).
    pub(crate) fn memo_runs(&self, first: usize, count: usize, max: usize) -> Option<Vec<(SharedOwner, Range<usize>)>> {
        let levels = self.levels.get(first..first.checked_add(count)?)?;
        let mut runs: Vec<(SharedOwner, Range<usize>)> = Vec::new();
        for (_, level) in levels {
            let (o, range, _) = level.source()?;
            match runs.last_mut() {
                Some((owner, run)) if run.end == range.start && owner.same(&o) => run.end = range.end,
                _ => runs.push((o, range)),
            }
        }
        if runs.is_empty() || runs.len() > max || runs.iter().any(|(_, r)| r.is_empty()) {
            return None;
        }
        Some(runs)
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub(crate) fn thin(&self) -> &ThinRope {
        &self.thin
    }

    pub(crate) fn level(&self, index: usize) -> Option<(usize, &[u8])> {
        self.levels
            .get(index)
            .map(|(offset, level)| (*offset, level.bytes()))
    }

    /// Logical BMMP2101 in wire order. Exporters can stream these slices directly.
    pub fn chunks(&self) -> impl Iterator<Item = &[u8]> {
        let mut start = 0;
        let levels = self.levels.iter().flat_map(move |(at, level)| {
            let thin = self.thin.range(start, *at);
            start = *at;
            thin.chain(std::iter::once(level.bytes()))
        });
        let end = self.levels.last().map_or(0, |(at, _)| *at);
        levels.chain(self.thin.range(end, self.thin.len()))
    }
}

/// perfb PF3: where the thin bytes go. `Grow` is the former growing `Vec` (copied once more
/// into the packet's `Arc<[u8]>` at [`SpanWriter::finish`]); `Count` is the size pass and `Fill`
/// the write pass into an exact-size shared buffer (the [`super::build_shared`] scheme).
enum Thin {
    Grow(Vec<u8>),
    Count(usize),
    /// The buffer, and whether the write pass ran past the size pass (bytes then dropped; the
    /// caller refuses the packet).
    Fill(super::Fill, bool),
}

impl Default for Thin {
    fn default() -> Self {
        Self::Grow(Vec::new())
    }
}

#[derive(Default)]
pub(super) struct SpanWriter {
    thin: Thin,
    levels: Vec<(usize, Level)>,
    pixel_bytes: usize,
    /// perfb PF3: whether [`PacketOut::shared`] bytes are kept as ranges of their allocation.
    borrow: bool,
    /// Borrowed thin pieces: (thin offset, own bytes written before it, allocation, range).
    borrowed: Vec<(usize, usize, SharedOwner, Range<usize>)>,
    borrowed_len: usize,
}

impl SpanWriter {
    /// perfb PF3: the size pass (own thin bytes counted, levels not kept).
    pub(super) fn counting() -> Self {
        Self { thin: Thin::Count(0), ..Self::default() }
    }

    /// perfb PF3: the write pass into an exact-size buffer of `len` own thin bytes.
    pub(super) fn exact(len: usize) -> Self {
        Self { thin: Thin::Fill(super::Fill { buf: Arc::new_uninit_slice(len), at: 0 }, false), ..Self::default() }
    }

    /// perfb PF3: keep [`PacketOut::shared`] bytes as ranges of their allocation (`true`)
    /// or copy them (`false`, the default). The size pass and the write pass must agree.
    pub(super) fn borrowing(mut self, on: bool) -> Self {
        self.borrow = on;
        self
    }

    /// Own thin bytes written (or counted) so far.
    pub(super) fn own_len(&self) -> usize {
        match &self.thin {
            Thin::Grow(v) => v.len(),
            Thin::Count(n) => *n,
            Thin::Fill(f, _) => f.at,
        }
    }

    /// Thin stream position: own plus borrowed bytes so far.
    pub(super) fn thin_len(&self) -> usize {
        self.own_len() + self.borrowed_len
    }

    /// Borrowed thin bytes and pieces so far.
    pub(super) fn borrowed(&self) -> (usize, usize) {
        (self.borrowed_len, self.borrowed.len())
    }

    /// Whether every thin byte was kept: always for `Grow` and `Count`; for `Fill` when the
    /// write pass filled the buffer exactly.
    pub(super) fn complete(&self) -> bool {
        match &self.thin {
            Thin::Fill(f, over) => !over && f.at == f.buf.len(),
            _ => true,
        }
    }

    /// The packet. A `Fill` writer must be [`Self::complete`] (checked by the caller); a
    /// `Count` writer yields an empty thin.
    pub(super) fn finish(self, resident: Option<[[u8; 32]; 2]>) -> PacketSpans {
        let counting = matches!(self.thin, Thin::Count(_));
        let own: Arc<[u8]> = match self.thin {
            Thin::Grow(v) => v.into(),
            Thin::Count(_) => Arc::from([]),
            Thin::Fill(f, over) => {
                assert!(!over && f.at == f.buf.len(), "exact thin buffer not filled");
                // SAFETY: the write pass initialised every byte `0..buf.len()` (checked above).
                unsafe { f.buf.assume_init() }
            }
        };
        let thin = if self.borrowed.is_empty() || counting {
            ThinRope::contiguous(own)
        } else {
            let header = self.borrowed[0].0;
            let mut pieces = Vec::with_capacity(2 * self.borrowed.len() + 1);
            let (mut at, mut own_at) = (0, 0);
            for (start, own_before, owner, range) in self.borrowed {
                if own_before > own_at {
                    pieces.push((at, SharedOwner::Bytes(own.clone()), own_at..own_before));
                    at += own_before - own_at;
                    own_at = own_before;
                }
                debug_assert_eq!(at, start, "borrowed piece position");
                at += range.len();
                pieces.push((start, owner, range));
            }
            if own.len() > own_at {
                pieces.push((at, SharedOwner::Bytes(own.clone()), own_at..own.len()));
                at += own.len() - own_at;
            }
            ThinRope { len: at, own, pieces: Some(pieces.into()), header }
        };
        let len = thin.len() + self.pixel_bytes;
        PacketSpans {
            thin,
            levels: self.levels,
            len,
            resident,
            mesh_ids: None,
        }
    }
}

impl PacketOut for SpanWriter {
    fn borrows_draw_data(&self) -> bool {
        self.borrow
    }

    fn extend_from_slice(&mut self, bytes: &[u8]) {
        match &mut self.thin {
            Thin::Grow(v) => v.extend_from_slice(bytes),
            Thin::Count(n) => *n += bytes.len(),
            Thin::Fill(f, over) => {
                if *over || f.at + bytes.len() > f.buf.len() {
                    *over = true;
                } else {
                    f.extend_from_slice(bytes);
                }
            }
        }
    }

    fn patch(&mut self, at: usize, bytes: &[u8]) {
        // The emitter patches only the header, before the first level and the first borrowed
        // piece, where thin offsets and own offsets agree.
        let prefix = self.levels.first().map_or(self.thin_len(), |(at, _)| *at);
        let prefix = self.borrowed.first().map_or(prefix, |b| prefix.min(b.0));
        assert!(at + bytes.len() <= prefix, "patch outside the header");
        let range = at..at + bytes.len();
        match &mut self.thin {
            Thin::Grow(v) => v[range].copy_from_slice(bytes),
            Thin::Count(_) => {}
            Thin::Fill(f, over) => {
                if !*over {
                    f.patch(range.start, bytes);
                }
            }
        }
    }

    fn shared(&mut self, bytes: &[u8], owner: &dyn Fn() -> SharedOwner) {
        if !self.borrow || bytes.is_empty() {
            return self.extend_from_slice(bytes);
        }
        let (at, own_before) = (self.thin_len(), self.own_len());
        // The previous borrowed piece continues in the same allocation, with no own bytes between.
        if let Some((start, own_at, prior, range)) = self.borrowed.last_mut() {
            if *own_at == own_before && *start + range.len() == at && std::ptr::eq(prior.all()[range.end..].as_ptr(), bytes.as_ptr())
                && prior.all().len() - range.end >= bytes.len()
            {
                range.end += bytes.len();
                self.borrowed_len += bytes.len();
                return;
            }
        }
        let owner = owner();
        let all = owner.all();
        let offset = (bytes.as_ptr() as usize).wrapping_sub(all.as_ptr() as usize);
        if offset > all.len() || all.len() - offset < bytes.len() {
            // Not a range of that allocation (the same answer in the size pass): copied.
            return self.extend_from_slice(bytes);
        }
        self.borrowed.push((at, own_before, owner, offset..offset + bytes.len()));
        self.borrowed_len += bytes.len();
    }

    fn level(&mut self, level: Level) {
        let len = level.bytes().len();
        if len != 0 {
            self.pixel_bytes += len;
            if !matches!(self.thin, Thin::Count(_)) {
                let at = self.thin_len();
                self.levels.push((at, level));
            }
        }
    }

    fn globals(&mut self, base: &BasePacket) -> Result<()> {
        // The base globals arrive as one already-encoded block. Borrow its levels
        // from that shared block just as the draw levels borrow their source file.
        let bytes = &base.globals;
        let mut at = 0;
        for _ in 0..base.count {
            let header = bytes
                .get(at..at + 32)
                .ok_or_else(|| super::super::WindowError("base global header".into()))?;
            let word = |i: usize| u32::from_le_bytes(header[4 * i..4 * i + 4].try_into().unwrap());
            self.extend_from_slice(header);
            at += 32;
            let count = match word(2) {
                0 => 0,
                3 => u64::from(word(6)),
                _ => u64::from(word(5)) * u64::from(word(6)),
            };
            for _ in 0..count {
                let length = bytes
                    .get(at..at + 8)
                    .ok_or_else(|| super::super::WindowError("base global length".into()))?;
                self.extend_from_slice(length);
                at += 8;
                let len = u64::from_le_bytes(length.try_into().unwrap());
                if len > (bytes.len() - at) as u64 {
                    return err("base global level range");
                }
                let end = at + len as usize;
                self.level(Level::Bytes(bytes.clone(), at..end));
                at = end;
            }
        }
        if at != bytes.len() {
            return err("unconsumed base globals");
        }
        Ok(())
    }
}

/// perfb PF3: `D2R_SPAN_EXACT` (default on; `0` = the former growing `Vec`): the
/// streamed packet's thin bytes are written by a size pass and an exact-size write pass.
pub(crate) fn exact_thin_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("D2R_SPAN_EXACT").map_or(true, |v| v.trim() != "0");
        println!(
            "906 SPAN_EXACT {} (perfb PF3; default on, D2R_SPAN_EXACT=0 = the former growing thin Vec copied into the packet; same bytes)",
            if on { "on: size pass + exact-size thin buffer" } else { "off" }
        );
        on
    })
}

/// perfb PF3: `D2R_THIN_BORROW` (default on; `0` = copied): a streamed packet's thin
/// keeps the vertex rows and root-constant blocks it repeats as ranges of their source
/// allocations (the model's raw vertex rows, the packet's root constants) instead of copies.
/// The wire bytes, the thin SHA and the stage cache format are unchanged.
pub(crate) fn thin_borrow_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("D2R_THIN_BORROW").map_or(true, |v| v.trim() != "0");
        println!(
            "906 THINBORROW {} (perfb PF3; default on, D2R_THIN_BORROW=0 = vertex rows and root-constant blocks copied into the thin; same bytes)",
            if on { "on: the thin borrows vertex rows and root-constant blocks" } else { "off" }
        );
        on
    })
}

/// perfb PF3 totals: packets, own thin bytes, borrowed thin bytes, pieces.
static BORROW: std::sync::Mutex<[u64; 4]> = std::sync::Mutex::new([0; 4]);

/// perfb PF3: a `906 THINBORROW packet` line for the first packets and every 32nd: the
/// thin's own and borrowed bytes, and the contiguous copies made since start (rope snapshots
/// materialized by a reader, borrowing thins copied by the stage cache writer; expected 0 and
/// one per stored role).
pub(super) fn borrow_census(packet: &PacketSpans, pieces: usize) {
    let (own, borrowed) = packet.thin.own_and_borrowed();
    let mut g = BORROW.lock().unwrap_or_else(|e| e.into_inner());
    for (i, v) in [1, own as u64, borrowed as u64, pieces as u64].into_iter().enumerate() {
        g[i] += v;
    }
    let n = g[0];
    if n <= 3 || n % 32 == 0 {
        let mib = |b: u64| b as f64 / (1u64 << 20) as f64;
        println!(
            "906 THINBORROW packet {n}: thin {:.1} MiB = own {:.1} + borrowed {:.1} in {pieces} pieces | totals: own {:.1} MiB, borrowed {:.1} MiB, {} pieces | materialized since start: rope snapshots {:.1} MiB, stage cache thins {:.1} MiB",
            mib((own + borrowed) as u64), mib(own as u64), mib(borrowed as u64), mib(g[1]), mib(g[2]), g[3],
            mib(crate::snapshot::rope_materialized_bytes()),
            mib(THIN_MATERIALIZED.load(std::sync::atomic::Ordering::Relaxed))
        );
    }
}

// Minimal emitted packet with both GPU-resident ring slots and one source-backed texture.
// Used by the admission race test without loading game files or a GPU.
#[cfg(test)]
impl PacketSpans {
    pub(crate) fn resident_test_packet() -> Self {
        let mut w = SpanWriter::default();
        w.extend_from_slice(b"BMMP2101");
        for word in [16, 16, 3, 3, 0] {
            super::push_u32(&mut w, word);
        }
        w.extend_from_slice(&vec![0; super::CB_BYTES + 3 * 28 + 3 * 4]);
        super::push_u32(&mut w, 3);
        for slot in [35, 36] {
            super::push_words(&mut w, [2, slot, 2, 2304, 2304, 1, 2, 28]);
            w.extend_from_slice(&[0; 16]);
        }
        super::push_words(&mut w, [2, 42, 2, 1, 1, 1, 1, 2]);
        w.extend_from_slice(&16u64.to_le_bytes());
        w.level(Level::Bytes(Arc::from([71; 16]), 0..16));
        super::push_u32(&mut w, 0);
        w.finish(Some([[1; 32], [2; 32]]))
    }
}

/// perfb PF3: one two-draw bank packet written twice, by a copying writer and by the
/// borrowing size pass + exact write pass: each draw's constant blocks equal to the root
/// constants and its vertex rows (a range of a larger allocation) go through
/// [`PacketOut::shared`]. Returns (copying, borrowing, root constants, vertex allocation).
#[cfg(test)]
pub(crate) fn borrow_test_packets() -> (PacketSpans, PacketSpans, Arc<[u8]>, Arc<[u8]>) {
    use super::{BLOCK, CB_BYTES};
    let cb: Arc<[u8]> = (0..CB_BYTES).map(|i| (i % 251) as u8).collect();
    // 3 rows of stride 20 at offset 7 of a 100-byte allocation.
    let rows: Arc<[u8]> = (0..100).map(|i| (200 + i) as u8).collect();
    let level: Arc<[u8]> = (0..64).map(|i| i as u8 ^ 0x5a).collect();
    let write = |w: &mut SpanWriter| {
        let cb_owner = || SharedOwner::Bytes(cb.clone());
        let rows_owner = || SharedOwner::Bytes(rows.clone());
        w.extend_from_slice(b"BMMP2101");
        for word in [16, 16, 3, 3, 0] {
            super::push_u32(w, word);
        }
        w.extend_from_slice(&cb);
        w.extend_from_slice(&[1; 3 * 28 + 3 * 4]);
        super::push_u32(w, 0);
        for draw in 0..2u8 {
            super::push_u32(w, 3);
            super::push_u32(w, 3);
            let mut rc = cb.to_vec();
            rc[..64].fill(draw + 9);
            if draw == 1 {
                rc[16 * BLOCK + 19 * 16 + 8] ^= 0xff;
            }
            for (k, block) in rc.chunks(BLOCK).enumerate() {
                let root = &cb[k * BLOCK..(k + 1) * BLOCK];
                if block == root {
                    w.shared(root, &cb_owner);
                } else {
                    w.extend_from_slice(block);
                }
            }
            w.shared(&rows[7..67], &rows_owner);
            w.extend_from_slice(&[draw, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0]);
            if draw == 0 {
                super::push_u32(w, 1);
                super::push_words(w, [2, 40, 2, 4, 4, 1, 1, 28]);
                w.extend_from_slice(&64u64.to_le_bytes());
                w.level(Level::Bytes(level.clone(), 0..64));
            } else {
                super::push_u32(w, 1);
                super::push_words(w, [2, 40, 0, 1, 0, 0, 0, 0]);
            }
        }
        super::push_u32(w, 0);
        w.patch(24, &2u32.to_le_bytes());
    };
    let mut copy = SpanWriter::default();
    write(&mut copy);
    let mut count = SpanWriter::counting().borrowing(true);
    write(&mut count);
    let mut borrow = SpanWriter::exact(count.own_len()).borrowing(true);
    write(&mut borrow);
    assert!(borrow.complete());
    // Per draw: blocks 1..15 and 17..27 (draw 1) or 1..27 (draw 0) of the root constants, and
    // the vertex rows; adjacent root-constant blocks are one piece.
    assert_eq!(borrow.borrowed(), (2 * 60 + 27 * BLOCK + 26 * BLOCK, 5));
    (copy.finish(None), borrow.finish(None), cb, rows)
}

// perfb PF3: packets of RGBA8 4x4 textures with three levels (64, 16 and 4 bytes) each.
#[cfg(test)]
impl PacketSpans {
    fn texture_packet_of(textures: Vec<Vec<Level>>) -> Self {
        let mut w = SpanWriter::default();
        w.extend_from_slice(b"BMMP2101");
        for word in [16, 16, 3, 3, 0] {
            super::push_u32(&mut w, word);
        }
        w.extend_from_slice(&vec![0; super::CB_BYTES + 3 * 28 + 3 * 4]);
        super::push_u32(&mut w, textures.len() as u32);
        for (slot, levels) in textures.into_iter().enumerate() {
            super::push_words(&mut w, [2, 40 + slot as u32, 2, 4, 4, 1, levels.len() as u32, 28]);
            for level in levels {
                w.extend_from_slice(&(level.bytes().len() as u64).to_le_bytes());
                w.level(level);
            }
        }
        super::push_u32(&mut w, 0);
        w.finish(None)
    }
    /// Every level its own allocation, as separately restored blocks.
    pub(crate) fn texture_test_packet(textures: &[[Arc<[u8]>; 3]]) -> Self {
        Self::texture_packet_of(textures.iter()
            .map(|t| t.iter().map(|l| Level::Bytes(l.clone(), 0..l.len())).collect())
            .collect())
    }
}

#[cfg(test)]
mod share_tests {
    use super::*;
    use crate::generation::stream_source::PacketKind;

    pub(crate) fn levels(seed: u8) -> [Vec<u8>; 3] {
        [64, 16, 4].map(|n| (0..n).map(|i| seed.wrapping_mul(31).wrapping_add(i as u8)).collect())
    }
    fn texture(prefix: usize, gap: usize, seed: u8) -> Arc<TextureFile> {
        let mut bytes = vec![0xee; prefix];
        let mut table = Vec::new();
        for l in levels(seed) {
            table.push((bytes.len(), l.len()));
            bytes.extend_from_slice(&l);
            bytes.extend(std::iter::repeat_n(0xdd, gap));
        }
        Arc::new(TextureFile { bytes, tag: 0, width: 4, height: 4, levels: table, omitted_bc3_opaque: true, bc3_opaque: std::sync::OnceLock::new() })
    }
    fn inside(bytes: &[u8], owner: &[u8]) -> bool {
        owner.as_ptr_range().contains(&bytes.as_ptr()) && bytes.as_ptr_range().end <= owner.as_ptr_range().end
    }

    /// Payloads borrow a texture file their levels fill (>= 7/8) and a restored arena; a mostly
    /// unused file, a file with gaps between levels and separate level blocks are copied. Either
    /// way the admission (metadata, thin bytes, payload addresses and bytes) equals the copying
    /// path's.
    #[test]
    fn payloads_borrow_contiguous_sources_and_admit_the_same_content() {
        let filled = texture(8, 0, 1); // 84 of 92 bytes are levels (>= 7/8)
        let mostly_unused = texture(4096, 0, 2);
        let gaps = texture(36, 16, 3);
        let mut arena = vec![0xcc; 1000];
        let [a, b, c] = levels(4);
        let at = 300;
        arena[at..at + 84].copy_from_slice(&[a, b, c].concat());
        let arena: Arc<[u8]> = arena.into();
        let blocks: [Arc<[u8]>; 3] = levels(5).map(Arc::from);
        let tex = |t: &Arc<TextureFile>| (0..3).map(|i| Level::Texture(t.clone(), i)).collect::<Vec<_>>();
        let packet = PacketSpans::texture_packet_of(vec![
            tex(&filled),
            tex(&mostly_unused),
            tex(&gaps),
            vec![Level::Arena(arena.clone(), at..at + 64), Level::Arena(arena.clone(), at + 64..at + 80), Level::Arena(arena.clone(), at + 80..at + 84)],
            blocks.iter().map(|l| Level::Bytes(l.clone(), 0..l.len())).collect(),
        ]);
        assert!(packet.shared_run(0, 3).is_some());
        assert!(packet.shared_run(3, 3).is_none(), "a mostly unused texture file is not pinned");
        assert!(packet.shared_run(6, 3).is_none(), "levels with gaps are not one run");
        assert!(packet.shared_run(9, 3).is_some());
        assert!(packet.shared_run(12, 3).is_none(), "separate blocks are not one run");
        assert!(packet.shared_run(2, 2).is_none(), "a run across two texture files");
        assert!(packet.shared_run(14, 2).is_none(), "a run past the last level");
        assert!(packet.shared_runs(12, 3, 2).is_none(), "three separate blocks are more than two runs");
        assert_eq!(packet.shared_runs(0, 3, 2).map(|r| r.len()), Some(1));

        let shared = packet.convert_sharing(PacketKind::Bank, &|_| false, true).unwrap();
        let copied = packet.convert_sharing(PacketKind::Bank, &|_| false, false).unwrap();
        assert_eq!(shared.metadata, copied.metadata);
        assert_eq!(shared.thin.sha256(), copied.thin.sha256());
        assert_eq!(shared.payloads.len(), 5);
        for ((sa, sb), (ca, cb)) in shared.payloads.iter().zip(&copied.payloads) {
            let (sb, cb) = (sb.as_ref().unwrap(), cb.as_ref().unwrap());
            assert_eq!((sa, sb.sha256(), sb.len()), (ca, cb.sha256(), cb.len()));
            assert_eq!(sb.bytes(), cb.bytes());
            assert_eq!(<[u8; 32]>::from(<sha2::Sha256 as sha2::Digest>::digest(sb.bytes())), *sa);
        }
        let payload = |i: usize| shared.payloads[i].1.as_ref().unwrap().bytes();
        assert!(inside(payload(0), &filled.bytes));
        assert!(!inside(payload(1), &mostly_unused.bytes));
        assert!(!inside(payload(2), &gaps.bytes));
        assert!(inside(payload(3), &arena));
        assert!(blocks.iter().all(|b| !inside(payload(4), b)));
        for (_, snapshot) in &copied.payloads {
            let bytes = snapshot.as_ref().unwrap().bytes();
            assert!(!inside(bytes, &filled.bytes) && !inside(bytes, &arena));
        }
        // A borrowed payload keeps its source alive after the packet is gone.
        let kept = shared.payloads[0].1.clone().unwrap();
        let expected = levels(1).concat();
        drop((shared, packet, filled));
        assert_eq!(kept.bytes(), &expected[..]);
        let mut out = [0; 20];
        assert!(kept.read_exact_at(60, &mut out));
        assert_eq!(&out[..], &expected[60..80]);
        assert_eq!(kept.chunks(64, 20).unwrap().flatten().copied().collect::<Vec<_>>(), &expected[64..84]);
    }

    /// perfb PF3: a ring-like texture whose two levels are separate allocations past a header
    /// borrows both ranges (no copy, no materialization for chunked reads); a second level in a
    /// mostly unused allocation is copied. Admission equals the copying path's.
    #[test]
    fn two_level_ring_outputs_borrow_both_allocations() {
        // Mip 0 (64 bytes) and mip 1 (16 bytes) of a 4x4 RGBA8 texture, each past its own header.
        let with_header = |header: usize, data: std::ops::Range<u8>| -> Arc<[u8]> { [vec![0xaa; header], data.collect()].concat().into() };
        let u4 = with_header(4, 0..64);
        let u6 = with_header(2, 64..80);
        let other = with_header(4, 80..144);
        let padded: Arc<[u8]> = (0..4096).map(|i| (i % 251) as u8).collect();
        let packet = PacketSpans::texture_packet_of(vec![
            vec![Level::Bytes(u4.clone(), 4..68), Level::Bytes(u6.clone(), 2..18)],
            vec![Level::Bytes(other.clone(), 4..68), Level::Bytes(padded.clone(), 0..16)],
        ]);
        assert_eq!(packet.shared_runs(0, 2, 2).map(|r| r.len()), Some(2));
        assert!(packet.shared_run(0, 2).is_none(), "two allocations are not one run");
        assert!(packet.shared_runs(2, 2, 2).is_none(), "a mostly unused allocation is not pinned");

        let shared = packet.convert_sharing(PacketKind::Foliage, &|_| false, true).unwrap();
        let copied = packet.convert_sharing(PacketKind::Foliage, &|_| false, false).unwrap();
        assert_eq!(shared.metadata, copied.metadata);
        assert_eq!(shared.thin.sha256(), copied.thin.sha256());
        assert_eq!(shared.payloads.len(), 2);
        let ring = shared.payloads[0].1.clone().unwrap();
        let parts = ring.chunks(0, ring.len()).unwrap().collect::<Vec<_>>();
        assert_eq!(parts.len(), 2);
        assert_eq!((parts[0].as_ptr(), parts[1].as_ptr()), (u4[4..].as_ptr(), u6[2..].as_ptr()));
        assert_eq!(ring.materialized_bytes(), 0);
        for ((sa, sb), (ca, cb)) in shared.payloads.iter().zip(&copied.payloads) {
            let (sb, cb) = (sb.as_ref().unwrap(), cb.as_ref().unwrap());
            assert_eq!((sa, sb.sha256(), sb.len()), (ca, cb.sha256(), cb.len()));
            let chunked = sb.chunks(0, sb.len()).unwrap().flatten().copied().collect::<Vec<_>>();
            assert_eq!(&chunked[..], cb.bytes());
            assert_eq!(<[u8; 32]>::from(<sha2::Sha256 as sha2::Digest>::digest(&chunked)), *sa);
        }
        let second = shared.payloads[1].1.as_ref().unwrap();
        let first = second.chunks(0, second.len()).unwrap().next().unwrap();
        assert!(!inside(first, &other) && !inside(first, &padded), "the second texture is copied");
        // The borrowed payload keeps both outputs alive after the packet and the rings are gone.
        let expected = [&u4[4..68], &u6[2..18]].concat();
        drop((shared, packet, u4, u6));
        let mut out = [0; 8];
        assert!(ring.read_exact_at(60, &mut out));
        assert_eq!(&out[..], &expected[60..68]);
        assert_eq!(ring.materialized_bytes(), 0);
    }

    /// perfb PF3: the size pass + exact-size write pass yields the growing writer's packet
    /// (thin bytes, level offsets, borrowed level addresses, length, the patched header word); a
    /// write pass that runs past or short of the size pass is refused.
    #[test]
    fn exact_thin_writer_matches_the_growing_writer() {
        let t = texture(36, 0, 5);
        let write = |w: &mut SpanWriter| {
            w.extend_from_slice(b"BMMP2101");
            for word in [16u32, 16, 0, 0, 0] {
                super::super::push_u32(w, word);
            }
            w.extend_from_slice(&[7; 100]);
            for i in 0..3 {
                w.extend_from_slice(&(t.level(i).len() as u64).to_le_bytes());
                w.level(Level::Texture(t.clone(), i));
            }
            w.level(Level::Static(&[]));
            w.extend_from_slice(&[9; 5]);
            w.patch(16, &3u32.to_le_bytes());
        };
        let mut grow = SpanWriter::default();
        write(&mut grow);
        let mut count = SpanWriter::counting();
        write(&mut count);
        assert_eq!(count.own_len(), grow.own_len());
        let mut exact = SpanWriter::exact(count.own_len());
        write(&mut exact);
        assert!(exact.complete());
        let (g, e) = (grow.finish(None), exact.finish(None));
        assert_eq!(&g.thin.contiguous_bytes().unwrap()[..], &e.thin.contiguous_bytes().unwrap()[..]);
        assert_eq!((g.len, g.levels.len()), (e.len, 3));
        assert_eq!(g.chunks().flatten().copied().collect::<Vec<_>>(), e.chunks().flatten().copied().collect::<Vec<_>>());
        let at = |p: &PacketSpans| p.levels.iter().map(|(at, l)| (*at, l.bytes().as_ptr())).collect::<Vec<_>>();
        assert_eq!(at(&g), at(&e));
        assert!(inside(e.levels[0].1.bytes(), &t.bytes), "levels still borrow the texture file");
        assert_eq!(&e.thin.header()[16..20], &3u32.to_le_bytes());
        for len in [count.own_len() - 1, count.own_len() + 1] {
            let mut wrong = SpanWriter::exact(len);
            write(&mut wrong);
            assert!(!wrong.complete(), "a write pass of a different size is refused");
        }
    }

    /// perfb PF3: a borrowing thin is the copying thin byte for byte (wire chunks, header,
    /// length, level offsets), holds only the bytes it does not borrow, borrows the root
    /// constants and the vertex allocation, and converts to the same admission (metadata,
    /// thin SHA, payloads) with a thin snapshot that borrows the same pieces and is never
    /// materialized.
    #[test]
    fn borrowing_thin_matches_the_copying_thin() {
        let (copy, borrow, cb, rows) = borrow_test_packets();
        let wire = |p: &PacketSpans| p.chunks().flatten().copied().collect::<Vec<_>>();
        assert_eq!(wire(&copy), wire(&borrow));
        assert_eq!((copy.len, copy.thin.len()), (borrow.len, borrow.thin.len()));
        assert_eq!(copy.levels.iter().map(|l| l.0).collect::<Vec<_>>(), borrow.levels.iter().map(|l| l.0).collect::<Vec<_>>());
        let flat = copy.thin.contiguous_bytes().expect("the copying thin is one allocation").clone();
        assert!(borrow.thin.contiguous_bytes().is_none());
        assert_eq!(borrow.thin.header(), &flat[..borrow.thin.header().len()]);
        assert!(borrow.thin.header().len() >= 28 + super::super::CB_BYTES);
        assert_eq!(&borrow.thin.header()[24..28], &2u32.to_le_bytes(), "the patched draw count");
        let (own, borrowed) = borrow.thin.own_and_borrowed();
        assert_eq!((own + borrowed, borrowed), (flat.len(), 2 * 60 + 53 * super::super::BLOCK));
        assert_eq!(borrow.thin.materialize(), &flat[..]);
        for at in [0, 27, 28 + super::super::CB_BYTES + 100, flat.len() - 4] {
            let mut out = [0; 4];
            assert!(borrow.thin.read(at, &mut out));
            assert_eq!(&out, &flat[at..at + 4]);
        }
        assert!(!borrow.thin.read(flat.len() - 3, &mut [0; 4]));
        let pieces = borrow.thin.pieces().unwrap();
        assert!(pieces.iter().any(|(o, _)| o.same(&SharedOwner::Bytes(cb.clone()))), "borrows the root constants");
        assert!(pieces.iter().any(|(o, r)| o.same(&SharedOwner::Bytes(rows.clone())) && *r == (7..67)), "borrows the vertex rows");
        let x = copy.convert_sharing(PacketKind::Bank, &|_| false, true).unwrap();
        let y = borrow.convert_sharing(PacketKind::Bank, &|_| false, true).unwrap();
        assert_eq!(x.metadata, y.metadata);
        assert_eq!((x.thin.len(), x.thin.sha256()), (y.thin.len(), y.thin.sha256()));
        assert_eq!(y.thin.chunks(0, y.thin.len()).unwrap().flatten().copied().collect::<Vec<_>>(), &flat[..]);
        assert_eq!(y.thin.materialized_bytes(), 0);
        assert_eq!(x.payloads.len(), y.payloads.len());
        for ((sx, px), (sy, py)) in x.payloads.iter().zip(&y.payloads) {
            assert_eq!((sx, px.as_ref().unwrap().bytes()), (sy, py.as_ref().unwrap().bytes()));
        }
    }
}
