//! 908 step S: terrain stamp records per streamed window.
//!
//! Reimplements the original terrain stamp selection.
//! Produces the from_window_sources `terrain/stamps-X-Z.bin` tile records (18x18 cache tiles,
//! 240 bytes each, at most two stamps per tile) from assembly entities carrying a
//! `TerrainStampDefinitionComponent`.
//!
//! * [`StampSet::from_assemblies`]: stamp list from one or more piece assemblies
//!   (Rust upstream [`super::assembly::assemble`] output, region coordinates).
//! * [`StampSet::window_records`]: the 77,760-byte record block for a window key.
//!
//! AUTHORED host adapter rules (from_window_sources `prepare_stamp_windows.py`, retained unchanged):
//! entity dedup key, the preset anchor translation added to `preset` placements,
//! `originTile*10` offset, encounter order = all `preset` entities of the given pieces
//! (piece order) then all other (`cluster`) entities (piece order), texture handles
//! `3r, 3r+1, 3r+2` from the rank `r` in that order.
//!
//! Per-tile biome: [`StampSet::window_records_biomes`] takes each tile's biome key from the
//! floor records (the room's biome, [`super::floors::PieceFloors::tile_biomes`]); a stamp is
//! written only on tiles of its own `biomeName`. [`StampSet::window_records`] keeps the
//! from_window_sources fixture (every tile `act1_outdoors`).
//!
//! UNRESOLVED (from_window_sources fixtures): live ECS encounter order (it
//! decides handles and which two stamps a tile keeps), `perTileBiomeOverrides` of a preset
//! (the preset's `biomeFilename` is used for every tile, reported by the floors), stamps with
//! an empty `biomeName` (they match no tile),
//! elevated-terrain camera height correction (null camera), composition order of
//! multi-link transform chains (region-5 has single links only).

mod kernel;

use super::assembled::{AssembledPiece, ChainRef, Entity};
use kernel::{Mat, Rect};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Cache tiles per window record edge (16 streamed tiles plus the ring).
pub const GRID: usize = 18;
/// Bytes per tile record: count, padding, two entries.
pub const TILE_RECORD_BYTES: usize = 240;
/// Bytes per stamp entry.
pub const ENTRY_BYTES: usize = 112;
/// Stamps kept per tile.
pub const MAX_PER_TILE: u32 = 2;
/// Bytes per window record block (`324 * 240`).
pub const WINDOW_BYTES: usize = GRID * GRID * TILE_RECORD_BYTES;
/// Biome every tile carries in the from_window_sources fixture.
pub const FIXTURE_BIOME: &str = "act1_outdoors";
/// Origin tile used by from_window_sources assembly and window keys.
pub const ORIGIN_TILE: [i64; 2] = [1024, 1024];

#[derive(Debug, Clone)]
pub struct StampError(pub String);
impl std::fmt::Display for StampError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for StampError {}
pub type Result<T> = std::result::Result<T, StampError>;
fn err<T>(m: impl Into<String>) -> Result<T> {
    Err(StampError(m.into()))
}

/// One source stamp, prepared once (immutable; share the set through `Arc`).
#[derive(Clone, Debug)]
pub struct Stamp {
    pub entity: String,
    pub placement: Value,
    pub mask: String,
    pub biome: String,
    pub handles: [u32; 3],
    pub layers: [u32; 3],
    pub stomp: [f32; 3],
    pub snap: u32,
    /// World matrix (row-major, row-vector convention).
    pub world: [f32; 16],
    flat: Mat,
    rect: Rect,
    inverse: [f32; 16],
    /// Absolute cache tile of the flattened translation and the tile search radius.
    centre_tile: [i64; 2],
    radius: i64,
    /// Conservative XZ bounds of the rectangle corners.
    bounds: [f32; 4],
}

impl Stamp {
    /// Appends this stamp as the next entry of tile record `rec` (handles, layers, stomp bits
    /// at +0, inverse matrix at +48) and raises the count in `rec[0..4]`.
    fn write_entry(&self, rec: &mut [u8]) {
        let n = u32::from_le_bytes(rec[0..4].try_into().unwrap());
        let e = 16 + n as usize * ENTRY_BYTES;
        let words = self.handles.iter().chain(&self.layers).copied().chain(self.stomp.iter().map(|v| v.to_bits()));
        for (j, w) in words.enumerate() {
            rec[e + 4 * j..e + 4 * j + 4].copy_from_slice(&w.to_le_bytes());
        }
        for (j, v) in self.inverse.iter().enumerate() {
            rec[e + 48 + 4 * j..e + 52 + 4 * j].copy_from_slice(&v.to_le_bytes());
        }
        rec[0..4].copy_from_slice(&(n + 1).to_le_bytes());
    }

