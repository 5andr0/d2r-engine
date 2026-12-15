//! Local, source-keyed character-select window packets. All device-owned terrain
//! ring resources are generated for the current request before a bundle is read.
use super::{
    PacketStats, RingOutputs, WindowData, WindowInputs, WindowTiming,
    packet::{KeyMap, PacketSpans},
};
use crate::generation::stream_source::{
    GrassRuntimePacket, PacketKind, StageDigests, StreamPacket, note_hashed, note_small_digest,
    note_stage_digests, stage_digests,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    collections::HashMap,
    fs::{self, File},
    io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

pub type StageData = WindowData<GrassRuntimePacket, StreamPacket>;
/// V003 stores the stage key bytes (compared byte for byte on load) in place of the
/// v002 32-byte identity hash, and the manifest carries the build-time digests ([`Digests`]).
const MAGIC: &[u8; 8] = b"D2STG003";
const MAX_FILE: u64 = 2 << 30;
const MAX_META: usize = 32 << 20;
type Hash = [u8; 32];
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid cooked stage packet")
}

/// Where one cooked stage read spends its time. Printed after the
/// `906 Cinematic Act N loaded cooked window in X ms` line; the rest of X is allocation and packet assembly.
#[derive(Clone, Copy, Debug, Default)]
pub struct ReadTiming {
    /// Opening the file, the identity and manifest read and JSON parse, the level-arena plan and
    /// its zeroed allocation.
    pub manifest: Duration,
    /// Block reads: raw blocks, packed LZ4 input, and the seek over a reused tail.
    pub read: Duration,
    /// LZ4 decoding.
    pub lz4: Duration,
    /// Copies of restored blocks into the level arena (and repeated arena slots).
    pub copy: Duration,
    /// Content hashing on load. deps 1209: always 0 (the runtime tail is matched by template
    /// identity, [`super::grass::GrassTemplate::identity`], no longer by its BLAKE3).
    pub hash: Duration,
    pub hashed_bytes: u64,
    pub blocks: usize,
    /// The grass runtime tail block was the live template: no read, no decode.
    pub tail_reused: bool,
}
impl ReadTiming {
    /// The suffix of the `loaded cooked window` line.
    pub fn summary(&self) -> String {
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        format!(
            "manifest {:.1} ms, read {:.1} ms, lz4 {:.1} ms, copy {:.1} ms, template hash {:.1} ms / {:.0} MiB, {} blocks, tail {}",
            ms(self.manifest),
            ms(self.read),
            ms(self.lz4),
            ms(self.copy),
            ms(self.hash),
            self.hashed_bytes as f64 / (1u64 << 20) as f64,
            self.blocks,
            if self.tail_reused { "reused" } else { "read" },
        )
    }
}

pub(super) mod world_bits {
    use serde::{Deserialize, Serialize};
    pub fn serialize<S: serde::Serializer>(m: &[[f64; 4]; 4], s: S) -> Result<S::Ok, S::Error> {
        m.map(|r| r.map(f64::to_bits)).serialize(s)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<[[f64; 4]; 4], D::Error> {
        Ok(<[[u64; 4]; 4]>::deserialize(d)?.map(|r| r.map(f64::from_bits)))
    }
}
pub(super) fn read_technique<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<&'static str, D::Error> {
    let value = String::deserialize(d)?;
    [
        "StandardMaterial",
        "FoliageMaterial",
        "AlphaThresholdMaterial",
        "GrungeMaterial",
    ]
    .into_iter()
    .find(|t| *t == value)
    .ok_or_else(|| serde::de::Error::custom("unsupported stage material"))
}

static WRITING: AtomicU64 = AtomicU64::new(0);
struct Writing;
impl Drop for Writing {
    fn drop(&mut self) {
        WRITING.fetch_sub(1, Ordering::AcqRel);
    }
}
/// A local disk writer still holds a scene packet or its compression workspace.
pub fn write_pending() -> bool {
    WRITING.load(Ordering::Acquire) != 0
}

/// The ring part of a stage identity. Device-resident outputs keep their existing key (the two ring
/// payload identities; the packet stores 0-byte levels). Inline outputs (owned readback planes whose
/// mips the packet stores) are keyed by what produces them, never by their bytes (user decision
/// 2026-12-09: no hashing on load): the compute input is already a field of the identity; added
/// here are the producer's device identity (`TerrainCompute::device_identity`: adapter vendor
/// and device id, name, driver and driver version string, backend, shader route) and the texel
/// form. A driver or GPU change therefore rebuilds the stage once.
fn ring_identity_fields(ring: &RingOutputs, compute_device: &[u8], field: &mut impl FnMut(&[u8])) {
    if let Some(ids) = ring.resident {
        field(&ids[0]);
        field(&ids[1]);
    } else {
        // Was `inline-ring-v1` + BLAKE3 of u4..u7 (about 53 MiB hashed per load at RGBA8).
        field(b"inline-ring-input-key-v1");
        field(compute_device);
        field(format!("{:?}", ring.format).as_bytes());
    }
}

/// The compute-input part of a stage identity. A BMTC1101 input is header, biome arrays, stamp masks,
/// tile count and 324 tile records.
/// - Keyed by bytes (about 128 KiB): the header (CB4, CB7 template) and the tile records with their
///   count, which carry window, anchored ring slot, floor words and remapped stamp ids.
/// - Keyed by generator revision only: the arrays (43.8 MB per biome stored, 182.9 MB RGBA8) come from the biome base
///   ([`crate::terrain_packet::TERRAIN_BASE_REVISION`]) and the masks from the stamps' original files.
///   Both are fixed by the game build and these revisions, so their bytes are not hashed on load
///   (user decision 2026-12-09).
///
/// The length guards the layout. The effective ring anchor (`game_ring`) is keyed because the grass
/// emission also reads it. An input too short for that layout (test fixtures) is keyed whole.
fn compute_input_identity_fields(compute_input: &[u8], field: &mut impl FnMut(&[u8])) {
    use crate::generation::terrain_cache::{HEADER_BYTES, TERRAIN_RING_REVISION, TILE_COUNT, TILE_RECORD_BYTES};
    field(TERRAIN_RING_REVISION.as_bytes());
    field(&crate::terrain_packet::TERRAIN_BASE_REVISION.to_le_bytes());
    let anchor = crate::generation::game_ring::ring_anchor();
    field(&[anchor[0].to_le_bytes(), anchor[1].to_le_bytes()].concat());
    field(&(compute_input.len() as u64).to_le_bytes());
    let tiles = 4 + TILE_COUNT * TILE_RECORD_BYTES;
    if compute_input.len() >= HEADER_BYTES + tiles {
        field(&compute_input[..HEADER_BYTES]);
        field(&compute_input[compute_input.len() - tiles..]);
    } else {
        field(compute_input);
    }
}

/// The base-packet and grass-template part of a stage identity, keyed by generator revisions, small
/// selecting tables and lengths instead of the large buffers (user decision 2026-12-09: no hashing on load).
/// - Keyed by bytes: the base constant template (43,008 B; profile and biome constants) and the grass layer
///   tables, a few KiB that select the Environment Detail block.
/// - Keyed by length: the base globals (t34 cubemap, t37 LUT) and the grass codes, runtime tail (about 53 MiB)
///   and wind. These are copied or built from the installed game files, which the build identity already
///   covers, by code versioned by [`crate::bank_template::BASE_PACKET_REVISION`] and
///   [`super::grass::GRASS_TEMPLATE_REVISION`].
fn generated_input_identity_fields(inputs: &WindowInputs, field: &mut impl FnMut(&[u8])) {
    let len = |b: &[u8]| (b.len() as u64).to_le_bytes();
    let [cb, globals] = inputs.base.cache_inputs();
    field(&crate::bank_template::BASE_PACKET_REVISION.to_le_bytes());
    field(&inputs.base.global_count().to_le_bytes());
    field(cb);
    field(&len(globals));
    let (layers, part_lens) = inputs.grass.cache_input_lengths();
    field(super::grass::GRASS_TEMPLATE_REVISION.as_bytes());
    field(layers);
    for n in part_lens {
        field(&(n as u64).to_le_bytes());
    }
}

