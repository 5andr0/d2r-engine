//! 908 steps P/R: per-window bank + foliage BMMP2101 packets and grass .d12 data,
//! produced in memory for the generated-world streamer.
//!
//! Window key `[x, z]` in tiles (16x16 tiles = 160 HD units; negative x allowed;
//! ring phase `rem_euclid(18)`). Roles, byte-equal to the from_window_sources region-5
//! producers:
//! * bank `terrain/draw-X-Z/packet.bin` (BMMP2101, profile SourceBank),
//! * foliage `terrain/foliage/draw-X-Z/packet.bin` (BMMP2101, SourceFoliage),
//! * grass `terrain/grass-height-X-Z/{input.d12, runtime-grass.d12, source-wind.d12}`.
//!
//! Inputs: a [`WindowScene`] built from assembly documents (Rust
//! `generation::assembly` output or from_window_sources `assembly.json`), the window's
//! original terrain-cache compute outputs [`RingOutputs`] (u4..u7), ordered model
//! catalogs / raw vertices / original textures ([`SourceCatalog`]), the inherited
//! base packet globals ([`BasePacket`]) and the grass template ([`GrassTemplate`]).
//!
//! Camera: packets bake an AUTHORED fixed overview camera into the root
//! constants (identical for every window); see [`packet::CAMERA_DEPENDENT_CB`]
//! for the camera-dependent byte ranges. Per-draw constants also carry
//! `normal @ view` (block 0 rows 8..10). Window-dependent constants are only the
//! cache projection origin ([`packet::WINDOW_CB`]).
//!
//! Float64 arithmetic follows the retained NumPy/OpenBLAS host profile
//! (`window_packets/numerics.rs`); AUTHORED host rules are documented in each
//! submodule. UNRESOLVED: native room heights (room ground is the zero-height host
//! fixture), non-Standard/Foliage material families (excluded, not substituted),
//! and the meaning of the runtime-grass input path for an in-memory consumer.
pub mod asset_files;
pub mod grass;
pub mod instance_generation;
pub mod model_variation;
mod numerics;
pub mod packet;
pub mod cooked;
pub mod water_materials;
pub mod lava; // LavaMaterial sections (lava pass, CPU side)
pub mod glass; // GlassMaterial groups (glass pass, CPU side)
mod scene;
mod grunge_dump; // grassref hook: diagnostic grunge placement dump (G4)

pub use grass::{GrassTemplate, legacy_grass_input, set_grass_material, window_grass_on};
pub use packet::{BasePacket, Camera, Family, PacketStats, PartSkip, PartStatus, RingFormat, RingOutputs, part_census};
pub use scene::{source_cache_census, source_cache_idle_tick, source_cache_release_now, source_cache_use_epoch, CatalogFolder, Place, SourceCatalog, SourceCheck, WindowScene, WindowTerrain};
pub(super) use scene::model_singleflight_on;

use crate::generation::model_import::ModelRoots;
use super::stream_source::{GrassRuntimePacket, StreamPacket, content_label};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

/// Revision of the packet emission in this module and its children: scene, ring outputs and
/// inputs to bank, foliage and grass packets, plus imported model semantics.
/// [`cooked::StageCache`] keys on it instead of the client version, so caches survive client
/// updates but rebuild when emission changes. **Bump it in the same commit as any change to
/// emitted packet bytes.** `scripts/merge_guard.py hunks` warns when a pick edits the emission
/// files without touching this line.
/// v3 (mesh): the stage manifest stores the draws' mesh ids with the packet stats
/// ([`packet::MeshIds`]) and the stored blocks' XXH3-64 dedup keys (in place of BLAKE3).
pub const STAGE_PACKETS_REVISION: &str = "stage-packets-v3";

