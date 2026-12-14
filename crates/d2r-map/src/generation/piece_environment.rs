//! 908 per-piece area environment (biome / visual-box index) for generated windows.
//!
//! The 886 [`AreaIndex`] is defined over one assembled map (the from_window_sources
//! region-5 `assembly.json`). Generated windows only have per-piece assemblies
//! ([`PieceRecord::assembly`]: region coordinates, absolute HD x = `640*i + ...`,
//! any `i64` piece index). This module builds an [`AreaIndex`] for an arbitrary
//! set of pieces that equals `AreaIndex::from_assembly` over the joined region.
//!
//! Construction (no change to `environment.rs`):
//! * Per piece, a minimal assembly subset (the `biomes[]` records, every
//!   distinct (cell, top-level source) `preset` placement reduced to its first
//!   transform link, and every entity carrying a `VisualDataBoxDefinitionComponent`
//!   with its full chain and only those components) is serialised and passed to the unmodified
//!   [`AreaIndex::from_assembly`], so the 886 parse, refusal checks and visual
//!   box world transform are reused rather than re-implemented.
//! * The join merges the piece indices with the same rules `from_assembly`
//!   applies to one assembly: cell conflicts and two-biome presets are refused,
//!   preset biomes are a union, nested-cluster biome references are counted once
//!   per definition source (region `biomes[]` holds one record per source), and
//!   visual boxes are ordered as region entities are: all `preset` boxes by
//!   ascending piece, then all `cluster` boxes by ascending piece, each in
//!   per-piece entity order. For contiguous pieces 0..4 that is the
//!   from_window_sources joined-fixture order (CPU test); for other piece sets it is the
//!   AUTHORED generalisation of that order.
//!
//! Differences from a region index (documented, not hidden):
//! * `assembly_sha256` of the joined index is an AUTHORED composite identity
//!   (`piece-environment` + piece index + subset sha per piece), not the sha
//!   of any assembly file; [`STREAMED_ASSEMBLY_SHA`](crate::environment::STREAMED_ASSEMBLY_SHA)
//!   checks therefore do not apply to generated windows.
//! * Only resident pieces contribute. A position in a non-resident piece would
//!   silently fall back to the act table in a plain `AreaIndex`, so
//!   [`PieceEnvironmentSet::resolve`] refuses it. A visual box authored in a
//!   neighbouring non-resident piece that overhangs the piece boundary cannot be
//!   seen; [`PieceEnvironment::box_x_range`] reports each piece's box extent so a
//!   caller can keep neighbours resident (pieces 0..4: every box lies inside its
//!   own piece, CPU test).
//! * The 2-D corridor policy outside z 0..640 is UNRESOLVED (see
//!   [`world::Corridor::Outside`](super::world::Corridor)); cells there have no
//!   preset and resolve to the act table, exactly as in the region index.
use super::assembled::{AssembledPiece, Offset};
use super::world::{PIECE_HD, PieceRecord};
use crate::environment::{AreaEnvironment, AreaIndex, CELL_SIZE, Error, Result, generated_room_biome, sha256_hex};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

fn bad(s: impl ToString) -> Error {
    Error::Invalid(s.to_string())
}
fn need(c: bool, s: &str) -> Result<()> {
    if c { Ok(()) } else { Err(bad(s)) }
}

/// Assembly cells per piece along x (640 / 80).
pub const PIECE_CELLS: i32 = (PIECE_HD as i32) / (CELL_SIZE as i32);

/// Piece index of world x (HD units), via the same f32 cell rule as
/// [`AreaIndex::cell_of`] so cell and piece never disagree at a boundary.
pub fn piece_of_x(x: f32) -> i64 {
    if super::world::plan_tiles().is_some() {
        return 0; // placement plan: one piece 0 of the plan's width
    }
    AreaIndex::cell_of(x, 0.0)[0].div_euclid(PIECE_CELLS) as i64
}