    fn prepare(entity: String, placement: Value, c: &Value, world: Mat, rank: u32) -> Result<Self> {
        let u = |k: &str| c[k].as_u64().map(|v| v as u32).ok_or_else(|| StampError(format!("{entity}: {k}")));
        let f = |k: &str| c[k].as_f64().map(|v| v as f32).ok_or_else(|| StampError(format!("{entity}: {k}")));
        let layers = [u("layerIndexR")?, u("layerIndexG")?, u("layerIndexB")?];
        let stomp = [f("stomp")?, f("stompG")?, f("stompB")?];
        let snap = u("snapOptions")?;
        // Null renderer camera: the height correction adds a +0 vector to the translation.
        let mut w = world;
        for v in &mut w[3] {
            *v += 0.0;
        }
        let flat = kernel::flatten_snap(&w, snap);
        let rect = Rect::of(&flat);
        let h = rect.half();
        let radius = (kernel::hsum4([h[0] * h[0], h[1] * h[1], h[2] * h[2], h[3] * h[3]]).sqrt() / 10.0).ceil() as i64;
        let centre_tile = [(flat[3][0] / 10.0).floor() as i64, (flat[3][2] / 10.0).floor() as i64];
        let mut bounds = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
        for p in &rect.corners {
            bounds = [bounds[0].min(p[0]), bounds[1].min(p[1]), bounds[2].max(p[0]), bounds[3].max(p[1])];
        }
        let base = rank.checked_mul(3).ok_or_else(|| StampError("stamp rank overflow".into()))?;
        Ok(Stamp {
            mask: c["mask"].as_str().unwrap_or_default().to_string(),
            biome: c["biomeName"].as_str().unwrap_or_default().to_string(),
            handles: [base, base + 1, base + 2],
            layers,
            stomp,
            snap,
            world: flatten(&world),
            inverse: flatten(&kernel::inverse(&flat)),
            flat,
            rect,
            centre_tile,
            radius,
            bounds,
            entity,
            placement,
        })
    }
    /// Flattened (snapped) stamp transform.
    pub fn flat(&self) -> [f32; 16] {
        flatten(&self.flat)
    }
}

fn flatten(m: &Mat) -> [f32; 16] {
    let mut o = [0.0; 16];
    for (i, row) in m.iter().enumerate() {
        o[i * 4..i * 4 + 4].copy_from_slice(row);
    }
    o
}

/// Matrix of one `TransformDefinitionComponent` (JSON doubles rounded to binary32).
pub fn transform_matrix(t: &Value) -> Result<Mat> {
    if t["inheritOnlyPosition"].as_bool().unwrap_or(false) {
        return err("inheritOnlyPosition transform links are unsupported (pipeline17 asserts)");
    }
    own_matrix(t)
}

/// A link's own matrix, whatever its `inheritOnlyPosition` flag.
fn own_matrix(t: &Value) -> Result<Mat> {
    let g = |k: &str, c: &str| -> Result<f32> {
        t[k][c].as_f64().map(|v| v as f32).ok_or_else(|| StampError(format!("transform {k}.{c}")))
    };
    Ok(kernel::trs(
        [g("position", "x")?, g("position", "y")?, g("position", "z")?],
        [g("orientation", "x")?, g("orientation", "y")?, g("orientation", "z")?, g("orientation", "w")?],
        [g("scale", "x")?, g("scale", "y")?, g("scale", "z")?],
    ))
}

/// Stamp world matrix of an assembly entity (AUTHORED host composition).
pub fn entity_world(e: &Value, origin_tile: [i64; 2], anchor: [f32; 3]) -> Result<Mat> {
    let chain = e["transformChain"].as_array().ok_or_else(|| StampError("transformChain".into()))?;
    let ow = e["offsetWorld"].as_array().ok_or_else(|| StampError("offsetWorld".into()))?;
    let mut off = [0.0f64; 3];
    for k in 0..3 {
        off[k] = ow.get(k).and_then(Value::as_f64).ok_or_else(|| StampError("offsetWorld".into()))?;
    }
    chain_world(chain.iter(), off, e["placement"]["kind"].as_str() == Some("preset"), origin_tile, anchor)
}

/// [`entity_world`] of a typed entity.
pub fn piece_entity_world(e: &Entity, origin_tile: [i64; 2], anchor: [f32; 3]) -> Result<Mat> {
    let off = e.offset.f64s().ok_or_else(|| StampError("offsetWorld".into()))?;
    chain_world(e.row.chain.iter().map(|l| &**l), off, e.placement.is_preset(), origin_tile, anchor)
}

/// Cached `D2R_INHERIT_POSITION` lookup (avoids per-entity `GetEnvironmentVariableW` in `StampSet::from_pieces`).
fn inherit_position_on() -> bool {
    #[cfg(test)]
    {
        std::env::var("D2R_INHERIT_POSITION").map_or(true, |v| v.trim() != "0")
    }
    #[cfg(not(test))]
    {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| std::env::var("D2R_INHERIT_POSITION").map_or(true, |v| v.trim() != "0"))
    }
}

fn chain_world<'v>(
    chain: impl DoubleEndedIterator<Item = &'v Value>,
    offset: [f64; 3],
    preset: bool,
    origin_tile: [i64; 2],
    anchor: [f32; 3],
) -> Result<Mat> {
    // An inheritOnlyPosition link is
    // composed when the links outside it have an identity 3x3 part (full and position-only inheritance agree);
    // otherwise refused as before. D2R_INHERIT_POSITION=0: always refused.
    let links: Vec<&Value> = chain.collect();
    let on = inherit_position_on();
    let mut w = kernel::IDENTITY;
    for (i, link) in links.iter().enumerate().rev() {
        let t = &link["transform"];
        if on && t["inheritOnlyPosition"].as_bool().unwrap_or(false) {
            let mut outer = kernel::IDENTITY;
            for l in links[..i].iter().rev() {
                outer = kernel::matmul(&outer, &own_matrix(&l["transform"])?);
            }
            if !(0..3).all(|r| (0..3).all(|c| outer[r][c] == if r == c { 1.0 } else { 0.0 })) {
                return err("inheritOnlyPosition link under a rotating or scaling parent (semantics unresolved)");
            }
            w = kernel::matmul(&w, &own_matrix(t)?);
        } else {
            w = kernel::matmul(&w, &transform_matrix(t)?);
        }
    }
    let base = [(origin_tile[0] * 10) as f32, 0.0, (origin_tile[1] * 10) as f32];
    let mut off = [0.0f32; 3];
    for k in 0..3 {
        off[k] = offset[k] as f32 + base[k];
    }
    if preset {
        for k in 0..3 {
            off[k] += anchor[k];
        }
    }
    for k in 0..3 {
        w[3][k] += off[k];
    }
    Ok(w)
}