#[derive(Debug, Clone)]
pub struct WindowError(pub String);
impl std::fmt::Display for WindowError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for WindowError {}
impl From<std::io::Error> for WindowError {
    fn from(e: std::io::Error) -> Self {
        Self(e.to_string())
    }
}
impl From<serde_json::Error> for WindowError {
    fn from(e: serde_json::Error) -> Self {
        Self(e.to_string())
    }
}
pub type Result<T> = std::result::Result<T, WindowError>;
pub(crate) fn err<T>(s: impl Into<String>) -> Result<T> {
    Err(WindowError(s.into()))
}

/// Shared immutable inputs for every window (share through `Arc`).
#[derive(Clone)]
pub struct WindowInputs {
    pub catalog: Arc<SourceCatalog>,
    pub base: Arc<BasePacket>,
    pub grass: Arc<GrassTemplate>,
    pub camera: Camera,
}

impl WindowInputs {
    /// The from_window_sources region-5 source set (catalog order of scene.py).
    pub fn retained_region5(repo: &Path) -> Result<Self> {
        Self::load(repo, None)
    }

    /// The from_window_sources region-5 source set plus the ported model import stage:
    /// models outside the region-5 catalog folders are imported from the original
    /// files of [`ModelRoots::endless`] (from_window_sources extractions, then
    /// `.local/extracted`), which also serve their textures. Region-5 entries keep
    /// precedence, so region-5 windows are unchanged.
    pub fn endless(repo: &Path) -> Result<Self> {
        Self::load(repo, Some(ModelRoots::endless(repo)))
    }

    /// loadperf Report 72: reuses process-cached immutable `base` and `grass` across area warps
    /// while creating a fresh `SourceCatalog` so `srccache` idle release stays intact.
    pub(crate) fn endless_with_shared(repo: &Path, base: Arc<BasePacket>, grass: Arc<GrassTemplate>) -> Result<Self> {
        let import = ModelRoots::endless(repo);
        if d2r_assets::gamefiles::active().is_some() {
            return Ok(Self {
                catalog: Arc::new(SourceCatalog::import_only(repo, PRESET_ANCHOR, import)),
                base,
                grass,
                camera: Camera::source_fixture(),
            });
        }
        let w = repo.join("artifacts/blood-moor-map-worker");
        let catalog = SourceCatalog::load(
            repo,
            &CatalogFolder::retained_region5(repo),
            &repo.join("artifacts/developer-update43/bank45/shore27/anchor-proof.json"),
            vec![w.join("source"), repo.join("artifacts/blood-moor-endless151/pipeline17/region-5/source")],
        )?
        .with_model_import(import);
        Ok(Self {
            catalog: Arc::new(catalog),
            base,
            grass,
            camera: Camera::source_fixture(),
        })
    }

    fn load(repo: &Path, import: Option<ModelRoots>) -> Result<Self> {
        let w = repo.join("artifacts/blood-moor-map-worker");
        // arrow GameFiles: no pipeline folders; models, textures and the biome
        // definition come from the game storage.
        if let (Some(g), Some(roots)) = (d2r_assets::gamefiles::active(), import.clone()) {
            let biome = g.read("data/hd/env/biome/act1_outdoors.json").map_err(|e| WindowError(format!("act1_outdoors.json: {e}")))?;
            return Ok(Self {
                catalog: Arc::new(SourceCatalog::import_only(repo, PRESET_ANCHOR, roots)),
                base: Arc::new(base_packet(repo, true)?),
                grass: Arc::new(installed_grass(&biome)?),
                camera: Camera::source_fixture(),
            });
        }
        let mut catalog = SourceCatalog::load(
            repo,
            &CatalogFolder::retained_region5(repo),
            &repo.join("artifacts/developer-update43/bank45/shore27/anchor-proof.json"),
            vec![w.join("source"), repo.join("artifacts/blood-moor-endless151/pipeline17/region-5/source")],
        )?;
        if let Some(roots) = import {
            catalog = catalog.with_model_import(roots);
        }
        Ok(Self {
            catalog: Arc::new(catalog),
            base: Arc::new(base_packet(repo, false)?),
            grass: Arc::new(GrassTemplate::load(
                &repo.join(".local/extracted/data/hd/env/biome/act1_outdoors.json"),
                &grass_material().unwrap_or_else(|| repo.join("assets/local/act1-mausoleum02-grass-material")),
            )?),
            camera: Camera::source_fixture(),
        })
    }
}