/// Area environment inputs of one generated piece. Immutable; share via `Arc`.
#[derive(Clone, Debug)]
pub struct PieceEnvironment {
    pub index: i64,
    hybrid_cell: Option<super::hybrid::Cell>,
    /// `AreaIndex::from_assembly` over this piece's minimal assembly subset
    /// (`assembly_sha256` = sha of that subset).
    pub area: AreaIndex,
    /// Non-preset biome records of the piece: definition source -> biome.
    pub cluster_sources: BTreeMap<String, String>,
    /// Placement kind of each `area.visual_boxes[k]`: true = `preset`.
    pub box_is_preset: Vec<bool>,
    /// Bytes of the serialised subset (diagnostic).
    pub subset_bytes: usize,
}

/// Pointer-keyed `(placement, chain[0])` dedup + zero-alloc `has_box` check in
/// `PieceEnvironment::from_piece_in_cell` (eliminates ~360k heap `to_string()` + `Vec` allocations
/// on Act III 182k-entity plans; byte-identical output). `D2R_PIECE_ENV_FAST=0`: legacy path.
pub fn piece_env_fast_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| piece_env_fast_for(std::env::var("D2R_PIECE_ENV_FAST").ok().as_deref()))
}

fn piece_env_fast_for(v: Option<&str>) -> bool {
    !v.is_some_and(|s| s.trim() == "0")
}

/// loadperf Report 78: direct structured `AreaIndex::from_piece_direct` construction
/// skipping the `Value::Object` cloning + `serde_json::to_vec` + `AreaIndex::from_assembly`
/// round-trip (`D2R_PIECE_ENV_DIRECT=0`: legacy JSON subset path).
pub fn piece_env_direct_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| piece_env_direct_for(std::env::var("D2R_PIECE_ENV_DIRECT").ok().as_deref()))
}

fn piece_env_direct_for(v: Option<&str>) -> bool {
    !v.is_some_and(|s| s.trim() == "0")
}

impl PieceEnvironment {
    /// Build from a JSON per-piece assembly manifest: [`Self::from_piece`] of its
    /// consumer view.
    pub fn from_assembly(index: i64, assembly: &Value, act: u32, level: u32) -> Result<Self> {
        assembly["biomes"].as_array().ok_or_else(|| bad("assembly biomes"))?;
        assembly["entities"].as_array().ok_or_else(|| bad("assembly entities"))?;
        Self::from_piece(index, &AssembledPiece::from_json(assembly).map_err(bad)?, act, level)
    }

    /// Build from a per-piece assembly (region coordinates). `act`/`level` are
    /// the levels.txt Act and Id of the generated level (Blood Moor: 0, 2).
    pub fn from_piece(index: i64, assembly: &AssembledPiece, act: u32, level: u32) -> Result<Self> {
        Self::from_piece_in_cell(index, assembly, act, level, None, super::world::plan_tiles())
    }

    pub fn from_hybrid_piece(index: i64, assembly: &AssembledPiece, act: u32, level: u32) -> Result<Self> {
        Self::from_piece_in_cell(index, assembly, act, level, Some(super::hybrid::Cell::from_engine_index(index)), super::world::plan_tiles())
    }

    /// A separate placement plan can live beside the gameplay plan.
    pub fn from_plan(rec: &PieceRecord, act: u32, level: u32, tiles: [i64; 2]) -> Result<Self> {
        need(rec.index == 0, "placement plan must use piece zero")?;
        let assembly = rec.assembly.as_ref().ok_or_else(|| bad("placement plan has no assembly"))?;
        Self::from_piece_in_cell(rec.index, assembly, act, level, None, Some(tiles))
    }

    fn from_piece_in_cell(index: i64, assembly: &AssembledPiece, act: u32, level: u32, hybrid_cell: Option<super::hybrid::Cell>, plan_tiles: Option<[i64; 2]>) -> Result<Self> {
        if piece_env_direct_on() {
            return Self::from_piece_in_cell_direct(index, assembly, act, level, hybrid_cell, plan_tiles);
        }
        Self::from_piece_in_cell_with(index, assembly, act, level, hybrid_cell, plan_tiles, piece_env_fast_on())
    }