pub struct StageCache {
    file: PathBuf,
    /// The stage key, the length-prefixed identity fields as bytes.
    key: Arc<[u8]>,
    ring: Option<[Hash; 2]>,
    window: [i32; 2],
    /// The live grass template's identity and runtime tail; the writer records the
    /// identity when the runtime grass suffix is that tail, and the reader reuses the tail for it.
    template: Option<(Arc<str>, std::sync::Weak<[u8]>)>,
}
impl StageCache {
    /// Only the original installed source path has a stable build identity. A
    /// custom source/inspection remains on the normal live preparation path.
    pub fn installed(
        act: u8,
        window: [i32; 2],
        scene: &crate::generation::assembled::AssembledPiece,
        inputs: &WindowInputs,
        compute_input: &[u8],
        ring: &RingOutputs,
        compute_device: &[u8],
    ) -> Option<Self> {
        use d2r_assets::{casc::CascSource, gamefiles, gamefiles_index, prepared};
        gamefiles::active()?;
        if prepared::mode() != prepared::Mode::On
            || gamefiles::offline()
            || std::env::var("D2R_STAGE_DISK_CACHE").is_ok_and(|v| v == "0")
            || ["D2R_GRUNGE_DUMP", "D2R_VARIATION_INPUTS"]
                .iter()
                .any(|k| std::env::var_os(k).is_some())
        {
            return None;
        }
        let build = gamefiles_index::build_key(&CascSource::locate_game())?;
        // The key is the length-prefixed fields themselves,
        // stored in the file and compared byte for byte on load, not a hash of them. The file name
        // comes from the structural fields only ([`Self::path`]).
        let mut key = Vec::new();
        let mut field = |b: &[u8]| {
            key.extend_from_slice(&(b.len() as u64).to_le_bytes());
            key.extend_from_slice(b);
        };
        // Generator revisions, not the client version (user decision 2026-12-09): the stage rebuilds when
        // packet emission, the ring or the compute changes, never on an unrelated client update.
        field(b"stage-key-generators1209");
        // The manifest carries the build-time digests the load uses instead of hashing
        // (texture payloads, thins, grass input, wind, runtime grass spans); caches without them miss once.
        field(b"stage-digests1209");
        field(super::STAGE_PACKETS_REVISION.as_bytes());
        // Draw receipts carry the original mesh position (caster gate); older
        // cached receipts lack it, so they are cooked again once.
        field(b"draw-receipt-mesh1300");
        let detail = crate::model_detail::settings();
        if detail.character_lod() != 0 || detail.environment_lod() != 0 {
            field(b"original-model-detail-v2");
            field(&[detail.character_detail, detail.environment_detail]);
        }
        let quality = d2r_assets::texture::TextureQuality::startup();
        if quality != d2r_assets::texture::TextureQuality::VeryHigh {
            field(b"original-mip-range-v1");
            field(quality.name().as_bytes());
        }
        // The engine workspace version (`CARGO_PKG_VERSION`) is no longer keyed: it changes with engine releases.
        field(&build);
        field(&[act]);
        field(&serde_json::to_vec(&scene.to_json()).ok()?);
        field(&serde_json::to_vec(&window).ok()?);
        compute_input_identity_fields(compute_input, &mut field);
        ring_identity_fields(ring, compute_device, &mut field);
        generated_input_identity_fields(inputs, &mut field);
        let camera = &inputs.camera;
        field(
            &serde_json::to_vec(&(
                camera.width,
                camera.height,
                camera.view,
                camera.inverse_view,
                camera.view_projection,
            ))
            .ok()?,
        );
        for k in [
            "D2R_AT_IN_BANK",
            "D2R_FOLDER_PART_RULE",
            "D2R_FOLIAGE_OPAQUE",
            "D2R_FOLIAGE20",
            "D2R_GRASS_FRAME",
            "D2R_GRASS_HEIGHT_PASS",
            "D2R_GRASS_HEIGHT_RESIDENT",
            "D2R_GRASS_RING_RESIDENT",
            "D2R_GRUNGE",
            "D2R_MISSING_MAP",
            "D2R_PART_ADMISSION",
            "D2R_RAW_MESH",
            "D2R_REST_BAKE",
            "D2R_SCALAR_B4",
            "D2R_SCENE_EAGER",
            "D2R_SLOT12_GATE",
            "D2R_TERRAIN_INDEX",
        ] {
            field(k.as_bytes());
            field(&serde_json::to_vec(&std::env::var(k).ok()).ok()?);
        }
        // The switched terrain ring size (its env value alone does not name the size under `formula`).
        let ring_n = crate::generation::terrain_cache::ring_texels();
        if ring_n != crate::generation::terrain_cache::RING_DIMENSION {
            field(b"D2R_TERRAIN_RING1211");
            field(&ring_n.to_le_bytes());
        }
        Some(Self {
            file: Self::path(act),
            key: key.into(),
            ring: ring.resident,
            window,
            template: inputs.grass.runtime_tail_weak().map(|w| (Arc::from(inputs.grass.identity()), w)),
        })
    }