/// AUTHORED preset anchor from `bank45/shore27/anchor-proof.json` (`anchor[:3]`).
pub fn anchor_from_proof_json(bytes: &[u8]) -> Result<[f32; 3]> {
    let v: Value = serde_json::from_slice(bytes).map_err(|e| StampError(e.to_string()))?;
    let a = v["anchor"].as_array().ok_or_else(|| StampError("anchor".into()))?;
    let g = |k: usize| a.get(k).and_then(Value::as_f64).map(|x| x as f32).ok_or_else(|| StampError("anchor".into()));
    Ok([g(0)?, g(1)?, g(2)?])
}

fn stamp_component(components: &[Value]) -> Option<&Value> {
    let c = components.iter().find(|c| c["type"] == "TerrainStampDefinitionComponent")?;
    let unused = ["layerIndexR", "layerIndexG", "layerIndexB"].iter().all(|k| c[*k].as_u64() == Some(0xffff_ffff));
    (!unused).then_some(c)
}

/// Prepared stamps of a piece neighbourhood in encounter order.
#[derive(Clone, Debug, Default)]
pub struct StampSet {
    pub stamps: Vec<Stamp>,
    /// Region origin tile the window keys are relative to.
    pub origin_tile: [i64; 2],
}

impl StampSet {
    /// Stamps of JSON assembly manifests: [`Self::from_pieces`] of their consumer views.
    pub fn from_assemblies(
        assemblies: &[&Value],
        origin_tile: [i64; 2],
        anchor: [f32; 3],
        handle_rank_base: u32,
    ) -> Result<Self> {
        let pieces = assemblies
            .iter()
            .map(|a| {
                a["entities"].as_array().ok_or_else(|| StampError("assembly entities".into()))?;
                AssembledPiece::from_json(a).map_err(StampError)
            })
            .collect::<Result<Vec<_>>>()?;
        Self::from_pieces(&pieces.iter().collect::<Vec<_>>(), origin_tile, anchor, handle_rank_base)
    }