    fn from_piece_in_cell_direct(
        index: i64,
        assembly: &AssembledPiece,
        act: u32,
        level: u32,
        hybrid_cell: Option<super::hybrid::Cell>,
        plan_tiles: Option<[i64; 2]>,
    ) -> Result<Self> {
        let biomes = &assembly.biomes;
        let mut cluster_sources = BTreeMap::new();
        for b in biomes {
            let src = b["source"].as_str().ok_or_else(|| bad("biome source"))?;
            let biome = b["biomeFilename"].as_str().ok_or_else(|| bad("biomeFilename"))?;
            if !src.contains("/preset/") {
                if let Some(old) = cluster_sources.insert(src.to_string(), biome.to_string()) {
                    need(old == biome, "cluster source names two biomes")?;
                }
            }
        }
        let (area, box_is_preset) = AreaIndex::from_piece_direct(biomes, &assembly.entities, act, level)?;
        need(area.visual_boxes.len() == box_is_preset.len(), "visual box kinds")?;
        let [x, z] = hybrid_cell.map_or([index, 0], |cell| cell.0);
        let c0 = i32::try_from(x * PIECE_CELLS as i64).map_err(|_| bad("piece index outside the i32 cell range"))?;
        let span = plan_tiles.map_or(PIECE_CELLS, |t| (((t[0] * 10) as f32 / CELL_SIZE as f32).ceil() as i32).max(PIECE_CELLS));
        need(area.cells.keys().all(|c| (c0..c0.saturating_add(span)).contains(&c.0)), "piece assembly cells outside its piece index")?;
        if hybrid_cell.is_some() {
            let z0 = i32::try_from(z * PIECE_CELLS as i64).map_err(|_| bad("piece z outside the i32 cell range"))?;
            need(area.cells.keys().all(|c| (z0..z0.saturating_add(PIECE_CELLS)).contains(&c.1)), "piece assembly cells outside its Z bounds")?;
        }
        Ok(Self { index, hybrid_cell, area, cluster_sources, box_is_preset, subset_bytes: 0 })
    }