    fn path(act: u8) -> PathBuf {
        use d2r_assets::prepared;
        std::env::var_os("D2R_BESTIARY_STAGE_CACHE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::var_os(prepared::ENV_DIR)
                    .map(PathBuf::from)
                    .unwrap_or_else(prepared::default_dir)
                    .join("bestiary-stage-packets")
            })
            .join({
                let mut stem = format!("act-{act}");
                let texture = d2r_assets::texture::TextureQuality::startup();
                if texture != d2r_assets::texture::TextureQuality::VeryHigh {
                    stem.push_str(&format!("-{}", texture.name()));
                }
                let detail = crate::model_detail::settings();
                if detail.character_lod() != 0 || detail.environment_lod() != 0 {
                    stem.push_str(&format!("-c{}-e{}", detail.character_detail, detail.environment_detail));
                }
                format!("{stem}.bin")
            })
    }

    /// Prime the operating system file cache with bounded memory. The ordinary
    /// read checks the source identity and the file structure; it does not hash
    /// block contents (user decision 2026-12-09).
    pub fn prefetch_existing(act: u8, cancel: &std::sync::atomic::AtomicBool) -> io::Result<u64> {
        use d2r_assets::{gamefiles, prepared};
        if gamefiles::active().is_none() || gamefiles::offline() || prepared::mode() != prepared::Mode::On
            || std::env::var("D2R_STAGE_DISK_CACHE").as_deref() == Ok("0")
        {
            return Ok(0);
        }
        let mut file = match File::open(Self::path(act)) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(e),
        };
        let len = file.metadata()?.len();
        if len > MAX_FILE { return Err(invalid()); }
        let mut scratch = vec![0; 256 << 10];
        let mut bytes = 0;
        while bytes < len && !cancel.load(Ordering::Acquire) {
            let take = (len - bytes).min(scratch.len() as u64) as usize;
            file.read_exact(&mut scratch[..take])?;
            bytes += take as u64;
        }
        Ok(bytes)
    }

    pub fn exists(&self) -> bool {
        self.file.is_file()
    }

    pub fn read(&self) -> io::Result<StageData> {
        self.read_sharing(crate::generation::stream_source::payload_share_enabled(), None)
    }

    pub fn read_with_inputs(&self, inputs: &WindowInputs) -> io::Result<StageData> {
        self.read_with_inputs_timed(inputs).map(|(data, _)| data)
    }

    /// [`Self::read_with_inputs`] with the time split of the read ([`ReadTiming`]).
    pub fn read_with_inputs_timed(&self, inputs: &WindowInputs) -> io::Result<(StageData, ReadTiming)> {
        let tail = inputs.grass.tail_arc().map_err(|e| io::Error::other(e.to_string()))?;
        self.read_timed(
            crate::generation::stream_source::payload_share_enabled(),
            Some((inputs.grass.identity(), &tail)),
        )
    }

    /// [`Self::read`] with the level arena of perfb PF3 set explicitly.
    fn read_sharing(&self, share: bool, template: Option<(&str, &Arc<[u8]>)>) -> io::Result<StageData> {
        self.read_timed(share, template).map(|(data, _)| data)
    }

    /// User decision 2026-12-09: no content hashing on load. A damaged file on disk is not
    /// detected here; what is checked is structure (magic, key bytes, manifest size and JSON,
    /// block sizes against the file length, LZ4 bounds and decoded lengths), and any failure
    /// makes the caller rebuild the cache. The stored XXH3-64 block keys and the manifest SHA-256
    /// stay in the file (written at build time) and are not checked here. deps 1209: the
    /// digests the manifest stored at build time ([`Digests`]) are handed to admission, which
    /// then hashes none of these bytes (debug builds check them where they are used).
    fn read_timed(&self, share: bool, template: Option<(&str, &Arc<[u8]>)>) -> io::Result<(StageData, ReadTiming)> {
        let mut timing = ReadTiming::default();
        let opened = Instant::now();
        let file = File::open(&self.file)?;
        let length = file.metadata()?.len();
        if length > MAX_FILE {
            return Err(invalid());
        }
        let mut r = BufReader::new(file);
        if take::<8>(&mut r)? != *MAGIC {
            return Err(invalid());
        }
        // The stored key must equal this stage's key byte for byte (the length is
        // checked before anything is allocated); any difference is a miss.
        let key_len = u32::from_le_bytes(take(&mut r)?) as usize;
        if key_len != self.key.len() {
            return Err(invalid());
        }
        let mut stored_key = vec![0; key_len];
        r.read_exact(&mut stored_key)?;
        if stored_key[..] != self.key[..] {
            return Err(invalid());
        }
        drop(stored_key);
        let count = u32::from_le_bytes(take(&mut r)?) as usize;
        if count > MAX_META {
            return Err(invalid());
        }
        // The manifest SHA-256 slot keeps the v002 layout; it is written, not checked. A damaged
        // manifest fails the JSON parse or the size checks below.
        let _manifest_sha = take::<32>(&mut r)?;
        let mut body = vec![0; count];
        r.read_exact(&mut body)?;
        let meta: Manifest = serde_json::from_slice(&body).map_err(io::Error::other)?;
        if meta.blocks.len() > 100_000 || meta.window != self.window {
            return Err(invalid());
        }
        let offset = (8 + 4 + key_len + 4 + 32) as u64 + count as u64;
        let expected = meta
            .blocks
            .iter()
            .try_fold(offset, |n, b| n.checked_add(b.1 as u64))
            .ok_or_else(invalid)?;
        if expected != length {
            return Err(invalid());
        }
        let decoded = meta
            .blocks
            .iter()
            .try_fold(0u64, |n, b| n.checked_add(b.0 as u64));
        if decoded.is_none_or(|size| size > MAX_FILE) {
            return Err(invalid());
        }
        // perfb PF3: with payload sharing, every level block is restored straight into one
        // arena in level order (each texture's levels back to back), so admission borrows the
        // arena instead of copying each texture out of separate blocks.
        let plan = share
            .then(|| ArenaPlan::new(&meta))
            .flatten();
        let mut arena: Option<Arc<[u8]>> = plan
            .as_ref()
            .map(|p| unsafe { Arc::<[u8]>::new_zeroed_slice(p.total).assume_init() });
        let mut others = vec![false; meta.blocks.len()];
        for i in [meta.bank.thin, meta.foliage.thin, meta.grass, meta.wind]
            .into_iter()
            .chain(meta.runtime.iter().copied())
        {
            if let Some(o) = others.get_mut(i) {
                *o = true;
            }
        }
        let tail_index = match meta.runtime.as_slice() {
            [_, tail] => Some(*tail),
            _ => None,
        };
        timing.manifest = opened.elapsed();
        timing.blocks = meta.blocks.len();
        let mut blocks = Vec::with_capacity(meta.blocks.len());
        for (index, (size, stored, _)) in meta.blocks.iter().enumerate() {
            if stored > size {
                return Err(invalid());
            }
            let slots = plan.as_ref().map_or(&[][..], |p| &p.slots[index][..]);
            if let (Some(arena), Some(&first), false) = (arena.as_mut(), slots.first(), others[index]) {
                // A level-only block goes to its first arena slot, then to any repeated slot.
                let all = Arc::get_mut(arena).expect("restoring arena is exclusive");
                read_block(&mut r, *stored, &mut all[first..first + size], &mut timing)?;
                let copying = Instant::now();
                for &at in &slots[1..] {
                    all.copy_within(first..first + size, at);
                }
                timing.copy += copying.elapsed();
                blocks.push(None);
                continue;
            }
            // Every byte pattern is a valid u8. Read/decompress directly into the
            // final shared allocation so original mip data does not need a second copy.
            // The tail block is the live template when the manifest names the live
            // template's identity for it (recorded at build time); no read, no decode, no hash.
            let reuse = template.filter(|(identity, t)| {
                tail_index == Some(index) && t.len() == *size && meta.tail_template.as_deref() == Some(*identity)
            });
            let data = match reuse {
                Some((_, tail)) => skip_to_template(&mut r, *stored, tail, &mut timing)?,
                None => {
                    let mut data = unsafe { Arc::<[u8]>::new_zeroed_slice(*size).assume_init() };
                    read_block(&mut r, *stored, Arc::get_mut(&mut data).unwrap(), &mut timing)?;
                    data
                }
            };
            if let Some(arena) = arena.as_mut() {
                let all = Arc::get_mut(arena).expect("restoring arena is exclusive");
                let copying = Instant::now();
                for &at in slots {
                    all[at..at + size].copy_from_slice(&data);
                }
                timing.copy += copying.elapsed();
            }
            blocks.push(Some(data));
        }
        let block = |i: usize| blocks.get(i).cloned().flatten().ok_or_else(invalid);
        // Hand the build-time digests to admission, keyed by the restored allocations.
        for (role, kind, digests) in [
            (&meta.bank, PacketKind::Bank, &meta.digests.bank),
            (&meta.foliage, PacketKind::Foliage, &meta.digests.foliage),
        ] {
            if let Some(d) = digests {
                note_stage_digests(&block(role.thin)?, kind, d.clone());
            }
        }
        let grass_input = block(meta.grass)?;
        note_hashed(&grass_input, meta.digests.grass);
        let wind = block(meta.wind)?;
        note_small_digest(&wind, meta.digests.wind);
        let mut arena_roles = plan.map(|p| p.roles.map(Some));
        // mesh: the draws' upload keys stored with the stats travel with the restored packets.
        let mesh_ids = [meta.bank_stats.mesh_ids.shared(), meta.foliage_stats.mesh_ids.shared()];
        let mut packet = |p: Role, role: usize| -> io::Result<StreamPacket> {
            let restored = match (arena.as_ref(), arena_roles.as_mut().and_then(|r| r[role].take())) {
                (Some(arena), Some(levels)) => {
                    PacketSpans::from_cache_arena(block(p.thin)?, arena.clone(), levels, self.ring)
                }
                _ => {
                    let levels = p
                        .levels
                        .into_iter()
                        .map(|(at, i)| Ok((at, block(i)?)))
                        .collect::<io::Result<_>>()?;
                    PacketSpans::from_cache(block(p.thin)?, levels, self.ring)
                }
            };
            Ok(StreamPacket::Spans(restored.ok_or_else(invalid)?.with_mesh_ids(mesh_ids[role].clone())))
        };
        let grass = match (meta.runtime.as_slice(), meta.digests.runtime.as_slice()) {
            ([i], [sha]) => GrassRuntimePacket::hashed(block(*i)?, *sha).map_err(io::Error::other)?,
            ([a, b], [sa, sb]) => GrassRuntimePacket::segmented_hashed(block(*a)?, block(*b)?, *sa, *sb)
                .map_err(io::Error::other)?,
            _ => return Err(invalid()),
        };
        let data = StageData {
            key: self.window,
            bank: packet(meta.bank, 0)?,
            foliage: packet(meta.foliage, 1)?,
            grass_input,
            runtime_grass: grass,
            source_wind: wind.to_vec(),
            bank_stats: meta.bank_stats,
            foliage_stats: meta.foliage_stats,
            terrain_triangles: meta.triangles,
            timing: WindowTiming::default(),
        };
        Ok((data, timing))
    }

    /// Start local persistence while the stage worker sets up the visible scene.
    /// There is one writer and no buffered queue of retained scene data. Rapid
    /// switches can wait for its preceding job before handing off their packet.
    pub fn store_during_upload(self, act: u8, data: &StageData) {
        use std::sync::{
            OnceLock,
            mpsc::{self, SyncSender},
        };
        type Job = (u8, StageCache, StageData, Writing);
        static SENDER: OnceLock<Option<SyncSender<Job>>> = OnceLock::new();
        fn persist((act, cache, data, _writing): Job) {
            let at = std::time::Instant::now();
            match cache.store(&data) {
                Ok(()) => println!(
                    "906 Cinematic Act {act} stored cooked window in {:.1} ms",
                    at.elapsed().as_secs_f64() * 1000.
                ),
                Err(e) => eprintln!("906 Cinematic Act {act} could not store cooked window: {e}"),
            }
        }
        let writer = SENDER.get_or_init(|| {
            let (send, recv) = mpsc::sync_channel(0);
            std::thread::Builder::new()
                .name("bestiary-stage-cache".into())
                .spawn(move || {
                    for job in recv {
                        persist(job);
                    }
                })
                .ok()
                .map(|_| send)
        });
        // Packet payloads, textures and grass spans retain their immutable memory.
        WRITING.fetch_add(1, Ordering::AcqRel);
        let job = (act, self, data.clone(), Writing);
        if let Some(writer) = writer {
            if let Err(disconnected) = writer.send(job) {
                persist(disconnected.0);
            }
        } else {
            persist(job);
        }
    }

    pub fn store(&self, data: &StageData) -> io::Result<()> {
        let parent = self.file.parent().ok_or_else(invalid)?;
        fs::create_dir_all(parent)?;
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let temp = self.file.with_extension(format!(
            "{}-{}.tmp",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let file = File::options().create_new(true).write(true).open(&temp)?;
        let result = self
            .write_packet(BufWriter::new(file), data)
            .and_then(|_| fs::rename(&temp, &self.file));
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }

    fn write_packet(&self, mut w: impl Write, data: &StageData) -> io::Result<()> {
        let mut blocks = Blocks::default();
        let bank = blocks.role(&data.bank, self.ring)?;
        let foliage = blocks.role(&data.foliage, self.ring)?;
        let grass = blocks.add(&data.grass_input, true);
        let wind = blocks.add(&data.source_wind, true);
        let runtime: Vec<usize> = data
            .runtime_grass
            .chunks()
            .map(|b| blocks.add(b, true))
            .collect();
        // The digests admission needs, computed here once at build time.
        let role_digests = |p: &StreamPacket, kind: PacketKind| match p {
            StreamPacket::Spans(spans) => stage_digests(spans, kind).ok(),
            StreamPacket::Original(_) => None,
        };
        let digests = Digests {
            bank: role_digests(&data.bank, PacketKind::Bank),
            foliage: role_digests(&data.foliage, PacketKind::Foliage),
            grass: Sha256::digest(&data.grass_input).into(),
            wind: Sha256::digest(&data.source_wind).into(),
            runtime: data.runtime_grass.chunk_shas(),
        };
        // The runtime grass suffix is the live template's tail allocation: record its identity.
        let tail_template = self.template.as_ref().and_then(|(identity, tail)| {
            let tail = tail.upgrade()?;
            let last = data.runtime_grass.chunks().last()?;
            (runtime.len() == 2 && std::ptr::eq(last.as_ptr(), tail.as_ptr()) && last.len() == tail.len())
                .then(|| identity.to_string())
        });
        let meta = Manifest {
            window: data.key,
            bank,
            foliage,
            grass,
            wind,
            runtime,
            triangles: data.terrain_triangles,
            bank_stats: data.bank_stats.clone(),
            foliage_stats: data.foliage_stats.clone(),
            blocks: blocks.digests,
            digests,
            tail_template,
        };
        let header = serde_json::to_vec(&meta).map_err(io::Error::other)?;
        let decoded = meta
            .blocks
            .iter()
            .try_fold(0u64, |n, block| n.checked_add(block.0 as u64));
        if header.len() > MAX_META
            || self.key.len() > MAX_META
            || decoded.is_none_or(|size| size > MAX_FILE)
            || meta
                .blocks
                .iter()
                .try_fold((8 + 4 + self.key.len() + 4 + 32 + header.len()) as u64, |n, b| n.checked_add(b.1 as u64))
                .is_none_or(|n| n > MAX_FILE)
        {
            return Err(invalid());
        }
        w.write_all(MAGIC)?;
        w.write_all(&(self.key.len() as u32).to_le_bytes())?;
        w.write_all(&self.key)?;
        w.write_all(&(header.len() as u32).to_le_bytes())?;
        w.write_all(&Sha256::digest(&header))?;
        w.write_all(&header)?;
        for b in blocks.data {
            w.write_all(&b)?;
        }
        w.flush()
    }
}
/// Reads one stored block into `out` (its decoded size). No content check (user decision
/// 2026-12-09): a raw block is read as it is; a packed block must decode within LZ4's bounds to
/// exactly `out.len()` bytes, the structural check that costs nothing.
fn read_block(r: &mut impl Read, stored: usize, out: &mut [u8], t: &mut ReadTiming) -> io::Result<()> {
    let reading = Instant::now();
    if stored == out.len() {
        r.read_exact(out)?;
        t.read += reading.elapsed();
        return Ok(());
    }
    let mut packed = vec![0; stored];
    r.read_exact(&mut packed)?;
    t.read += reading.elapsed();
    decode(&packed, out, t)
}

fn decode(packed: &[u8], out: &mut [u8], t: &mut ReadTiming) -> io::Result<()> {
    let decoding = Instant::now();
    let decoded = lz4_flex::block::decompress_into(packed, out).map_err(|_| invalid());
    t.lz4 += decoding.elapsed();
    if decoded? != out.len() {
        return Err(invalid());
    }
    Ok(())
}

/// The grass runtime tail block of a stage read with inputs, when the manifest names the live
/// template's identity for it (deps 1209, user decision 2026-12-09: no content hashing on
/// load). Whether the block *is* the live template is an identity question: the writer recorded
/// [`super::grass::GrassTemplate::identity`] when the stored suffix was that template's tail
/// allocation, and an equal identity names equal bytes. The stored bytes are skipped (no read, no
/// decode, no hash); the file length was checked against the manifest's block sizes before any block.
fn skip_to_template<R: Seek>(r: &mut R, stored: usize, template: &Arc<[u8]>, t: &mut ReadTiming) -> io::Result<Arc<[u8]>> {
    let skipping = Instant::now();
    r.seek(SeekFrom::Current(i64::try_from(stored).map_err(|_| invalid())?))?;
    t.read += skipping.elapsed();
    t.tail_reused = true;
    Ok(template.clone())
}

/// perfb PF3: where each level of the two roles lies in the restored level arena.
/// Consecutive subresource levels of one texture use sit 8 thin bytes apart (one length word);
/// such a run is placed back to back. A run identical to one already placed (the same blocks in
/// the same order, e.g. a texture both packets carry) reuses that place; any other run gets
/// fresh space, even for blocks placed before, so every texture stays contiguous.
struct ArenaPlan {
    total: usize,
    slots: Vec<Vec<usize>>,
    roles: [Vec<(usize, std::ops::Range<usize>)>; 2],
}
impl ArenaPlan {
    fn new(meta: &Manifest) -> Option<Self> {
        let size = |i: usize| meta.blocks.get(i).map(|b| b.0);
        let mut slots = vec![Vec::new(); meta.blocks.len()];
        let mut total = 0usize;
        let mut roles = [Vec::new(), Vec::new()];
        for (role, levels) in [&meta.bank.levels, &meta.foliage.levels].into_iter().enumerate() {
            let mut k = 0;
            while k < levels.len() {
                let mut e = k + 1;
                while e < levels.len() && levels[e].0.checked_sub(levels[e - 1].0) == Some(8) {
                    e += 1;
                }
                let run = &levels[k..e];
                let first: &Vec<usize> = slots.get(run[0].1)?;
                let reuse = first.iter().copied().find(|&start| {
                    let mut at = start;
                    run.iter().all(|&(_, i)| {
                        let placed = slots.get(i).is_some_and(|s| s.contains(&at));
                        at += size(i).unwrap_or(0);
                        placed
                    })
                });
                let mut at = reuse.unwrap_or(total);
                for &(thin_at, i) in run {
                    let n = size(i)?;
                    if reuse.is_none() {
                        slots[i].push(at);
                    }
                    roles[role].push((thin_at, at..at.checked_add(n)?));
                    at = at.checked_add(n)?;
                }
                if reuse.is_none() {
                    total = at;
                }
                k = e;
            }
        }
        (total as u64 <= MAX_FILE).then_some(Self { total, slots, roles })
    }
}

fn take<const N: usize>(r: &mut impl Read) -> io::Result<[u8; N]> {
    let mut b = [0; N];
    r.read_exact(&mut b)?;
    Ok(b)
}
#[derive(Serialize, Deserialize)]
struct Role {
    thin: usize,
    levels: Vec<(usize, usize)>,
}
#[derive(Serialize, Deserialize)]
struct Manifest {
    window: [i32; 2],
    bank: Role,
    foliage: Role,
    grass: usize,
    wind: usize,
    runtime: Vec<usize>,
    triangles: usize,
    bank_stats: PacketStats,
    foliage_stats: PacketStats,
    /// Per stored block: decoded size, stored size and the XXH3-64 key the writer deduplicated it by
    /// (mesh: written for inspection, not read back; no content check on load).
    blocks: Vec<(usize, usize, u64)>,
    digests: Digests,
    /// The identity of the live grass template whose tail is the runtime grass suffix block.
    #[serde(default)]
    tail_template: Option<String>,
}
/// SHA-256 digests computed
/// once when the stage is stored, read back on load and handed to admission: per span packet the
/// thin and every texture payload ([`StageDigests`]; `None` for a packet that does not walk),
/// the grass input, the source wind and each runtime grass span (in `runtime` order).
#[derive(Serialize, Deserialize)]
struct Digests {
    bank: Option<StageDigests>,
    foliage: Option<StageDigests>,
    grass: Hash,
    wind: Hash,
    runtime: Vec<Hash>,
}
#[derive(Default)]
struct Blocks<'a> {
    pointers: HashMap<(usize, usize), usize>,
    /// mesh (user decision 2026-12-09): blocks deduplicated by their XXH3-64 key through the
    /// identity hasher; a 64-bit collision is accepted (no content compare).
    unique: KeyMap<usize>,
    data: Vec<Cow<'a, [u8]>>,
    digests: Vec<(usize, usize, u64)>,
}
impl<'a> Blocks<'a> {
    fn add(&mut self, b: &'a [u8], compress: bool) -> usize {
        let pointer = (b.as_ptr() as usize, b.len());
        if let Some(&i) = self.pointers.get(&pointer) {
            return i;
        }
        let digest = twox_hash::XxHash3_64::oneshot(b);
        let index = self.insert(digest, Cow::Borrowed(b), compress);
        self.pointers.insert(pointer, index);
        index
    }
    /// perfb PF3: an owned block (a borrowing packet thin copied into one allocation); the
    /// same digest, compression and dedup as [`Self::add`], so the stored bytes are the same.
    fn add_owned(&mut self, b: Vec<u8>, compress: bool) -> usize {
        let digest = twox_hash::XxHash3_64::oneshot(&b);
        self.insert(digest, Cow::Owned(b), compress)
    }
    fn insert(&mut self, digest: u64, b: Cow<'a, [u8]>, compress: bool) -> usize {
        *self.unique.entry(digest).or_insert_with(|| {
            let i = self.data.len();
            let mut data = b;
            let b = &data[..];
            if compress && b.len() >= 8192 {
                let packed = lz4_flex::block::compress(b);
                if packed.len() < b.len() - b.len() / 8 {
                    let raw = b.len();
                    data = Cow::Owned(packed);
                    self.digests.push((raw, data.len(), digest));
                    self.data.push(data);
                    return i;
                }
            }
            self.digests.push((b.len(), data.len(), digest));
            self.data.push(data);
            i
        })
    }
    fn role(&mut self, p: &'a StreamPacket, ring: Option<[Hash; 2]>) -> io::Result<Role> {
        let StreamPacket::Spans(p) = p else {
            return Err(invalid());
        };
        if p.resident != ring {
            return Err(invalid());
        }
        let thin = match p.thin().contiguous_bytes() {
            Some(thin) => self.add(thin, true),
            None => self.add_owned(p.thin().materialize(), true),
        };
        let mut levels = Vec::new();
        while let Some((at, b)) = p.level(levels.len()) {
            levels.push((at, self.add(b, false)));
        }
        Ok(Role { thin, levels })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generation::window_packets::packet::{DrawReceipt, PacketSpans};

    /// The inline ring key is the producer's inputs and
    /// device identity, never the plane bytes; the resident key is unchanged.
    #[test]
    fn inline_ring_key_reads_no_plane_bytes() {
        use crate::generation::window_packets::packet::RingFormat;
        let key = |ring: &RingOutputs, device: &[u8]| -> Hash {
            let mut h = Sha256::new();
            ring_identity_fields(ring, device, &mut |b: &[u8]| {
                h.update((b.len() as u64).to_le_bytes());
                h.update(b);
            });
            h.finalize().into()
        };
        let planes = |v: u8| -> Arc<[u8]> { Arc::from(vec![v; 64]) };
        let inline = |v: u8, format| RingOutputs { u4: planes(v), u5: planes(v), u6: planes(v), u7: planes(v), format, resident: None };
        let gpu_a = br#"{"vendor":4318,"device":9860,"driver":"NVIDIA","driver_info":"581.57","backend":"Dx12"}"#;
        let gpu_b = br#"{"vendor":4318,"device":9860,"driver":"NVIDIA","driver_info":"581.80","backend":"Dx12"}"#;
        let a = key(&inline(1, RingFormat::Rgba8Unorm), gpu_a);
        assert_eq!(a, key(&inline(2, RingFormat::Rgba8Unorm), gpu_a), "plane bytes are not part of the key");
        assert_ne!(a, key(&inline(1, RingFormat::Rgba8Unorm), gpu_b), "a driver change rebuilds");
        assert_ne!(a, key(&inline(1, RingFormat::Rgba32Float), gpu_a), "the texel form is keyed");
        let resident = |ids| RingOutputs { resident: Some(ids), ..inline(1, RingFormat::Rgba8Unorm) };
        let r = key(&resident([[3; 32], [7; 32]]), gpu_a);
        assert_eq!(r, key(&resident([[3; 32], [7; 32]]), gpu_b), "resident keys stay the two ring identities");
        assert_ne!(r, key(&resident([[3; 32], [8; 32]]), gpu_a));
        // The resident key is exactly the former one: the two identities as length-prefixed fields.
        let mut h = Sha256::new();
        for id in [[3u8; 32], [7; 32]] {
            h.update(32u64.to_le_bytes());
            h.update(id);
        }
        assert_eq!(r, <Hash>::from(h.finalize()));
    }

    /// deps 1209 (user: version the generator, not the client; no hashing on load). The compute input is
    /// keyed by header, tile records, length, ring anchor and generator revisions; its arrays and masks are
    /// not read. The compile-time FNV-1a used for shader-identity fingerprints matches the published
    /// vectors and evaluates in a `const`.
    #[test]
    fn compute_input_key_skips_arrays_and_fnv_is_const() {
        use crate::generation::terrain_cache::{HEADER_BYTES, TILE_COUNT, TILE_RECORD_BYTES};
        use crate::generation::window_producer::{fnv1a64_parts, fnv1a64_update};
        let key = |input: &[u8]| -> Hash {
            let mut h = Sha256::new();
            compute_input_identity_fields(input, &mut |b: &[u8]| {
                h.update((b.len() as u64).to_le_bytes());
                h.update(b);
            });
            h.finalize().into()
        };
        let tiles = 4 + TILE_COUNT * TILE_RECORD_BYTES;
        let packet = |array: u8, arrays: usize| {
            let mut p = vec![1u8; HEADER_BYTES];
            p.extend(std::iter::repeat_n(array, arrays));
            p.extend(std::iter::repeat_n(2u8, tiles));
            p
        };
        let a = key(&packet(5, 4096));
        assert_eq!(a, key(&packet(6, 4096)), "array and mask bytes are not part of the key");
        assert_ne!(a, key(&packet(5, 4097)), "the length is keyed");
        let mut header = packet(5, 4096);
        header[17] ^= 1;
        assert_ne!(a, key(&header), "the header (CB4) is keyed");
        let mut tile = packet(5, 4096);
        let last = tile.len() - 1;
        tile[last] ^= 1;
        assert_ne!(a, key(&tile), "the tile records are keyed");
        // A short fixture is keyed whole.
        assert_ne!(key(&[1, 2, 3]), key(&[1, 2, 4]));

        const BASIS: u64 = 0xcbf2_9ce4_8422_2325;
        assert_eq!(fnv1a64_update(BASIS, b""), BASIS);
        assert_eq!(fnv1a64_update(BASIS, b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a64_update(BASIS, b"foobar"), 0x8594_4171_f739_67e8);
        const PINNED: u64 = fnv1a64_parts(&[b"ab", b"c"]);
        assert_eq!(PINNED, fnv1a64_parts(&[b"ab", b"c"]));
        assert_ne!(PINNED, fnv1a64_parts(&[b"a", b"bc"]), "parts are length-prefixed");
    }

    /// The tail reuse is identity, not integrity. The
    /// writer records the live template's identity when the runtime grass suffix is that template's
    /// tail allocation; a read with the same identity skips the stored bytes (no read, no decode, no
    /// hash) and returns the live tail, even over damaged stored bytes. Another identity, a live tail
    /// of another length, or a stage stored without that template reads the block into its own
    /// allocation. The runtime grass spans restore with their stored digests.
    ///
    /// A restored two-span packet always carries the composite content address
    /// (`Snapshot::from_segments_hashed`: the stored span digests cannot form the whole-stream
    /// SHA-256), so the generated packet is built with the composite identity too, the production
    /// default (`D2R_GRASS_COMPOSITE_SHA` unset); unit tests otherwise default to whole-stream.
    #[test]
    fn runtime_tail_reuse_is_identity() {
        crate::snapshot::GRASS_COMPOSITE_TEST.with(|c| c.set(true));
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                crate::snapshot::GRASS_COMPOSITE_TEST.with(|c| c.set(false));
            }
        }
        let _reset = Reset;
        let dir = std::env::temp_dir().join(format!("d2rvs-stage-tail-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tail: Arc<[u8]> = (0..20000u32).map(|i| (i % 251) as u8).collect();
        let prefix: Arc<[u8]> = Arc::from(&b"D2GRRUN1prefix"[..]);
        let identity = "grass-template-v1;parts=files:x|1|2;;env=5;layers=[]";
        let thin: Arc<[u8]> = vec![4, 5, 6].into();
        let level: Arc<[u8]> = vec![0xff; 16].into();
        let role = || StreamPacket::Spans(PacketSpans::from_cache(thin.clone(), vec![(1, level.clone())], None).unwrap());
        let stats = PacketStats { draws: 1, receipts: vec![DrawReceipt { technique: "StandardMaterial", ..Default::default() }], ..Default::default() };
        let data = StageData {
            key: [0, 0], bank: role(), foliage: role(), grass_input: vec![3].into(),
            runtime_grass: GrassRuntimePacket::segmented(prefix.clone(), tail.clone()).unwrap(),
            source_wind: vec![1], bank_stats: stats.clone(), foliage_stats: stats, terrain_triangles: 10,
            timing: WindowTiming::default(),
        };
        let cache = |name: &str, template: Option<&Arc<[u8]>>| StageCache {
            file: dir.join(name), key: Arc::from(&[6u8; 32][..]), ring: None, window: [0, 0],
            template: template.map(|t| (Arc::from(identity), Arc::downgrade(t))),
        };
        let runtime = |d: &StageData| d.runtime_grass.chunks().map(|c| c.to_vec()).collect::<Vec<_>>();
        let last = |d: &StageData| d.runtime_grass.chunks().last().unwrap().as_ptr();

        let with = cache("act-1.bin", Some(&tail));
        with.store(&data).unwrap();
        let (restored, t) = with.read_timed(false, Some((identity, &tail))).unwrap();
        assert!(t.tail_reused);
        assert_eq!(last(&restored), tail.as_ptr(), "the live tail allocation");
        assert_eq!(runtime(&restored), runtime(&data));
        assert_eq!(restored.runtime_grass.sha256(), data.runtime_grass.sha256());
        assert_eq!((t.hashed_bytes, t.hash), (0, Duration::ZERO), "no hash on load");
        // Identity, not integrity: damaged stored tail bytes are not read.
        let good = std::fs::read(&with.file).unwrap();
        let mut damaged = good.clone();
        *damaged.last_mut().unwrap() ^= 0x55;
        std::fs::write(&with.file, &damaged).unwrap();
        let (again, t) = with.read_timed(false, Some((identity, &tail))).unwrap();
        assert!(t.tail_reused && last(&again) == tail.as_ptr());
        std::fs::write(&with.file, &good).unwrap();
        // Another identity, or a live tail of another length: read into its own allocation.
        let short: Arc<[u8]> = Arc::from(&tail[..100]);
        for (id, live) in [("grass-template-v1;parts=files:y|1|2;", &tail), (identity, &short)] {
            let (r, t) = with.read_timed(false, Some((id, live))).unwrap();
            assert!(!t.tail_reused);
            assert_ne!(last(&r), tail.as_ptr());
            assert_eq!(runtime(&r), runtime(&data));
        }
        // Stored without the template, or with a template whose tail is not the suffix: nothing recorded.
        let without = cache("act-2.bin", None);
        without.store(&data).unwrap();
        let unrelated: Arc<[u8]> = tail.to_vec().into();
        let not_tail = cache("act-3.bin", Some(&unrelated));
        not_tail.store(&data).unwrap();
        for c in [&without, &not_tail] {
            let (r, t) = c.read_timed(false, Some((identity, &tail))).unwrap();
            assert!(!t.tail_reused);
            assert_eq!(runtime(&r), runtime(&data));
        }
        for c in [&with, &without, &not_tail] {
            std::fs::remove_file(&c.file).unwrap();
        }
        let _ = std::fs::remove_dir(dir);
    }

    #[test]
    fn durable_stage_bundle_restores_shared_levels_and_rejects_stale_or_corrupt_input() {
        let dir =
            std::env::temp_dir().join(format!("d2rvs-stage-cache-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("act-3.bin");
        for ring in [None, Some([[3; 32], [7; 32]])] {
            check_round_trip(&file, ring);
        }
        let _ = std::fs::remove_dir(dir);
    }

    /// perfb PF3: the arena restore yields the same logical packets and admission as the
    /// block restore; every texture's levels lie back to back, so every payload borrows the
    /// arena; a texture both packets carry is restored once; a texture that repeats one level
    /// block of another texture still gets a contiguous place of its own.
    #[test]
    fn stage_arena_restores_contiguous_textures_with_identical_admission() {
        use crate::generation::stream_source::PacketKind;
        let dir = std::env::temp_dir().join(format!("d2rvs-stage-arena-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cache = StageCache { file: dir.join("act-2.bin"), key: Arc::from(&[5u8; 32][..]), ring: None, window: [0, 0], template: None };
        let level = |seed: u8, n: usize| -> Arc<[u8]> { (0..n).map(|i| seed.wrapping_mul(17).wrapping_add(i as u8)).collect() };
        let t = |seed: u8| [level(seed, 64), level(seed + 1, 16), level(seed + 2, 4)];
        let (shared, own, other) = (t(10), t(20), t(30));
        // The third bank texture repeats the shared texture's smallest level (same block).
        let repeats = [level(40, 64), level(41, 16), shared[2].clone()];
        let bank = PacketSpans::texture_test_packet(&[shared.clone(), own, repeats]);
        let foliage = PacketSpans::texture_test_packet(&[other, shared.clone()]);
        let stats = PacketStats { draws: 1, receipts: vec![DrawReceipt { technique: "StandardMaterial", ..Default::default() }], ..Default::default() };
        let data = StageData {
            key: [0, 0], bank: StreamPacket::Spans(bank), foliage: StreamPacket::Spans(foliage),
            grass_input: vec![3].into(), runtime_grass: GrassRuntimePacket::from(Arc::<[u8]>::from([2])),
            source_wind: vec![1], bank_stats: stats.clone(), foliage_stats: stats, terrain_triangles: 10,
            timing: WindowTiming::default(),
        };
        cache.store(&data).unwrap();
        let arena = cache.read_sharing(true, None).unwrap();
        let blocks = cache.read_sharing(false, None).unwrap();
        let spans = |d: &StageData| match (&d.bank, &d.foliage) {
            (StreamPacket::Spans(a), StreamPacket::Spans(b)) => (a.clone(), b.clone()),
            _ => panic!("span packets"),
        };
        let ((ab, af), (bb, bf)) = (spans(&arena), spans(&blocks));
        for (a, b, textures) in [(&ab, &bb, 3), (&af, &bf, 2)] {
            assert_eq!(a.chunks().flatten().copied().collect::<Vec<_>>(), b.chunks().flatten().copied().collect::<Vec<_>>());
            for i in 0..textures {
                assert!(a.shared_run(3 * i, 3).is_some(), "arena texture {i} is one run");
                assert!(b.shared_run(3 * i, 3).is_none(), "block texture {i} is three allocations");
            }
            let x = a.convert_sharing(PacketKind::Bank, &|_| false, true).unwrap();
            let y = b.convert_sharing(PacketKind::Bank, &|_| false, false).unwrap();
            assert_eq!(x.metadata, y.metadata);
            assert_eq!(x.thin.sha256(), y.thin.sha256());
            for ((sx, px), (sy, py)) in x.payloads.iter().zip(&y.payloads) {
                let (px, py) = (px.as_ref().unwrap(), py.as_ref().unwrap());
                assert_eq!((sx, px.bytes()), (sy, py.bytes()));
            }
        }
        assert_eq!(ab.level(0).unwrap().1.as_ptr(), af.level(3).unwrap().1.as_ptr(), "the shared texture is restored once");
        assert_ne!(ab.level(8).unwrap().1.as_ptr(), ab.level(2).unwrap().1.as_ptr(), "a repeated block in another texture gets its own place");
        assert_eq!(ab.level(8).unwrap().1, ab.level(2).unwrap().1);
        std::fs::remove_file(&cache.file).unwrap();
        let _ = std::fs::remove_dir(dir);
    }

    /// perfb PF3: a stage whose packets borrow their thin bytes is stored as the same file,
    /// byte for byte, as the stage with copied thins, and restores to the same packets.
    #[test]
    fn borrowing_thin_stage_file_is_the_copying_file() {
        let dir = std::env::temp_dir().join(format!("d2rvs-stage-borrow-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (copy, borrow, _, _) = crate::generation::window_packets::packet::borrow_test_packets();
        let stats = PacketStats { draws: 2, receipts: vec![DrawReceipt { technique: "StandardMaterial", ..Default::default() }; 2], ..Default::default() };
        let data = |p: &PacketSpans| StageData {
            key: [0, 0], bank: StreamPacket::Spans(p.clone()), foliage: StreamPacket::Spans(p.clone()),
            grass_input: vec![3].into(), runtime_grass: GrassRuntimePacket::from(Arc::<[u8]>::from([2])),
            source_wind: vec![1], bank_stats: stats.clone(), foliage_stats: stats.clone(), terrain_triangles: 10,
            timing: WindowTiming::default(),
        };
        let cache = |name: &str| StageCache { file: dir.join(name), key: Arc::from(&[5u8; 32][..]), ring: None, window: [0, 0], template: None };
        let (a, b) = (cache("act-1.bin"), cache("act-2.bin"));
        a.store(&data(&copy)).unwrap();
        b.store(&data(&borrow)).unwrap();
        assert_eq!(std::fs::read(&a.file).unwrap(), std::fs::read(&b.file).unwrap());
        let wire = |p: &StreamPacket| match p {
            StreamPacket::Spans(p) => p.chunks().flatten().copied().collect::<Vec<_>>(),
            _ => panic!("span packet"),
        };
        for arena in [false, true] {
            let restored = b.read_sharing(arena, None).unwrap();
            assert_eq!(wire(&restored.bank), wire(&StreamPacket::Spans(copy.clone())));
            assert_eq!(wire(&restored.foliage), wire(&StreamPacket::Spans(borrow.clone())));
        }
        std::fs::remove_file(&a.file).unwrap();
        std::fs::remove_file(&b.file).unwrap();
        let _ = std::fs::remove_dir(dir);
    }

    fn check_round_trip(file: &std::path::Path, ring: Option<[Hash; 2]>) {
        let cache = StageCache {
            file: file.to_path_buf(),
            key: Arc::from(&[8u8; 32][..]),
            ring,
            window: [0, 0],
            template: None,
        };
        let thin: Arc<[u8]> = vec![4, 5, 6].into();
        let level: Arc<[u8]> = vec![0xff; 4096].into();
        let role = || {
            StreamPacket::Spans(
                PacketSpans::from_cache(
                    thin.clone(),
                    vec![(1, level.clone()), (2, level.clone())],
                    ring,
                )
                .unwrap(),
            )
        };
        let mut receipt = DrawReceipt {
            technique: "StandardMaterial",
            ..Default::default()
        };
        receipt.world[0][1] = f64::from_bits(0x3ff0000000000001);
        let stats = PacketStats {
            draws: 1,
            receipts: vec![receipt],
            ..Default::default()
        };
        let data = StageData {
            key: [0, 0],
            bank: role(),
            foliage: role(),
            grass_input: vec![3].into(),
            runtime_grass: GrassRuntimePacket::from(Arc::<[u8]>::from([2])),
            source_wind: vec![1],
            bank_stats: stats.clone(),
            foliage_stats: stats,
            terrain_triangles: 10,
            timing: WindowTiming::default(),
        };
        cache.store(&data).unwrap();
        cache.store(&data).unwrap();
        assert!(cache.file.metadata().unwrap().len() < 11000);
        let restored = cache.read().unwrap();
        let (StreamPacket::Spans(a), StreamPacket::Spans(b)) = (&restored.bank, &restored.foliage)
        else {
            panic!()
        };
        assert!(Arc::ptr_eq(a.thin().contiguous_bytes().unwrap(), b.thin().contiguous_bytes().unwrap()));
        assert_eq!(
            a.level(0).unwrap().1.as_ptr(),
            b.level(1).unwrap().1.as_ptr()
        );
        assert_eq!(a.resident, ring);
        assert_eq!(
            a.chunks().flatten().copied().collect::<Vec<_>>(),
            [&[4][..], level.as_ref(), &[5], level.as_ref(), &[6]].concat()
        );
        assert_eq!(
            restored.bank_stats.receipts[0].world[0][1].to_bits(),
            0x3ff0000000000001
        );
        let stale = StageCache {
            file: cache.file.clone(),
            key: Arc::from(&[9u8; 32][..]),
            ring,
            window: [0, 0],
            template: None,
        };
        assert!(stale.read().is_err());
        // The key is compared byte for byte; a longer or shorter key misses too.
        for key in [&[8u8; 33][..], &[8u8; 31][..]] {
            let other = StageCache { file: cache.file.clone(), key: Arc::from(key), ring, window: [0, 0], template: None };
            assert!(other.read().is_err());
        }
        // User decision 2026-12-09: block contents are not hashed on load. A flipped byte
        // restores (with that byte); the stored keys and manifest SHA-256 are not checked. The
        // blocks end with grass input [3], wind [1] and runtime grass [2]; the grass input is
        // flipped (its stored digest is only handed to admission, which this test does not run;
        // the runtime grass digest is taken at restore and checked there in debug builds).
        let good = std::fs::read(&cache.file).unwrap();
        let mut damaged = good.clone();
        let at = damaged.len() - 3;
        damaged[at] ^= 1;
        std::fs::write(&cache.file, &damaged).unwrap();
        let (flipped, timing) = cache.read_timed(false, None).unwrap();
        assert_eq!(flipped.grass_input[..], [3 ^ 1], "restored as stored");
        assert_eq!((timing.hashed_bytes, timing.blocks), (0, 5), "no hash on load");
        // Structure is still checked: a damaged manifest, a short file, a wrong magic.
        let mut manifest = good.clone();
        manifest[8 + 4 + cache.key.len() + 4 + 32] = b'#';
        let mut short = good.clone();
        short.pop();
        let mut magic = good.clone();
        magic[7] ^= 1;
        for bad in [manifest, short, magic] {
            std::fs::write(&cache.file, bad).unwrap();
            assert!(cache.read().is_err());
        }
        cache.store(&data).unwrap();
        assert_eq!(std::fs::read(&cache.file).unwrap(), good, "the stored file format is unchanged");
        assert!(cache.read().is_ok());
        std::fs::remove_file(&cache.file).unwrap();
    }

    /// mesh: the stored mesh ids of a restored stage reach its span packets.
    #[test]
    fn stored_mesh_ids_reach_restored_packets() {
        use crate::generation::window_packets::packet::{MESH_IDS_REVISION, MeshIds};
        let dir = std::env::temp_dir().join(format!("d2rvs-stage-mesh-ids-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (copy, _, _, _) = crate::generation::window_packets::packet::borrow_test_packets();
        let ids = MeshIds { revision: MESH_IDS_REVISION, keys: vec![1, 2, 3, 4], draws: vec![[0, 1, 2], [0, 1, 3]] };
        let stats = |ids: MeshIds| PacketStats { draws: 2, receipts: vec![DrawReceipt { technique: "StandardMaterial", ..Default::default() }; 2], mesh_ids: ids, ..Default::default() };
        let data = StageData {
            key: [0, 0], bank: StreamPacket::Spans(copy.clone()), foliage: StreamPacket::Spans(copy),
            grass_input: vec![3].into(), runtime_grass: GrassRuntimePacket::from(Arc::<[u8]>::from([2])),
            source_wind: vec![1], bank_stats: stats(ids.clone()), foliage_stats: stats(MeshIds::default()), terrain_triangles: 10,
            timing: WindowTiming::default(),
        };
        let cache = StageCache { file: dir.join("act-1.bin"), key: Arc::from(&[6u8; 32][..]), ring: None, window: [0, 0], template: None };
        cache.store(&data).unwrap();
        for arena in [false, true] {
            let restored = cache.read_sharing(arena, None).unwrap();
            let (StreamPacket::Spans(bank), StreamPacket::Spans(foliage)) = (&restored.bank, &restored.foliage) else { panic!("span packets") };
            assert_eq!(bank.mesh_ids().map(|i| &**i), Some(&ids));
            assert!(foliage.mesh_ids().is_none(), "stats without ids restore a packet without ids");
            assert_eq!(restored.bank_stats.mesh_ids, ids);
        }
        std::fs::remove_file(&cache.file).unwrap();
        let _ = std::fs::remove_dir(dir);
    }

    /// mesh (user decision 2026-12-09): over the five Bestiary stages, the stored mesh ids name
    /// 504 vertex row buffers (36.988 MB), 806 index row buffers (24.396 MB) and 1002 constant banks
    /// (43.09 MB) of the model draws, as measured offline from the CASC content keys
    /// (`deps-scratch/tools/ckey_dedup.py`). The test reads every draw's bytes only to verify the
    /// keys: equal keys must name equal bytes (64-bit collisions are accepted at run time, never
    /// expected here). It prints the content-only dedup (500 / 795) next to the key counts.
    ///
    /// The client supplies the five scenes and GPU terrain rings. With installed
    /// D2R_GAME_FILES, prepared mode on, VeryHigh textures and LOD0, have the same
    /// build cook all five Bestiary acts into a new empty D2R_BESTIARY_STAGE_CACHE_DIR.
    /// Wait for all five writes to finish, then pass that directory to this test.
    /// Only the host can establish freshness. Check the producer, installation and
    /// act here before using the remaining scene-specific fields of each stored key.
    #[test]
    #[ignore = "needs installed D2R_GAME_FILES and a fresh five-act Bestiary GPU cook in D2R_BESTIARY_STAGE_CACHE_DIR"]
    fn bestiary_stage_mesh_ids_dedup() {
        use d2r_assets::{casc::CascSource, gamefiles, gamefiles_index};
        use std::collections::BTreeSet;
        let dir = std::env::var_os("D2R_BESTIARY_STAGE_CACHE_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .expect("set D2R_BESTIARY_STAGE_CACHE_DIR to the fresh five-act Bestiary GPU cook");
        assert!(!gamefiles::offline(), "the stage comparison requires installed storage");
        gamefiles::init_from_env().expect("open installed game files").expect("set D2R_GAME_FILES");
        let build = gamefiles_index::build_key(&CascSource::locate_game()).expect("installed D2R build key");
        // [vertex rows, index rows, constant banks]: key -> bytes.
        let mut tables: [HashMap<u64, Vec<u8>>; 3] = Default::default();
        let mut model_draws = 0usize;
        for act in 1..=5u8 {
            let file = dir.join(format!("act-{act}.bin"));
            let mut r = BufReader::new(File::open(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display())));
            assert_eq!(take::<8>(&mut r).unwrap(), *MAGIC, "{}", file.display());
            let key_len = u32::from_le_bytes(take(&mut r).unwrap()) as usize;
            assert!(key_len <= MAX_META, "act {act}: oversized key");
            let mut key = vec![0; key_len];
            r.read_exact(&mut key).unwrap();
            // StageCache::installed adds extra fields before the build for non-default detail.
            let mut fields = key.as_slice();
            for expected in [
                b"stage-key-generators1209".as_slice(),
                b"stage-digests1209",
                super::super::STAGE_PACKETS_REVISION.as_bytes(),
                b"draw-receipt-mesh1300",
                &build,
                &[act],
            ] {
                let len = u64::from_le_bytes(take(&mut fields).unwrap());
                assert_eq!(len, expected.len() as u64, "act {act}: stage key field length");
                fields = fields.strip_prefix(expected).unwrap_or_else(|| panic!("act {act}: wrong producer, build or act"));
            }
            let count = u32::from_le_bytes(take(&mut r).unwrap()) as usize;
            assert!(count <= MAX_META, "act {act}: oversized manifest");
            let digest = take::<32>(&mut r).unwrap();
            let mut body = vec![0; count];
            r.read_exact(&mut body).unwrap();
            assert_eq!(<[u8; 32]>::from(Sha256::digest(&body)), digest, "act {act}: manifest digest");
            let meta: Manifest = serde_json::from_slice(&body).unwrap();
            drop(r);
            let cache = StageCache { file: file.clone(), key: key.into(), ring: None, window: meta.window, template: None };
            let (data, _) = cache.read_timed(false, None).unwrap();
            for (packet, stats, bank_profile) in [(&data.bank, &data.bank_stats, true), (&data.foliage, &data.foliage_stats, false)] {
                model_draws += check_mesh_draws(act, packet, stats, bank_profile, &mut tables);
            }
        }
        let names = ["vertices", "indices", "banks"];
        let expected = [(504, 36.988), (806, 24.396), (1002, 43.09)];
        let mut got = Vec::new();
        for (t, table) in tables.iter().enumerate() {
            let bytes: usize = table.values().map(Vec::len).sum();
            let content: BTreeSet<&[u8]> = table.values().map(|v| &v[..]).collect();
            let content_bytes: usize = content.iter().map(|v| v.len()).sum();
            println!(
                "{}: ids {} / {:.3} MB, content {} / {:.3} MB",
                names[t],
                table.len(),
                bytes as f64 / 1e6,
                content.len(),
                content_bytes as f64 / 1e6
            );
            got.push((table.len(), bytes as f64 / 1e6));
        }
        println!("model draws {model_draws}");
        for (t, ((n, mb), (en, emb))) in got.iter().zip(expected).enumerate() {
            let places = if t == 2 { 0.005 } else { 0.0005 };
            assert!(*n == en && (mb - emb).abs() < places, "{}: {n} / {mb:.3} MB, expected {en} / {emb} MB", names[t]);
        }
    }

    fn check_mesh_draws(
        act: u8,
        packet: &StreamPacket,
        stats: &PacketStats,
        bank_profile: bool,
        tables: &mut [HashMap<u64, Vec<u8>>; 3],
    ) -> usize {
        use crate::renderer_prep::FOLIAGE20_BIT;
        let u32_at = |b: &[u8], p: usize| u32::from_le_bytes(b[p..p + 4].try_into().unwrap());
        let u64_at = |b: &[u8], p: usize| u64::from_le_bytes(b[p..p + 8].try_into().unwrap());
        let StreamPacket::Spans(p) = packet else { panic!("act {act}: span packet") };
        let ids = p.mesh_ids().unwrap_or_else(|| panic!("act {act}: no mesh ids (stage cache written before mesh?)"));
        let b: Vec<u8> = p.chunks().flatten().copied().collect();
        assert_eq!(&b[..8], b"BMMP2101");
        let draws = u32_at(&b, 24) as usize;
        assert_eq!(stats.draws as usize, draws, "act {act}");
        assert_eq!(ids.check(draws), Ok(()), "act {act}");
        assert_eq!(stats.mesh_ids, **ids);
        // The walk of `renderer_prep::packet_banks`: draw 0 is the terrain (28-byte rows),
        // model rows are 20 bytes in the bank packet and 24 (20 with FOLIAGE20_BIT) in the
        // foliage packet.
        let mut at = 28usize;
        let skip_textures = |at: &mut usize| {
            let n = u32_at(&b, *at);
            *at += 4;
            for _ in 0..n {
                let (kind, layers, mips) = (u32_at(&b, *at + 8), u32_at(&b, *at + 20), u32_at(&b, *at + 24));
                *at += 32;
                if kind == 0 {
                    continue;
                }
                for _ in 0..if kind == 3 { mips } else { layers * mips } {
                    *at += 8 + u64_at(&b, *at) as usize;
                }
            }
        };
        at += CB_BYTES + u32_at(&b, 16) as usize * 28 + u32_at(&b, 20) as usize * 4;
        skip_textures(&mut at);
        for d in 0..draws {
            let (word, ni) = (u32_at(&b, at), u32_at(&b, at + 4) as usize);
            let stride = if bank_profile || word & FOLIAGE20_BIT != 0 { 20 } else { 24 };
            let nv = (word & !FOLIAGE20_BIT) as usize;
            at += 8;
            let bank = at..at + CB_BYTES;
            let rows = bank.end..bank.end + nv * stride;
            let index = rows.end..rows.end + ni * 4;
            at = index.end;
            skip_textures(&mut at);
            let keys = ids.draw_keys(d).unwrap();
            for (t, range) in [rows, index, bank].into_iter().enumerate() {
                let bytes = &b[range];
                match tables[t].entry(keys[t]) {
                    std::collections::hash_map::Entry::Occupied(seen) => {
                        assert!(seen.get()[..] == *bytes, "act {act} draw {d}: key {:016x} names different bytes", keys[t])
                    }
                    std::collections::hash_map::Entry::Vacant(slot) => {
                        slot.insert(bytes.to_vec());
                    }
                }
            }
        }
        let points = u32_at(&b, at) as usize;
        assert_eq!(at + 4 + points * 48, b.len(), "act {act}: packet suffix");
        draws
    }

    /// Two model draws share their vertices but have different indices and constants.
    /// The copied and borrowed packets use different local ids for the same upload keys.
    #[test]
    fn authored_stage_mesh_ids_dedup() {
        use crate::generation::window_packets::packet::{MESH_IDS_REVISION, MeshIds, borrow_test_packets};
        let (copy, borrow, _, rows) = borrow_test_packets();
        let mut tables = Default::default();
        for (act, spans, keys, draws) in [
            (1, copy, vec![10, 20, 30, 40, 50], vec![[0, 1, 2], [0, 3, 4]]),
            (2, borrow, vec![50, 40, 30, 20, 10], vec![[4, 3, 2], [4, 1, 0]]),
        ] {
            let ids = MeshIds { revision: MESH_IDS_REVISION, keys, draws };
            let packet = StreamPacket::Spans(spans.with_mesh_ids(ids.shared()));
            let stats = PacketStats { draws: 2, mesh_ids: ids, ..Default::default() };
            assert_eq!(check_mesh_draws(act, &packet, &stats, true, &mut tables), 2);
            assert_eq!(tables.each_ref().map(HashMap::len), [1, 2, 2]);
            assert_eq!(tables[0][&10], rows[7..67]);
            assert_eq!(tables[1][&20], [0, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0]);
            assert_eq!(tables[1][&40], [1, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0]);
            assert_eq!(tables[2][&30].len(), CB_BYTES);
            assert_eq!(tables[2][&50].len(), CB_BYTES);
            assert_ne!(tables[2][&30], tables[2][&50]);
        }
    }

    #[test]
    #[should_panic(expected = "draw 1: key 0000000000000014 names different bytes")]
    fn authored_stage_mesh_ids_reject_index_alias() {
        use crate::generation::window_packets::packet::{MESH_IDS_REVISION, MeshIds, borrow_test_packets};
        let (copy, _, _, _) = borrow_test_packets();
        let ids = MeshIds {
            revision: MESH_IDS_REVISION,
            keys: vec![10, 20, 30, 50],
            draws: vec![[0, 1, 2], [0, 1, 3]],
        };
        let packet = StreamPacket::Spans(copy.with_mesh_ids(ids.shared()));
        let stats = PacketStats { draws: 2, mesh_ids: ids, ..Default::default() };
        check_mesh_draws(1, &packet, &stats, true, &mut Default::default());
    }

    const CB_BYTES: usize = crate::generation::window_packets::packet::CB_BYTES;
}