/// AUTHORED preset anchor `anchor[:3]` of `bank45/shore27/anchor-proof.json`
/// ([-sqrt 2, 0, -sqrt 2] in f32 precision), used when the game storage is the source.
pub const PRESET_ANCHOR: [f64; 3] = [-1.4142135381698608, 0.0, -1.4142135381698608];

/// Captured residue (not yet derived from the game files).
/// `D2R_RESIDUE` = folder holding the repo-relative
/// copies (the package folder); else the repository.
pub fn residue(repo: &Path, rel: &str) -> PathBuf {
    match std::env::var_os("D2R_RESIDUE") {
        Some(r) if !r.is_empty() => PathBuf::from(r).join(rel),
        _ => repo.join(rel),
    }
}

/// P3 bank_template: the base packet (Bank45 root-constant template + globals t34/t37). Computed
/// first: the prepared entry `bank-base` (first start, from the installed game), else the
/// game storage directly when GameFiles is active. The captured
/// `synchronous-water/pond19/base-packet.bin` is the labelled LEGACY fallback (no game files,
/// `D2R_PREPARED=off` without GameFiles); `residue` on the GameFiles route as before.
fn base_packet(repo: &Path, gamefiles_route: bool) -> Result<BasePacket> {
    if let Some(r) = crate::bank_template::installed() {
        let b = r.map_err(|e| WindowError(e.0))?;
        return BasePacket::from_parts(b.cb, b.globals, b.count);
    }
    if let Some(g) = d2r_assets::gamefiles::active() {
        let mut read = |rel: &str| g.read(rel).map_err(|e| crate::bank_template::Error(e.0));
        let b = crate::bank_template::base_packet(&mut read, crate::bank_template::ACT1_OUTDOORS_BIOME, crate::bank_template::ACT1_OUTDOORS_DAY).map_err(|e| WindowError(e.0))?;
        return BasePacket::from_parts(b.cb, b.globals, b.count);
    }
    let rel = "artifacts/synchronous-water/pond19/base-packet.bin";
    eprintln!("window_packets: LEGACY captured base packet {rel} (no prepared bank-base entry, no game storage)");
    BasePacket::load(&if gamefiles_route { residue(repo, rel) } else { repo.join(rel) })
}

/// The grass material folder (`runtime-grass.d12`, `source-wind.d12`) prepared at first start from
/// the installed game files, when the start pass installed it.
pub fn grass_material() -> Option<PathBuf> {
    d2r_assets::prepared::get("prep-runtime-grass").map(|e| e.dir.clone())
}

/// The Act I outdoors grass template on the game storage route: the prepared material folder when the start pass
/// installed one, else the same parts built in memory from the installed game files (also what a test without the
/// start pass gets).
fn installed_grass(biome: &[u8]) -> Result<GrassTemplate> {
    if let Some(dir) = grass_material() {
        return GrassTemplate::load_biome_bytes(biome, &dir);
    }
    GrassTemplate::load_direct_biome("act1_outdoors", biome)
        .unwrap_or_else(|| err(format!("grass template: no prepared prep-runtime-grass entry and {}=0", grass::GRASS_DIRECT_ENV)))
}

/// `X-Z` window key text.
pub fn key_text(key: [i32; 2]) -> String {
    format!("{}-{}", key[0], key[1])
}

/// from_window_sources host path string embedded in `runtime-grass.d12`.
pub fn retained_grass_input_path(repo_windows_path: &str, key: [i32; 2]) -> String {
    format!(
        "{repo_windows_path}\\artifacts\\blood-moor-endless\\pipeline17\\region-5\\terrain\\grass-height-{}\\input.d12",
        key_text(key)
    )
}