    fn from_piece_in_cell_with(index: i64, assembly: &AssembledPiece, act: u32, level: u32, hybrid_cell: Option<super::hybrid::Cell>, plan_tiles: Option<[i64; 2]>, fast: bool) -> Result<Self> {
        let biomes = &assembly.biomes;
        let mut cluster_sources = BTreeMap::new();
        for b in biomes {
            let src = b["source"].as_str().ok_or_else(|| bad("biome source"))?;
            let biome = b["biomeFilename"].as_str().ok_or_else(|| bad("biomeFilename"))?;
            if !src.contains("/preset/") {
                if let Some(old) = cluster_sources.insert(src.to_string(), biome.to_string()) {
                    need(old == biome, "cluster source names two biomes")?;
                }
            }
        }
        let mut sub_entities = Vec::new();
        let mut box_is_preset = Vec::new();
        let mut seen_cells = std::collections::HashSet::new();
        let mut seen_ptrs: std::collections::HashSet<(usize, usize)> = std::collections::HashSet::new();
        let mut row_has_box: std::collections::HashMap<usize, bool> = std::collections::HashMap::new();
        for e in &assembly.entities {
            let chain = &e.row.chain;
            need(!chain.is_empty(), "empty transform chain")?;
            let preset = e.placement.is_preset();
            let has_box = if fast {
                *row_has_box.entry(Arc::as_ptr(&e.row) as usize).or_insert_with(|| {
                    e.row.components.iter().any(|c| c["type"] == "VisualDataBoxDefinitionComponent")
                })
            } else {
                e.row.components.iter().any(|c| c["type"] == "VisualDataBoxDefinitionComponent")
            };
            if !has_box && !preset {
                continue;
            }
            // A repeated (cell, top-level source) record is a no-op in the 886 cell
            // map; keep the first only. Differing sources stay so conflicts are refused.
            if !has_box && !e.placement.cell().is_null() {
                if fast {
                    let pkey = (Arc::as_ptr(&e.placement) as usize, Arc::as_ptr(&chain[0]) as usize);
                    if !seen_ptrs.insert(pkey) {
                        continue;
                    }
                }
                let key = (
                    e.placement.cell().to_string(),
                    e.placement.value["originTiles"].to_string(),
                    chain[0]["source"].to_string(),
                );
                if !seen_cells.insert(key) {
                    continue;
                }
            }
            let boxes: Vec<&Value> = if has_box {
                e.row.components.iter().filter(|c| c["type"] == "VisualDataBoxDefinitionComponent").collect()
            } else {
                Vec::new()
            };
            let mut o = Map::new();
            o.insert("entity".into(), e.row.entity.clone());
            // Boxes need the full chain (886 refuses nested chains); cells only the top link.
            let chain = if boxes.is_empty() { Value::Array(vec![(*chain[0]).clone()]) } else { e.chain_json() };
            o.insert("transformChain".into(), chain);
            o.insert("components".into(), Value::Array(boxes.iter().map(|c| (*c).clone()).collect()));
            if e.offset != Offset::Json(Value::Null) {
                o.insert("offsetWorld".into(), e.offset.to_value());
            }
            if !e.placement.value.is_null() {
                o.insert("placement".into(), e.placement.value.clone());
            }
            box_is_preset.extend(boxes.iter().map(|_| preset));
            sub_entities.push(Value::Object(o));
        }
        let biomes: Vec<Value> = biomes
            .iter()
            .map(|b| json!({"source": b["source"], "biomeFilename": b["biomeFilename"], "perTileBiomeOverrides": b["perTileBiomeOverrides"]}))
            .collect();
        let subset = json!({"biomes": biomes, "entities": sub_entities});
        let bytes = serde_json::to_vec(&subset).map_err(|e| Error::Json("piece environment subset".into(), e))?;
        let area = AreaIndex::from_assembly(&bytes, act, level)?;
        need(area.visual_boxes.len() == box_is_preset.len(), "visual box kinds")?;
        let [x, z] = hybrid_cell.map_or([index, 0], |cell| cell.0);
        let c0 = i32::try_from(x * PIECE_CELLS as i64).map_err(|_| bad("piece index outside the i32 cell range"))?;
        // A placement plan's piece 0 spans the plan's width.
        let span = plan_tiles.map_or(PIECE_CELLS, |t| (((t[0] * 10) as f32 / CELL_SIZE as f32).ceil() as i32).max(PIECE_CELLS));
        need(area.cells.keys().all(|c| (c0..c0.saturating_add(span)).contains(&c.0)), "piece assembly cells outside its piece index")?;
        if hybrid_cell.is_some() {
            let z0 = i32::try_from(z * PIECE_CELLS as i64).map_err(|_| bad("piece z outside the i32 cell range"))?;
            need(area.cells.keys().all(|c| (z0..z0.saturating_add(PIECE_CELLS)).contains(&c.1)), "piece assembly cells outside its Z bounds")?;
        }
        Ok(Self { index, hybrid_cell, area, cluster_sources, box_is_preset, subset_bytes: bytes.len() })
    }

    /// Build from a produced piece record (its assembly must be present).
    pub fn from_record(rec: &PieceRecord, act: u32, level: u32) -> Result<Self> {
        let a = rec.assembly.as_ref().ok_or_else(|| bad(format!("piece {} has no assembly", rec.index)))?;
        Self::from_piece(rec.index, a, act, level)
    }

    /// World x range [min, max] covered by this piece's visual boxes, if any.
    pub fn box_x_range(&self) -> Option<[f32; 2]> {
        let b = &self.area.visual_boxes;
        (!b.is_empty()).then(|| [b.iter().map(|v| v.min[0]).fold(f32::INFINITY, f32::min), b.iter().map(|v| v.max[0]).fold(f32::NEG_INFINITY, f32::max)])
    }

    /// Piece x range in HD units [640*i, 640*(i+1)).
    pub fn x_range(&self) -> [f32; 2] {
        let x = self.hybrid_cell.map_or(self.index, |cell| cell.0[0]);
        [(PIECE_HD * x) as f32, (PIECE_HD * (x + 1)) as f32]
    }
}