    /// loadperf Report 79: `D2R_STAMPS_FAST=0` disables pointer-cached component lookup and
    /// single-pass preset/non-preset partitioning in `StampSet::from_pieces`.
    fn stamps_fast_for(v: Option<&str>) -> bool {
        v.map(str::trim) != Some("0")
    }
    fn stamps_fast_on() -> bool {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| Self::stamps_fast_for(std::env::var("D2R_STAMPS_FAST").ok().as_deref()))
    }

    /// loadperf Report 85: `D2R_STAMPS_FAST_DEDUP=0` disables precomputed `ROW_HAS_STAMP`
    /// branch skip, `(placement_ptr, row_ptr)` pre-dedup, and reusable serialization buffer in
    /// `StampSet::from_pieces`.
    pub const STAMPS_FAST_DEDUP_ENV: &'static str = "D2R_STAMPS_FAST_DEDUP";
    fn stamps_fast_dedup_for(v: Option<&str>) -> bool {
        v.map(str::trim) != Some("0")
    }
    fn stamps_fast_dedup_on() -> bool {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| Self::stamps_fast_dedup_for(std::env::var(Self::STAMPS_FAST_DEDUP_ENV).ok().as_deref()))
    }

    /// Stamps of `assemblies` (typed piece assemblies in region coordinates, given in
    /// piece order). `handle_rank_base` offsets the handle rank (0 reproduces from_window_sources
    /// when the pieces are region-5 pieces 0..4).
    pub fn from_pieces(
        assemblies: &[&AssembledPiece],
        origin_tile: [i64; 2],
        anchor: [f32; 3],
        handle_rank_base: u32,
    ) -> Result<Self> {
        Self::from_pieces_with_modes(
            assemblies,
            origin_tile,
            anchor,
            handle_rank_base,
            Self::stamps_fast_on(),
            Self::stamps_fast_dedup_on(),
        )
    }

    #[cfg(test)]
    fn from_pieces_with(
        assemblies: &[&AssembledPiece],
        origin_tile: [i64; 2],
        anchor: [f32; 3],
        handle_rank_base: u32,
        fast: bool,
    ) -> Result<Self> {
        Self::from_pieces_with_modes(assemblies, origin_tile, anchor, handle_rank_base, fast, fast)
    }

    fn from_pieces_with_modes(
        assemblies: &[&AssembledPiece],
        origin_tile: [i64; 2],
        anchor: [f32; 3],
        handle_rank_base: u32,
        fast: bool,
        fast_dedup: bool,
    ) -> Result<Self> {
        let mut seen = HashSet::new();
        let mut stamps = Vec::new();
        if fast && fast_dedup {
            let mut row_stamp: super::assembled::PtrHashMap<usize, Option<&Value>> = Default::default();
            let mut preset_hits: Vec<(&super::assembled::Entity, &Value)> = Vec::new();
            let mut other_hits: Vec<(&super::assembled::Entity, &Value)> = Vec::new();
            for a in assemblies {
                for e in &a.entities {
                    if e.row.flags & super::assembled::ROW_HAS_STAMP == 0 {
                        continue;
                    }
                    let comp = *row_stamp
                        .entry(Arc::as_ptr(&e.row) as usize)
                        .or_insert_with(|| stamp_component(&e.row.components));
                    if let Some(c) = comp {
                        if e.placement.is_preset() {
                            preset_hits.push((e, c));
                        } else {
                            other_hits.push((e, c));
                        }
                    }
                }
            }
            let mut seen_ptrs: super::assembled::PtrHashSet<(usize, usize)> = Default::default();
            let mut seen_bytes: HashSet<Vec<u8>> = HashSet::with_capacity(preset_hits.len() + other_hits.len());
            let mut key_buf: Vec<u8> = Vec::with_capacity(512);
            for (e, c) in preset_hits.into_iter().chain(other_hits) {
                let pk = (Arc::as_ptr(&e.placement) as usize, Arc::as_ptr(&e.row) as usize);
                if !seen_ptrs.insert(pk) {
                    continue;
                }
                key_buf.clear();
                serde_json::to_writer(&mut key_buf, &(&e.placement.value, ChainRef(&e.row.chain), c)).unwrap();
                if seen_bytes.contains(key_buf.as_slice()) {
                    continue;
                }
                seen_bytes.insert(key_buf.clone());
                let rank = handle_rank_base
                    .checked_add(stamps.len() as u32)
                    .ok_or_else(|| StampError("stamp rank overflow".into()))?;
                let world = piece_entity_world(e, origin_tile, anchor)?;
                let name = e.row.entity.as_str().unwrap_or_default().to_string();
                stamps.push(Stamp::prepare(name, e.placement.value.clone(), c, world, rank)?);
            }
            return Ok(StampSet { stamps, origin_tile });
        }
        if fast {
            let mut row_stamp: HashMap<usize, Option<&Value>> = HashMap::new();
            let mut preset_hits: Vec<(&super::assembled::Entity, &Value)> = Vec::new();
            let mut other_hits: Vec<(&super::assembled::Entity, &Value)> = Vec::new();
            for a in assemblies {
                for e in &a.entities {
                    let comp = *row_stamp
                        .entry(Arc::as_ptr(&e.row) as usize)
                        .or_insert_with(|| stamp_component(&e.row.components));
                    if let Some(c) = comp {
                        if e.placement.is_preset() {
                            preset_hits.push((e, c));
                        } else {
                            other_hits.push((e, c));
                        }
                    }
                }
            }
            for (e, c) in preset_hits.into_iter().chain(other_hits) {
                let key = serde_json::to_string(&(&e.placement.value, ChainRef(&e.row.chain), c)).unwrap();
                if !seen.insert(key) {
                    continue;
                }
                let rank = handle_rank_base
                    .checked_add(stamps.len() as u32)
                    .ok_or_else(|| StampError("stamp rank overflow".into()))?;
                let world = piece_entity_world(e, origin_tile, anchor)?;
                let name = e.row.entity.as_str().unwrap_or_default().to_string();
                stamps.push(Stamp::prepare(name, e.placement.value.clone(), c, world, rank)?);
            }
            return Ok(StampSet { stamps, origin_tile });
        }
        // Encounter order: `preset` entities of every piece, then every other kind.
        for presets in [true, false] {
            for a in assemblies {
                for e in a.entities.iter().filter(|e| e.placement.is_preset() == presets) {
                    let Some(c) = stamp_component(&e.row.components) else { continue };
                    // Dedup key (AUTHORED, from_window_sources): JSON of (placement, transformChain, component).
                    let key = serde_json::to_string(&(&e.placement.value, ChainRef(&e.row.chain), c)).unwrap();
                    if !seen.insert(key) {
                        continue;
                    }
                    let rank = handle_rank_base
                        .checked_add(stamps.len() as u32)
                        .ok_or_else(|| StampError("stamp rank overflow".into()))?;
                    let world = piece_entity_world(e, origin_tile, anchor)?;
                    let name = e.row.entity.as_str().unwrap_or_default().to_string();
                    stamps.push(Stamp::prepare(name, e.placement.value.clone(), c, world, rank)?);
                }
            }
        }
        Ok(StampSet { stamps, origin_tile })
    }

    /// Absolute origin tile of window key `X-Z` (tiles, relative to the region origin).
    pub fn absolute_origin(&self, key: [i64; 2]) -> [i32; 2] {
        [(self.origin_tile[0] + key[0]) as i32, (self.origin_tile[1] + key[1]) as i32]
    }

    /// Record block for window key `X-Z` with every tile in the fixture biome.
    pub fn window_records(&self, key: [i64; 2]) -> Vec<u8> {
        self.window_records_with(key, |_| Some(FIXTURE_BIOME))
    }

    /// Record block for window key `X-Z` with each tile's own biome: `biomes` maps a region
    /// tile (window-key coordinates, record tile `k` = key + (k % 18, k / 18)) to its biome
    /// key. A tile absent from `biomes` takes no stamps.
    pub fn window_records_biomes(&self, key: [i64; 2], biomes: &HashMap<[i64; 2], Arc<str>>) -> Vec<u8> {
        self.window_records_with(key, |k| {
            biomes.get(&[key[0] + (k % GRID) as i64, key[1] + (k / GRID) as i64]).map(|b| &**b)
        })
    }

    /// loadperf Report 74: zero-allocation early-exit predicate equivalent to
    /// `!used_ranks(&self.window_records_biomes(key, biomes)).is_empty()`, avoiding 77,760-byte
    /// block allocations and full rasterisation during `OpeningPlan::coverage` window sweeps.
    pub fn has_any_stamp_biomes(&self, key: [i64; 2], biomes: &HashMap<[i64; 2], Arc<str>>) -> bool {
        let o = self.absolute_origin(key);
        let query = Rect::query(o);
        let (qx0, qz0) = (o[0] as f32 * 10.0, o[1] as f32 * 10.0);
        let last = GRID as i64 - 1;
        let tile_query = super::stamp_order::tile_query();
        for s in super::stamp_order::order(&self.stamps) {
            if s.bounds[2] < qx0 - 1.0
                || s.bounds[0] > qx0 + 181.0
                || s.bounds[3] < qz0 - 1.0
                || s.bounds[1] > qz0 + 181.0
            {
                continue;
            }
            if !tile_query && !kernel::overlap(&query, &s.rect) {
                continue;
            }
            let cx = s.centre_tile[0] - o[0] as i64;
            let cz = s.centre_tile[1] - o[1] as i64;
            let (x0, x1) = ((cx - s.radius).max(0), (cx + s.radius).min(last));
            let (z0, z1) = ((cz - s.radius).max(0), (cz + s.radius).min(last));
            for z in z0..=z1 {
                for x in x0..=x1 {
                    if biomes.get(&[key[0] + x, key[1] + z]).map(|b| &**b) != Some(s.biome.as_str()) {
                        continue;
                    }
                    let tile = Rect::of(&kernel::tile_matrix(o[0] + x as i32, o[1] + z as i32));
                    if !kernel::overlap(&s.rect, &tile) {
                        continue;
                    }
                    if tile_query && !Self::passes_tile_query(s, [o[0] + x as i32, o[1] + z as i32]) {
                        continue;
                    }
                    return true;
                }
            }
        }
        false
    }

    /// Record block for window key `X-Z`; `tile_biome(k)` names the biome of record tile
    /// `k = z*18 + x` (`None`: no biome object, the tile takes no stamps).
    pub fn window_records_with<'b>(&self, key: [i64; 2], tile_biome: impl Fn(usize) -> Option<&'b str>) -> Vec<u8> {
        let o = self.absolute_origin(key);
        let mut out = vec![0u8; WINDOW_BYTES];
        let query = Rect::query(o);
        let (qx0, qz0) = (o[0] as f32 * 10.0, o[1] as f32 * 10.0);
        let last = GRID as i64 - 1;
        let tile_query = super::stamp_order::tile_query();
        for s in super::stamp_order::order(&self.stamps) { // grassref hook: original visit order (last entry first), D2R_STAMP_ORDER=forward = previous
            // Conservative rejection (query axes are axis-aligned); the exact test follows.
            if s.bounds[2] < qx0 - 1.0
                || s.bounds[0] > qx0 + 181.0
                || s.bounds[3] < qz0 - 1.0
                || s.bounds[1] > qz0 + 181.0
            {
                continue;
            }
            if !tile_query && !kernel::overlap(&query, &s.rect) {
                continue;
            }
            let cx = s.centre_tile[0] - o[0] as i64;
            let cz = s.centre_tile[1] - o[1] as i64;
            let (x0, x1) = ((cx - s.radius).max(0), (cx + s.radius).min(last));
            let (z0, z1) = ((cz - s.radius).max(0), (cz + s.radius).min(last));
            for z in z0..=z1 {
                for x in x0..=x1 {
                    let k = (z * GRID as i64 + x) as usize;
                    if tile_biome(k) != Some(s.biome.as_str()) {
                        continue;
                    }
                    let rec = &mut out[k * TILE_RECORD_BYTES..(k + 1) * TILE_RECORD_BYTES];
                    let n = u32::from_le_bytes(rec[0..4].try_into().unwrap());
                    if n >= MAX_PER_TILE {
                        continue;
                    }
                    let tile = Rect::of(&kernel::tile_matrix(o[0] + x as i32, o[1] + z as i32));
                    if !kernel::overlap(&s.rect, &tile) {
                        continue;
                    }
                    // clientgrass hook: the query of the ring centred on this tile (D2R_STAMP_TILE_QUERY=0 = window query above).
                    if tile_query && !Self::passes_tile_query(s, [o[0] + x as i32, o[1] + z as i32]) {
                        continue;
                    }
                    s.write_entry(rec);
                }
            }
        }
        out
    }

    /// Whether stamp `s` passes the window query of absolute origin `o` (the conservative
    /// bounds rejection, then the kernel overlap with its squared-radius rejection
    /// `|d|^2 > |ha|^2 + |hb|^2`, which is stricter than geometric overlap: a stamp that overlaps
    /// a tile near a ring corner can still fail the query of that ring).
    fn passes_query(s: &Stamp, o: [i32; 2], query: &Rect) -> bool {
        let (qx0, qz0) = (o[0] as f32 * 10.0, o[1] as f32 * 10.0);
        !(s.bounds[2] < qx0 - 1.0 || s.bounds[0] > qx0 + 181.0 || s.bounds[3] < qz0 - 1.0 || s.bounds[1] > qz0 + 181.0)
            && kernel::overlap(query, &s.rect)
    }

    /// Whether stamp `s` passes the query of the game ring centred on absolute
    /// tile `t` (origin `t - CENTRE_TO_ORIGIN`, the ring the game holds with the player on `t`).
    fn passes_tile_query(s: &Stamp, t: [i32; 2]) -> bool {
        let c = super::game_ring::CENTRE_TO_ORIGIN;
        let o = [t[0] - c, t[1] - c];
        Self::passes_query(s, o, &Rect::query(o))
    }

    /// Candidate stamps of every tile (coldplains, memory ring records): for each region
    /// tile (window-key coordinates) the indices into `stamps`, in set order and without the
    /// [`MAX_PER_TILE`] cap, of the stamps whose `biomeName` equals `tile_biome(tile)` and whose
    /// rectangle passes the kernel overlap with the tile. Tiles without a candidate are absent.
    ///
    /// The list does not depend on the ring position; the stamps a ring actually writes do (the
    /// window query rejection, see `passes_query`), so [`Self::records_from_hits`] applies the
    /// query of its origin and then the cap. CPU tests compare its block with
    /// [`Self::window_records_with`] byte for byte.
    pub fn tile_hits<'b>(&self, tile_biome: impl Fn([i64; 2]) -> Option<&'b str>) -> HashMap<[i64; 2], Vec<u32>> {
        let mut out: HashMap<[i64; 2], Vec<u32>> = HashMap::new();
        for (i, s) in self.stamps.iter().enumerate() {
            let [cx, cz] = s.centre_tile;
            for az in cz - s.radius..=cz + s.radius {
                for ax in cx - s.radius..=cx + s.radius {
                    let t = [ax - self.origin_tile[0], az - self.origin_tile[1]];
                    if tile_biome(t) != Some(s.biome.as_str()) {
                        continue;
                    }
                    if kernel::overlap(&s.rect, &Rect::of(&kernel::tile_matrix(ax as i32, az as i32))) {
                        out.entry(t).or_default().push(i as u32);
                    }
                }
            }
        }
        out
    }

    /// Record block for window key `X-Z` (any tile origin) from per-tile candidate lists
    /// (`hits(tile)`, region tiles in window-key coordinates, from [`Self::tile_hits`]): per
    /// tile the first [`MAX_PER_TILE`] candidates that pass this origin's window query.
    pub fn records_from_hits<'h>(&self, key: [i64; 2], hits: impl Fn([i64; 2]) -> Option<&'h [u32]>) -> Vec<u8> {
        let o = self.absolute_origin(key);
        let query = Rect::query(o);
        let mut pass: HashMap<u32, bool> = HashMap::new();
        let tile_query = super::stamp_order::tile_query();
        let mut out = vec![0u8; WINDOW_BYTES];
        for k in 0..GRID * GRID {
            let Some(list) = hits([key[0] + (k % GRID) as i64, key[1] + (k / GRID) as i64]) else { continue };
            let rec = &mut out[k * TILE_RECORD_BYTES..(k + 1) * TILE_RECORD_BYTES];
            let mut n = 0;
            // grassref hook: the same visit order as window_records_with (last listed first by default).
            let ordered: Box<dyn Iterator<Item = &u32>> =
                if super::stamp_order::reverse() { Box::new(list.iter().rev()) } else { Box::new(list.iter()) };
            for &i in ordered {
                if n >= MAX_PER_TILE {
                    break;
                }
                let s = &self.stamps[i as usize];
                // clientgrass hook: per-tile ring query by default (D2R_STAMP_TILE_QUERY=0 = this origin's query).
                let ok = if tile_query {
                    Self::passes_tile_query(s, [o[0] + (k % GRID) as i32, o[1] + (k / GRID) as i32])
                } else {
                    *pass.entry(i).or_insert_with(|| Self::passes_query(s, o, &query))
                };
                if ok {
                    s.write_entry(rec);
                    n += 1;
                }
            }
        }
        out
    }
}