#[derive(Clone, Debug, Default)]
pub struct WindowTiming {
    pub terrain: Duration,
    pub bank: Duration,
    pub foliage: Duration,
    pub grass: Duration,
}

/// All role bytes of one window, in memory.
#[derive(Clone)]
pub struct WindowData<R = Vec<u8>, P = Arc<[u8]>> {
    pub key: [i32; 2],
    /// Contiguous for file exports, split into thin bytes and source levels for streaming.
    pub bank: P,
    pub foliage: P,
    pub grass_input: std::sync::Arc<[u8]>,
    pub runtime_grass: R,
    pub source_wind: Vec<u8>,
    pub bank_stats: PacketStats,
    pub foliage_stats: PacketStats,
    pub terrain_triangles: usize,
    pub timing: WindowTiming,
}

impl WindowData {
    pub fn bytes(&self) -> usize {
        self.bank.len() + self.foliage.len() + self.grass_input.len() + self.runtime_grass.len() + self.source_wind.len()
    }
    /// Streamer roles in from_window_sources stream-manifest order.
    pub fn roles(&self) -> [(&'static str, &[u8]); 5] {
        [
            ("bank", &self.bank[..]),
            ("foliage", &self.foliage[..]),
            ("runtime-grass", &self.runtime_grass),
            ("grass-input", &self.grass_input),
            ("source-wind", &self.source_wind),
        ]
    }
}

/// Produce every role of window `key`. Deterministic and thread-safe.
pub fn prepare_window(
    inputs: &WindowInputs,
    scene: &WindowScene,
    key: [i32; 2],
    ring: &RingOutputs,
    grass_input_path: &str,
) -> Result<WindowData> {
    prepare_window_with_runtime(inputs, scene, key, ring, |grass, terrain, _| Ok(grass.runtime(&terrain, grass_input_path)))
}

/// Prepare a scene window for in-memory admission by `GeneratedWorld`.
pub fn prepare_generated_window(
    inputs: &WindowInputs,
    scene: &WindowScene,
    key: [i32; 2],
    ring: &RingOutputs,
) -> Result<WindowData<GrassRuntimePacket>> {
    prepare_generated::<Arc<[u8]>>(inputs, scene, key, ring)
}

/// Produce the bank and foliage packets directly as shared resource spans for
/// `GeneratedWorld::add_stream_window`. Resident terrain-ring identities travel with each packet.
pub fn prepare_generated_stream_window(
    inputs: &WindowInputs,
    scene: &WindowScene,
    key: [i32; 2],
    ring: &RingOutputs,
) -> Result<WindowData<GrassRuntimePacket, StreamPacket>> {
    prepare_generated::<StreamPacket>(inputs, scene, key, ring)
}

fn prepare_generated<P: BuildPacket + Send>(
    inputs: &WindowInputs,
    scene: &WindowScene,
    key: [i32; 2],
    ring: &RingOutputs,
) -> Result<WindowData<GrassRuntimePacket, P>> {
    prepare_window_with_runtime(inputs, scene, key, ring, |grass, terrain, input| {
        let label = content_label(&Sha256::digest(input).into());
        grass.segmented_runtime(&terrain, &label)
    })
}

pub(super) trait BuildPacket: Sized {
    fn build(family: Family, inputs: &WindowInputs, scene: &WindowScene, ring: &RingOutputs,
        key: [i32; 2], terrain: &WindowTerrain) -> Result<(Self, PacketStats)>;
    fn header(&self) -> &[u8];
    fn note_resident(&self, _ids: [[u8; 32]; 2]) {}
}

impl BuildPacket for Arc<[u8]> {
    fn build(family: Family, inputs: &WindowInputs, scene: &WindowScene, ring: &RingOutputs,
        key: [i32; 2], terrain: &WindowTerrain) -> Result<(Self, PacketStats)> {
        packet::build_shared(family, scene, &inputs.camera, &inputs.base, ring, key, terrain)
    }
    fn header(&self) -> &[u8] { self }
    fn note_resident(&self, ids: [[u8; 32]; 2]) { super::stream_source::note_resident_ring(self, ids); }
}

impl BuildPacket for super::stream_source::StreamPacket {
    fn build(family: Family, inputs: &WindowInputs, scene: &WindowScene, ring: &RingOutputs,
        key: [i32; 2], terrain: &WindowTerrain) -> Result<(Self, PacketStats)> {
        let (packet, stats) = packet::build_spans(family, scene, &inputs.camera, &inputs.base, ring, key, terrain)?;
        Ok((Self::Spans(packet), stats))
    }
    fn header(&self) -> &[u8] {
        match self { Self::Original(bytes) => bytes, Self::Spans(packet) => packet.thin().header() }
    }
}

/// loadperf build 12: the bank packet, the foliage packet and the grass input of a window are built side by side
/// (each reads the scene, the terrain and the compute result and writes its own output); before, one after the other
/// on the window's thread. `D2R_WINDOW_PARTS_BESIDE=0`: one after the other.
fn window_parts_beside() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !std::env::var("D2R_WINDOW_PARTS_BESIDE").is_ok_and(|v| v.trim() == "0"))
}