/// Stable key of one joined visual box: (piece index, index in that piece's
/// `area.visual_boxes`). Joined indices shift as pieces stream; keys do not.
pub type BoxKey = (i64, usize);

/// Join piece environments into one [`AreaIndex`] equal to the region index
/// over the same pieces. Returns the index and the [`BoxKey`] of each box.
pub fn join(pieces: &[&PieceEnvironment], act: u32, level: u32) -> Result<(AreaIndex, Vec<BoxKey>)> {
    let mut ps: Vec<&PieceEnvironment> = pieces.to_vec();
    ps.sort_by_key(|p| p.index);
    need(ps.windows(2).all(|w| w[0].index != w[1].index), "duplicate piece index")?;
    let level_biome = generated_room_biome(act, level)?.to_string();
    let mut cells = BTreeMap::new();
    let mut preset_biome = BTreeMap::new();
    let mut cluster_sources: BTreeMap<&str, &str> = BTreeMap::new();
    let mut id = String::from("piece-environment");
    for p in &ps {
        need(p.area.act == act && p.area.level_biome == level_biome, "piece built for another level")?;
        id.push_str(&format!("\n{} {}", p.index, p.area.assembly_sha256));
        for (c, s) in &p.area.cells {
            if let Some(old) = cells.insert(*c, s.clone()) {
                need(old == *s, "cell holds two top-level presets")?;
            }
        }
        for (s, b) in &p.area.preset_biome {
            if let Some(old) = preset_biome.insert(s.clone(), b.clone()) {
                need(old == *b, "preset names two biomes")?;
            }
        }
        for (s, b) in &p.cluster_sources {
            if let Some(old) = cluster_sources.insert(s, b) {
                need(old == b, "cluster source names two biomes")?;
            }
        }
    }
    let mut cluster_biomes: BTreeMap<String, usize> = BTreeMap::new();
    for b in cluster_sources.values() {
        *cluster_biomes.entry(b.to_string()).or_default() += 1;
    }
    let mut visual_boxes = Vec::new();
    let mut keys = Vec::new();
    for preset in [true, false] {
        for p in &ps {
            for (k, b) in p.area.visual_boxes.iter().enumerate() {
                if p.box_is_preset[k] == preset {
                    visual_boxes.push(b.clone());
                    keys.push((p.index, k));
                }
            }
        }
    }
    // Each preset's override row count (identical in every piece that places it).
    let override_presets = ps.iter().flat_map(|p| p.area.override_presets.iter()).map(|(s, n)| (s.clone(), *n)).collect();
    let tile_biomes = ps.iter().flat_map(|p| p.area.tile_biomes.iter()).map(|(t, b)| (*t, b.clone())).collect();
    let preset_rects: Vec<_> = ps
        .iter()
        .flat_map(|p| p.area.preset_rects.iter().cloned())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let idx = AreaIndex { assembly_sha256: sha256_hex(id.as_bytes()), cells, preset_biome, cluster_biomes, level_biome, act, visual_boxes, override_presets, tile_biomes, preset_rects };
    Ok((idx, keys))
}

/// Resident piece environments of a generated world and their joined index.
/// Rebuilt on every insert/remove (a few hundred cells; microseconds).
#[derive(Clone, Debug)]
pub struct PieceEnvironmentSet {
    act: u32,
    level: u32,
    pieces: BTreeMap<i64, Arc<PieceEnvironment>>,
    joined: AreaIndex,
    keys: Vec<BoxKey>,
}