/// Per-tile candidate lists stored flat ([`StampSet::tile_hits`]): tile -> slice of stamp
/// indices in set order.
#[derive(Clone, Debug, Default)]
pub struct TileLists {
    spans: HashMap<[i64; 2], (u32, u32)>,
    flat: Vec<u32>,
}

impl TileLists {
    pub fn from_map(m: impl IntoIterator<Item = ([i64; 2], Vec<u32>)>) -> Self {
        let mut l = TileLists::default();
        for (t, v) in m {
            l.spans.insert(t, (l.flat.len() as u32, v.len() as u32));
            l.flat.extend(v);
        }
        l
    }
    pub fn get(&self, t: &[i64; 2]) -> Option<&[u32]> {
        self.spans.get(t).map(|&(a, n)| &self.flat[a as usize..(a + n) as usize])
    }
    /// Tiles with at least one candidate.
    pub fn len(&self) -> usize {
        self.spans.len()
    }
    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }
    /// Candidate entries over all tiles.
    pub fn entries(&self) -> usize {
        self.flat.len()
    }
    /// Approximate bytes (entries and spans, without hash table slack).
    pub fn approx_bytes(&self) -> usize {
        self.flat.len() * 4 + self.spans.len() * 24
    }
}

/// Stamp count per record tile of a window block.
pub fn tile_counts(block: &[u8]) -> Vec<u32> {
    block.chunks_exact(TILE_RECORD_BYTES).map(|r| u32::from_le_bytes(r[0..4].try_into().unwrap())).collect()
}