pub(super) fn prepare_window_with_runtime<R, P: BuildPacket + Send>(
    inputs: &WindowInputs,
    scene: &WindowScene,
    key: [i32; 2],
    ring: &RingOutputs,
    runtime: impl FnOnce(&GrassTemplate, WindowTerrain, &[u8]) -> Result<R>,
) -> Result<WindowData<R, P>> {
    let mut timing = WindowTiming::default();
    let t = Instant::now();
    let terrain = if super::window_producer::hood_lazy_terrain() {
        scene.try_terrain(key)?
    } else {
        scene.terrain(key)
    };
    timing.terrain = t.elapsed();
    let build = |family: Family| {
        let t = Instant::now();
        let r = P::build(family, inputs, scene, ring, key, &terrain);
        (r, t.elapsed())
    };
    let grass_in = || {
        let t = Instant::now();
        let r = inputs.grass.input(key, &terrain, ring);
        (r, t.elapsed())
    };
    let (bank_part, foliage_part, grass_part) = if window_parts_beside() {
        std::thread::scope(|s| {
            let f = s.spawn(|| build(Family::Foliage));
            let g = s.spawn(grass_in);
            let b = build(Family::Bank);
            let f = f.join().unwrap_or_else(|p| std::panic::resume_unwind(p));
            let g = g.join().unwrap_or_else(|p| std::panic::resume_unwind(p));
            (b, f, g)
        })
    } else {
        let b = build(Family::Bank);
        let f = build(Family::Foliage);
        (b, f, grass_in())
    };
    let (bank, bank_stats) = bank_part.0?;
    timing.bank = bank_part.1;
    let (foliage, foliage_stats) = foliage_part.0?;
    timing.foliage = foliage_part.1;
    let (grass_input, grass_input_time) = (grass_part.0?, grass_part.1);
    let t = Instant::now();
    let terrain_triangles = terrain.indices.len() / 3;
    let runtime_grass = runtime(&inputs.grass, terrain, &grass_input)?;
    timing.grass = grass_input_time + t.elapsed();
    Ok(WindowData {
        key,
        bank,
        foliage,
        grass_input,
        runtime_grass,
        source_wind: inputs.grass.wind().to_vec(),
        bank_stats,
        foliage_stats,
        terrain_triangles,
        timing,
    })
}

/// from_window_sources region-5 window files for tests: `ring-X-Z/gpu`.
pub fn retained_ring_dir(repo: &Path, key: [i32; 2]) -> PathBuf {
    repo.join(format!(
        "artifacts/blood-moor-endless151/pipeline17/region-5/terrain/ring-{:02}-{:02}/gpu",
        key[0], key[1]
    ))
}