impl PieceEnvironmentSet {
    pub fn new(act: u32, level: u32) -> Result<Self> {
        let (joined, keys) = join(&[], act, level)?;
        Ok(Self { act, level, pieces: BTreeMap::new(), joined, keys })
    }
    pub fn from_pieces<I: IntoIterator<Item = Arc<PieceEnvironment>>>(act: u32, level: u32, pieces: I) -> Result<Self> {
        let mut s = Self::new(act, level)?;
        for p in pieces {
            need(s.pieces.insert(p.index, p).is_none(), "duplicate piece index")?;
        }
        s.rebuild()?;
        Ok(s)
    }
    fn rebuild(&mut self) -> Result<()> {
        let ps: Vec<&PieceEnvironment> = self.pieces.values().map(|p| &**p).collect();
        let (joined, keys) = join(&ps, self.act, self.level)?;
        self.joined = joined;
        self.keys = keys;
        Ok(())
    }
    /// Add or replace a piece; on a refused join the set is left unchanged.
    pub fn insert(&mut self, p: Arc<PieceEnvironment>) -> Result<()> {
        let i = p.index;
        let old = self.pieces.insert(i, p);
        if let Err(e) = self.rebuild() {
            match old {
                Some(o) => self.pieces.insert(i, o),
                None => self.pieces.remove(&i),
            };
            self.rebuild()?;
            return Err(e);
        }
        Ok(())
    }
    pub fn remove(&mut self, index: i64) -> Result<Option<Arc<PieceEnvironment>>> {
        let p = self.pieces.remove(&index);
        if p.is_some() {
            self.rebuild()?;
        }
        Ok(p)
    }
    pub fn contains(&self, index: i64) -> bool {
        self.pieces.contains_key(&index)
    }
    pub fn resident(&self) -> impl Iterator<Item = i64> + '_ {
        self.pieces.keys().copied()
    }
    pub fn piece(&self, index: i64) -> Option<&Arc<PieceEnvironment>> {
        self.pieces.get(&index)
    }
    /// The joined [`AreaIndex`] over resident pieces (drop-in for the region index).
    pub fn area_index(&self) -> &AreaIndex {
        &self.joined
    }
    /// Stable key of joined visual box `i`.
    pub fn box_key(&self, i: usize) -> Option<BoxKey> {
        self.keys.get(i).copied()
    }
    pub fn box_keys(&self) -> &[BoxKey] {
        &self.keys
    }
    /// [`AreaIndex::resolve`] on the joined index; refuses positions whose piece
    /// (by x) is not resident instead of falling back to the act table.
    pub fn resolve(&self, x: f32, z: f32) -> Result<AreaEnvironment> {
        let p = if self.pieces.values().next().is_some_and(|piece| piece.hybrid_cell.is_some()) {
            super::hybrid::Cell::for_tile((x / 10.).floor() as i64, (z / 10.).floor() as i64).engine_index().map_err(bad)?
        } else { piece_of_x(x) };
        need(self.pieces.contains_key(&p), &format!("piece {p} of x {x} is not resident"))?;
        Ok(self.joined.resolve(x, z))
    }
}