/// Handles referenced by a window block, as stamp ranks (`handle / 3`), sorted.
pub fn used_ranks(block: &[u8]) -> Vec<u32> {
    let mut v: Vec<u32> = block
        .chunks_exact(TILE_RECORD_BYTES)
        .flat_map(|r| {
            let n = u32::from_le_bytes(r[0..4].try_into().unwrap()) as usize;
            (0..n.min(2))
                .map(move |j| u32::from_le_bytes(r[16 + j * ENTRY_BYTES..20 + j * ENTRY_BYTES].try_into().unwrap()) / 3)
        })
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// Stamp rank of each entry of record tile `k` (texture handle `3r` / 3).
pub fn tile_ranks(block: &[u8], k: usize) -> Vec<u32> {
    let rec = &block[k * TILE_RECORD_BYTES..(k + 1) * TILE_RECORD_BYTES];
    let n = u32::from_le_bytes(rec[0..4].try_into().unwrap()).min(MAX_PER_TILE) as usize;
    (0..n).map(|e| u32::from_le_bytes(rec[16 + e * ENTRY_BYTES..20 + e * ENTRY_BYTES].try_into().unwrap()) / 3).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A stamp of `biome` centred on absolute tile `t` (20 HD units a side, axis-aligned).
    fn stamp(biome: &str, t: [i64; 2], rank: u32) -> Stamp {
        let c = json!({"layerIndexR": 0, "layerIndexG": 1, "layerIndexB": 2, "stomp": 1.0, "stompG": 1.0, "stompB": 1.0,
            "snapOptions": 0, "mask": "m", "biomeName": biome});
        let w = kernel::trs([t[0] as f32 * 10.0 + 5.0, 0.0, t[1] as f32 * 10.0 + 5.0], [0.0, 0.0, 0.0, 1.0], [20.0, 1.0, 20.0]);
        Stamp::prepare(format!("s{rank}"), json!({}), &c, w, rank).unwrap()
    }

    fn set() -> StampSet {
        let o = ORIGIN_TILE;
        StampSet { stamps: vec![stamp("act1_outdoors", [o[0] + 4, o[1] + 4], 0), stamp("act1_caves", [o[0] + 12, o[1] + 12], 1)], origin_tile: o }
    }

    fn all(key: [i64; 2], b: &str) -> HashMap<[i64; 2], Arc<str>> {
        let b: Arc<str> = Arc::from(b);
        (0..GRID as i64).flat_map(|z| (0..GRID as i64).map(move |x| [key[0] + x, key[1] + z])).map(|t| (t, b.clone())).collect()
    }

    /// Every tile `act1_outdoors`: the per-tile records equal the fixture records byte for byte.
    #[test]
    fn act1_outdoors_tiles_equal_the_fixture() {
        let s = set();
        for key in [[0, 0], [-16, 0], [16, 16]] {
            assert_eq!(s.window_records_biomes(key, &all(key, "act1_outdoors")), s.window_records(key), "window {key:?}");
        }
        assert_eq!(used_ranks(&s.window_records([0, 0])), vec![0]);
    }

    /// A caves stamp is written only on caves tiles; an outdoors stamp not on them; a tile
    /// without a biome takes nothing.
    #[test]
    fn each_tile_takes_its_own_biome() {
        let s = set();
        let key = [0, 0];
        let mut b = all(key, "act1_caves");
        assert_eq!(used_ranks(&s.window_records_biomes(key, &b)), vec![1]);
        for z in 0..9 {
            for x in 0..9 {
                b.insert([x, z], Arc::from("act1_outdoors"));
            }
        }
        let block = s.window_records_biomes(key, &b);
        assert_eq!(used_ranks(&block), vec![0, 1]);
        for k in 0..GRID * GRID {
            let tile = [(k % GRID) as i64, (k / GRID) as i64];
            for r in tile_ranks(&block, k) {
                assert_eq!(s.stamps[r as usize].biome.as_str(), &*b[&tile], "tile {tile:?}");
            }
        }
        assert!(tile_counts(&s.window_records_biomes(key, &HashMap::new())).iter().all(|&c| c == 0));
    }

    /// A stamp just beyond a window's min corner overlaps the corner tile but fails
    /// the window query (squared-radius rejection); the per-tile ring query writes it, and the
    /// tile lists rebuild the same block.
    #[test]
    fn corner_stamp_passes_the_tile_query() {
        if !crate::generation::stamp_order::tile_query() {
            eprintln!("SKIP: D2R_STAMP_TILE_QUERY=0");
            return;
        }
        let o = ORIGIN_TILE;
        let s = StampSet { stamps: vec![stamp("act1_outdoors", [o[0] - 1, o[1] - 1], 0)], origin_tile: o };
        let q = Rect::query(s.absolute_origin([0, 0]));
        assert!(!StampSet::passes_query(&s.stamps[0], s.absolute_origin([0, 0]), &q), "the window query rejects the corner stamp");
        let b = all([0, 0], "act1_outdoors");
        let block = s.window_records_biomes([0, 0], &b);
        assert_eq!(tile_ranks(&block, 0), vec![0]);
        let hits = TileLists::from_map(s.tile_hits(|t| b.get(&t).map(|v| &**v)));
        assert_eq!(s.records_from_hits([0, 0], |t| hits.get(&t)), block);
    }

    /// The window-independent tile lists rebuild every window block byte for byte, with
    /// mixed biomes, a tile without a biome and more than two stamps on one tile.
    #[test]
    fn tile_hits_rebuild_the_window_records() {
        let o = ORIGIN_TILE;
        let mut s = set();
        for r in 2..5 {
            s.stamps.push(stamp("act1_outdoors", [o[0] + 5, o[1] + 4], r));
        }
        let mut b = all([-16, -16], "act1_outdoors");
        b.extend(all([0, 0], "act1_outdoors"));
        b.extend(all([16, 16], "act1_caves"));
        b.remove(&[5, 4]);
        let hits = TileLists::from_map(s.tile_hits(|t| b.get(&t).map(|v| &**v)));
        assert_eq!(hits.get(&[4, 4]), Some(&[0, 2, 3, 4][..]));
        for key in [[0, 0], [-16, 0], [16, 16], [3, -5], [-16, -16], [-13, -13], [4, 4]] {
            let want = s.window_records_biomes(key, &b);
            assert_eq!(s.records_from_hits(key, |t| hits.get(&t)), want, "window {key:?}");
            assert_eq!(
                s.has_any_stamp_biomes(key, &b),
                !used_ranks(&want).is_empty(),
                "has_any_stamp_biomes must match used_ranks on window {key:?}"
            );
        }
    }

    #[test]
    fn stamps_fast_matches_legacy_exact() {
        assert!(StampSet::stamps_fast_for(None));
        assert!(StampSet::stamps_fast_for(Some("1")));
        assert!(!StampSet::stamps_fast_for(Some("0")));
        let mk_ent = |kind: &str, name: &str, x: f64, has_stamp: bool| {
            let comps = if has_stamp {
                serde_json::json!([{
                    "type": "TerrainStampDefinitionComponent",
                    "biomeName": "act1_outdoors",
                    "mask": "m0",
                    "layerIndexR": 0,
                    "layerIndexG": 1,
                    "layerIndexB": 2,
                    "stomp": 1.0,
                    "stompG": 0.5,
                    "stompB": 0.25,
                    "snapOptions": 0
                }])
            } else {
                serde_json::json!([{"type": "OtherComponent"}])
            };
            serde_json::json!({
                "entity": name,
                "placement": {"kind": kind, "cell": [1, 2]},
                "offsetWorld": [x, 0.0, 10.0],
                "transformChain": [{"transform": {"position": {"x": 0.0, "y": 0.0, "z": 0.0}, "orientation": {"x": 0.0, "y": 0.0, "z": 0.0, "w": 1.0}, "scale": {"x": 1.0, "y": 1.0, "z": 1.0}}}],
                "components": comps
            })
        };
        let doc = AssembledPiece::from_json(&serde_json::json!({
            "entities": [
                mk_ent("cluster", "c1", 20.0, true),
                mk_ent("preset", "p_none", 30.0, false),
                mk_ent("preset", "p1", 40.0, true),
                mk_ent("preset", "p1", 40.0, true),
                mk_ent("cluster", "c_none", 50.0, false)
            ]
        }))
        .unwrap();
        let leg = StampSet::from_pieces_with(&[&doc], ORIGIN_TILE, [0.0; 3], 0, false).unwrap();
        let fast = StampSet::from_pieces_with(&[&doc], ORIGIN_TILE, [0.0; 3], 0, true).unwrap();
        let fast_only = StampSet::from_pieces_with_modes(&[&doc], ORIGIN_TILE, [0.0; 3], 0, true, false).unwrap();
        assert!(StampSet::stamps_fast_dedup_for(None));
        assert!(StampSet::stamps_fast_dedup_for(Some("1")));
        assert!(!StampSet::stamps_fast_dedup_for(Some("0")));
        assert_eq!(leg.stamps.len(), 2);
        assert_eq!(leg.stamps.len(), fast.stamps.len());
        assert_eq!(leg.stamps.len(), fast_only.stamps.len());
        for (a, b) in leg.stamps.iter().zip(&fast.stamps) {
            assert_eq!(a.entity, b.entity);
            assert_eq!(a.handles, b.handles);
            assert_eq!(a.placement, b.placement);
            assert_eq!(a.biome, b.biome);
        }
        // Duplicate exact Arc<EntityRow> + Arc<Provenance> must dedup identically to legacy JSON dedup.
        let mut doc2 = doc.clone();
        let dup = doc2.entities[2].clone();
        doc2.entities.push(dup);
        let leg2 = StampSet::from_pieces_with_modes(&[&doc2], ORIGIN_TILE, [0.0; 3], 0, false, false).unwrap();
        let fast2 = StampSet::from_pieces_with_modes(&[&doc2], ORIGIN_TILE, [0.0; 3], 0, true, true).unwrap();
        assert_eq!(leg2.stamps.len(), fast2.stamps.len());
        for (a, b) in leg2.stamps.iter().zip(&fast2.stamps) {
            assert_eq!(a.entity, b.entity);
            assert_eq!(a.handles, b.handles);
            assert_eq!(a.placement, b.placement);
            assert_eq!(a.biome, b.biome);
        }
    }
}