#[cfg(test)]
mod piece_env_fast_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn piece_env_fast_gate() {
        assert!(piece_env_fast_for(None));
        assert!(piece_env_fast_for(Some("1")));
        assert!(!piece_env_fast_for(Some("0")));
        assert!(!piece_env_fast_for(Some(" 0 ")));
    }

    #[test]
    fn piece_env_fast_matches_legacy_exact() {
        let preset = "data/hd/env/preset/act4/lava/warpmesa.json";
        let lava_biome = "data/hd/env/biome/act4_lava.json";
        let identity = json!({"position": {"x": 0, "y": 0, "z": 0},
            "orientation": {"x": 0, "y": 0, "z": 0, "w": 1}, "scale": {"x": 1, "y": 1, "z": 1}});
        let mut entities = Vec::new();
        for i in 0..40 {
            entities.push(json!({
                "entity": format!("e{i}"), "id": i, "source": preset, "offsetWorld": [0, 0, 0],
                "placement": {"kind": "preset", "cell": [i % 4, 0]},
                "transformChain": [{"source": preset, "transform": identity}],
                "components": [{"type": "ModelDefinitionComponent"}]
            }));
        }
        entities.push(json!({
            "entity": "vbox", "id": 999, "source": preset, "offsetWorld": [0, 0, 0],
            "placement": {"kind": "preset", "cell": [0, 0]},
            "transformChain": [{"source": preset, "transform": identity}],
            "components": [{"type": "VisualDataBoxDefinitionComponent", "filename": lava_biome,
                "min": {"x": -10.0, "y": -10.0, "z": -10.0}, "max": {"x": 10.0, "y": 10.0, "z": 10.0}}]
        }));
        let fixture = json!({
            "biomes": [{"source": preset, "biomeFilename": lava_biome, "perTileBiomeOverrides": []}],
            "entities": entities,
        });
        let asm = AssembledPiece::from_json(&fixture).unwrap();
        let a = PieceEnvironment::from_piece_in_cell_with(0, &asm, 3, 107, None, Some([128, 128]), false).unwrap();
        let b = PieceEnvironment::from_piece_in_cell_with(0, &asm, 3, 107, None, Some([128, 128]), true).unwrap();
        assert_eq!(a.subset_bytes, b.subset_bytes);
        assert_eq!(a.area.assembly_sha256, b.area.assembly_sha256);
        assert_eq!(a.area.cells, b.area.cells);
        assert_eq!(a.area.visual_boxes.len(), b.area.visual_boxes.len());
        assert_eq!(a.box_is_preset, b.box_is_preset);
    }

    #[test]
    fn piece_env_direct_gate_and_matches_legacy_exact() {
        assert!(piece_env_direct_for(None));
        assert!(piece_env_direct_for(Some("1")));
        assert!(!piece_env_direct_for(Some("0")));
        assert!(!piece_env_direct_for(Some(" 0 ")));

        let preset = "data/hd/env/preset/act4/lava/warpmesa.json";
        let cluster = "data/hd/env/cluster/act4/lava_c01.json";
        let lava_biome = "data/hd/env/biome/act4_lava.json";
        let identity = json!({"position": {"x": 1.5, "y": 0.0, "z": -2.5},
            "orientation": {"x": 0, "y": 0, "z": 0, "w": 1}, "scale": {"x": 2.0, "y": 1.0, "z": 2.0}});
        let mut entities = Vec::new();
        for i in 0..40 {
            entities.push(json!({
                "entity": format!("e{i}"), "id": i, "source": preset, "offsetWorld": [80, 0, 0],
                "placement": {"kind": "preset", "cell": [i % 4, 0]},
                "transformChain": [{"source": preset, "transform": identity}],
                "components": [{"type": "ModelDefinitionComponent"}]
            }));
        }
        entities.push(json!({
            "entity": "vbox", "id": 999, "source": preset, "offsetWorld": [10, 2, 30],
            "placement": {"kind": "preset", "cell": [0, 0]},
            "transformChain": [{"source": preset, "transform": identity}],
            "components": [{"type": "VisualDataBoxDefinitionComponent", "filename": lava_biome,
                "min": {"x": -10.0, "y": -5.0, "z": -10.0}, "max": {"x": 10.0, "y": 5.0, "z": 10.0},
                "priority": 7, "enableIBL": true, "enableGlobalLights": false, "targetId": "roof_1"}]
        }));
        let fixture = json!({
            "biomes": [
                {"source": preset, "biomeFilename": lava_biome, "perTileBiomeOverrides": [{"tile": 1}]},
                {"source": cluster, "biomeFilename": lava_biome, "perTileBiomeOverrides": []}
            ],
            "entities": entities,
        });
        let asm = AssembledPiece::from_json(&fixture).unwrap();
        let legacy = PieceEnvironment::from_piece_in_cell_with(0, &asm, 3, 107, None, Some([128, 128]), false).unwrap();
        let direct = PieceEnvironment::from_piece_in_cell_direct(0, &asm, 3, 107, None, Some([128, 128])).unwrap();
        assert_eq!(legacy.cluster_sources, direct.cluster_sources);
        assert_eq!(legacy.box_is_preset, direct.box_is_preset);
        assert_eq!(legacy.area.cells, direct.area.cells);
        assert_eq!(legacy.area.preset_biome, direct.area.preset_biome);
        assert_eq!(legacy.area.cluster_biomes, direct.area.cluster_biomes);
        assert_eq!(legacy.area.override_presets, direct.area.override_presets);
        assert_eq!(legacy.area.level_biome, direct.area.level_biome);
        assert_eq!(legacy.area.act, direct.area.act);
        assert_eq!(legacy.area.tile_biomes, direct.area.tile_biomes);
        assert_eq!(legacy.area.preset_rects, direct.area.preset_rects);
        assert_eq!(legacy.area.visual_boxes.len(), direct.area.visual_boxes.len());
        for (a, b) in legacy.area.visual_boxes.iter().zip(&direct.area.visual_boxes) {
            assert_eq!(a.entity, b.entity);
            assert_eq!(a.source, b.source);
            assert_eq!(a.filename, b.filename);
            assert_eq!(a.priority, b.priority);
            assert_eq!(a.flags, b.flags);
            assert_eq!(a.target_id, b.target_id);
            for i in 0..3 {
                assert_eq!(a.min[i].to_bits(), b.min[i].to_bits());
                assert_eq!(a.max[i].to_bits(), b.max[i].to_bits());
            }
        }
    }

    /// The direct path refuses a visual box transform exactly as the legacy `AreaIndex::from_assembly` path: null is
    /// `Invalid("visual box without transform")`, an incomplete or mistyped record is the typed reader's
    /// `Error::Json("assembly", ..)` with the same serde message, and a rotation is `Invalid("rotated visual box")`.
    #[test]
    fn piece_env_direct_refuses_visual_box_transforms_like_legacy() {
        fn kind(e: &Error) -> String {
            match e {
                Error::Invalid(r) => format!("invalid {r}"),
                // Only the slice reader reports a line and column; the message before it is the same.
                Error::Json(label, e) => format!("json {label} {}", e.to_string().split(" at line ").next().unwrap_or_default()),
                Error::Io(label, _) => format!("io {label}"),
            }
        }
        let preset = "data/hd/env/preset/act4/lava/warpmesa.json";
        let lava_biome = "data/hd/env/biome/act4_lava.json";
        let unit = json!({"x": 1.0, "y": 1.0, "z": 1.0});
        let zero = json!({"x": 0.0, "y": 0.0, "z": 0.0});
        let still = json!({"x": 0.0, "y": 0.0, "z": 0.0, "w": 1.0});
        let cases = [
            (Value::Null, "invalid visual box without transform"),
            (json!({}), "json assembly missing field `position`"),
            (json!("box"), "json assembly invalid type: string \"box\", expected struct T"),
            (json!({"position": zero, "orientation": still}), "json assembly missing field `scale`"),
            (json!({"position": {"x": "0", "y": 0.0, "z": 0.0}, "orientation": still, "scale": unit}), "json assembly invalid type: string \"0\", expected f32"),
            (json!({"position": zero, "orientation": {"x": 0.0, "y": 0.7071, "z": 0.0, "w": 0.7071}, "scale": unit}), "invalid rotated visual box"),
        ];
        for (transform, want) in cases {
            let fixture = json!({
                "biomes": [{"source": preset, "biomeFilename": lava_biome, "perTileBiomeOverrides": []}],
                "entities": [{
                    "entity": "vbox", "id": 1, "source": preset, "offsetWorld": [0, 0, 0],
                    "placement": {"kind": "preset", "cell": [0, 0]},
                    "transformChain": [{"source": preset, "transform": transform}],
                    "components": [{"type": "VisualDataBoxDefinitionComponent", "filename": lava_biome,
                        "min": {"x": -1.0, "y": -1.0, "z": -1.0}, "max": {"x": 1.0, "y": 1.0, "z": 1.0}}]
                }],
            });
            let asm = AssembledPiece::from_json(&fixture).unwrap();
            let legacy = PieceEnvironment::from_piece_in_cell_with(0, &asm, 3, 107, None, Some([128, 128]), false).map(|_| ()).unwrap_err();
            let direct = PieceEnvironment::from_piece_in_cell_direct(0, &asm, 3, 107, None, Some([128, 128])).map(|_| ()).unwrap_err();
            assert_eq!(kind(&legacy), want, "legacy {transform}");
            assert_eq!(kind(&direct), want, "direct {transform}");
        }
    }
}
