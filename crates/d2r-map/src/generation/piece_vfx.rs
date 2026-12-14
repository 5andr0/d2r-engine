//! 908 per-piece map VFX (`VfxDefinitionComponent`) placements for generated windows.
//!
//! Decodes each piece assembly ([`super::world::PieceRecord::assembly`], the Rust
//! [`super::assembly::assemble`] output of `join_piece(layout, i)` at origin tile
//! `[1024,1024]`) with the unchanged 887 decoder [`crate::map_vfx::decode_assembly`],
//! and indexes the placements by the unchanged 887 window rule
//! ([`crate::map_vfx::owner_window`], `floor(offsetWorld/160)*16`). Window keys are
//! unbounded (negative X allowed: `floor`, not truncation, matching
//! [`super::world::window_piece`]'s `div_euclid`).
//!
//! * [`PieceVfx::from_assembly`] / [`PieceVfx::from_record`]: one piece, immutable,
//!   shareable through `Arc` between producer threads.
//! * [`window_placements`]: one window from the pieces that may own it
//!   ([`window_pieces`]: the window's piece and both neighbours).
//! * [`build_window_vfx`]: an 887 [`WindowVfx`] index over generated windows, the type
//!   the renderer already consumes.
//!
//! Equality: for pieces 0..4 the merged placements equal `decode_assembly` /
//! `WindowVfx::build` over from_window_sources region-5 `assembly.json` (test
//! `generation_piece_vfx`).
//!
//! Frame and anchor convention (evidence: `shared-placement15/RESULT.md`,
//! `bank45/shore27/anchor-proof.json`): placements are in the region frame C whose
//! origin is origin tile `[1024,1024]`. The joined piece origin (`640*i` HD along x)
//! is already inside `offsetWorld` (presets `80*cell`, clusters
//! `10*(room+tile-1024)`, both translated by [`super::assembly::join_piece`]), and the
//! preset anchor (the original placement routine's constant offset for preset tile
//! `(0,0)`, `anchor[:3]`) is added exactly once to `preset` rows, independent of the
//! piece index and its sign. The placement15 host frame `T = (10240,0,10240)` is NOT
//! applied here (host construction, not an original-game binding). A piece joined at
//! a negative index therefore differs from the same layout at index 0 only by the
//! x translation `640*i` and window key `64*i` (tested for i = -1 and -3).
//!
//! AUTHORED (908 adapter rules, same as region assembly order and the stamps stage):
//! merged encounter order = `preset` placements of the given pieces in ascending piece
//! order, then all other (`cluster`) placements in ascending piece order; this is the
//! order the joined region assembly produces (tiles loop, then substitutions loop).
//! [`build_window_vfx`] fills `assembly_sha256` with an AUTHORED identity: sha256 of
//! the lines `"{piece}:{vfx_rows_sha256}\n"` of the contributing pieces (not the
//! sha256 of any assembly file).
//!
//! UNRESOLVED: whether a cluster placement can be owned by a window of a neighbouring
//! piece (`room+tile` outside the piece). Observed zero for pieces 0..4; consumers must
//! pass neighbours to [`window_placements`] so such a spill would still be merged.
//! No spawn, visibility, readiness or GPU policy is conferred (same as 887).

use super::assembled::{AssembledPiece, Entity};
use super::world::{PIECE_TILES, PieceRecord};
use crate::map_vfx::{self, VfxPlacement, WindowKey, WindowVfx};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub use crate::map_vfx::{Error, Result};

fn bad(s: impl Into<String>) -> Error {
    Error::Invalid(s.into())
}

/// One decoded placement and whether it comes from a `preset` row (merge rank 0).
#[derive(Clone, Debug, PartialEq)]
pub struct PiecePlacement {
    pub preset: bool,
    pub vfx: VfxPlacement,
}

/// Immutable map VFX placements of one generated piece.
#[derive(Clone, Debug, PartialEq)]
pub struct PieceVfx {
    pub piece: i64,
    /// Placements in assembly entity order (one per `VfxDefinitionComponent`).
    pub placements: Vec<PiecePlacement>,
    /// sha256 of the compact JSON array of the piece's VFX entity rows (as given).
    pub vfx_rows_sha256: String,
}

/// Direct `&[Entity]` VFX decoder caching `chain_world` by `Arc<EntityRow>` pointer
/// (avoids `Entity::to_value` JSON cloning and 11,634× redundant matrix compositions on Act IV `107+108`;
/// `from_piece_runtime` also skips the unused `serde_json::to_vec` + SHA-256 of the VFX rows).
/// `D2R_PIECE_VFX_FAST=0`: legacy JSON round-trip decoder.
pub fn piece_vfx_fast_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| piece_vfx_fast_for(std::env::var("D2R_PIECE_VFX_FAST").ok().as_deref()))
}

fn piece_vfx_fast_for(v: Option<&str>) -> bool {
    !v.is_some_and(|s| s.trim() == "0")
}

impl PieceVfx {
    /// Decode the VFX entities of a JSON piece assembly manifest: [`Self::from_piece`]
    /// of its consumer view.
    pub fn from_assembly(piece: i64, assembly: &Value, anchor: [f64; 3]) -> Result<Self> {
        assembly["entities"].as_array().ok_or_else(|| bad("assembly entities"))?;
        Self::from_piece(piece, &AssembledPiece::from_json(assembly).map_err(bad)?, anchor)
    }

    /// Decode the VFX entities of one piece assembly (region coordinates).
    /// `anchor` is `anchor-proof.json` `anchor[:3]`, the value the region path uses.
    pub fn from_piece(piece: i64, assembly: &AssembledPiece, anchor: [f64; 3]) -> Result<Self> {
        Self::from_piece_with(piece, assembly, anchor, piece_vfx_fast_on(), true)
    }

    /// Runtime path for `PieceScene` (never reads `vfx_rows_sha256`; skips
    /// serialising and hashing 11,634 VFX entity JSON trees on Act IV `107+108` unless
    /// `D2R_PIECE_VFX_FAST=0`).
    pub fn from_piece_runtime(piece: i64, assembly: &AssembledPiece, anchor: [f64; 3]) -> Result<Self> {
        let fast = piece_vfx_fast_on();
        Self::from_piece_with(piece, assembly, anchor, fast, !fast)
    }

    fn from_piece_with(piece: i64, assembly: &AssembledPiece, anchor: [f64; 3], fast: bool, compute_sha: bool) -> Result<Self> {
        let is_vfx = |c: &Value| c["type"] == "VfxDefinitionComponent";
        if fast {
            if assembly.entities.len() > 1_000_000 {
                return Err(bad("entity count"));
            }
            struct CachedRow {
                vfx: Vec<(String, bool)>,
                chain_world: Option<crate::terrain::Mat>,
                entity: String,
                id: u64,
                source: String,
            }
            let use_flags = super::assembled::entity_flags_fast_on();
            let mut row_cache: super::assembled::PtrHashMap<usize, Option<CachedRow>> = Default::default();
            let mut placements = Vec::new();
            let mut sha_rows: Vec<Value> = Vec::new();
            for e in &assembly.entities {
                if use_flags && (e.row.flags & super::assembled::ROW_HAS_VFX) == 0 {
                    continue;
                }
                let row_ptr = std::sync::Arc::as_ptr(&e.row) as usize;
                let cached = match row_cache.entry(row_ptr) {
                    std::collections::hash_map::Entry::Occupied(o) => o.into_mut(),
                    std::collections::hash_map::Entry::Vacant(v) => {
                        let mut vfx = Vec::new();
                        for c in e.row.components.iter().filter(|c| is_vfx(c)) {
                            let filename = c["filename"].as_str().ok_or_else(|| bad("vfx filename"))?;
                            if filename.is_empty() || !filename.to_ascii_lowercase().ends_with(".particles") {
                                return Err(bad("vfx filename is not an original .particles container"));
                            }
                            vfx.push((filename.to_owned(), c["hardKillOnDestroy"].as_bool().unwrap_or(false)));
                        }
                        if vfx.is_empty() {
                            v.insert(None)
                        } else {
                            let chain = &e.row.chain;
                            if chain.is_empty() || chain.len() > 128 {
                                return Err(bad("transform chain length"));
                            }
                            let chain_world = crate::terrain::chain_world(&chain[..])?;
                            v.insert(Some(CachedRow {
                                vfx,
                                chain_world: Some(chain_world),
                                entity: e.row.entity.as_str().unwrap_or_default().to_owned(),
                                id: e.row.id.as_u64().unwrap_or(0),
                                source: e.row.source.to_string(),
                            }))
                        }
                    }
                };
                let Some(cr) = cached.as_ref() else { continue };
                if compute_sha {
                    sha_rows.push(e.to_value());
                }
                let offset = e.offset.f64s().ok_or_else(|| bad("offsetWorld"))?;
                if !offset.iter().all(|x| x.is_finite()) {
                    return Err(bad("offset not a finite number"));
                }
                let kind = &e.placement.value["kind"];
                if !(kind.is_null() || kind.is_string()) {
                    return Err(bad("placement kind"));
                }
                let is_preset = kind == "preset";
                let mut world = cr.chain_world.unwrap();
                for k in 0..3 {
                    world[3][k] += offset[k];
                }
                if is_preset {
                    for k in 0..3 {
                        world[3][k] += anchor[k];
                    }
                }
                if !world.iter().flatten().all(|v| v.is_finite()) {
                    return Err(bad("non-finite composed world"));
                }
                let window = map_vfx::owner_window(offset);
                for (filename, hard_kill_on_destroy) in &cr.vfx {
                    placements.push(PiecePlacement {
                        preset: is_preset,
                        vfx: VfxPlacement {
                            window,
                            entity: cr.entity.clone(),
                            id: cr.id,
                            source: cr.source.clone(),
                            filename: filename.clone(),
                            hard_kill_on_destroy: *hard_kill_on_destroy,
                            world,
                        },
                    });
                }
            }
            let vfx_rows_sha256 = if compute_sha {
                hex(&Sha256::digest(serde_json::to_vec(&sha_rows).map_err(|e| bad(e.to_string()))?))
            } else {
                String::new()
            };
            return Ok(Self { piece, placements, vfx_rows_sha256 });
        }
        let rows: Vec<Value> =
            assembly.entities.iter().filter(|e| e.row.components.iter().any(is_vfx)).map(Entity::to_value).collect();
        // Per decoded placement (one per VFX component, decoder order): preset flag.
        let mut preset = Vec::new();
        for e in &rows {
            let n = e["components"].as_array().map_or(0, |cs| cs.iter().filter(|c| is_vfx(c)).count());
            preset.extend(std::iter::repeat_n(e["placement"]["kind"] == "preset", n));
        }
        let subset = serde_json::json!({ "entities": rows });
        let decoded = map_vfx::decode_assembly(&subset, anchor)?;
        if decoded.len() != preset.len() {
            return Err(bad("decoded placement count"));
        }
        let vfx_rows_sha256 = hex(&Sha256::digest(serde_json::to_vec(&subset["entities"]).map_err(|e| bad(e.to_string()))?));
        Ok(Self {
            piece,
            placements: preset.into_iter().zip(decoded).map(|(preset, vfx)| PiecePlacement { preset, vfx }).collect(),
            vfx_rows_sha256,
        })
    }

    /// Decode a produced piece; its assembly must be present.
    pub fn from_record(rec: &PieceRecord, anchor: [f64; 3]) -> Result<Self> {
        let a = rec.assembly.as_ref().ok_or_else(|| bad(format!("piece {} has no assembly", rec.index)))?;
        Self::from_piece(rec.index, a, anchor)
    }

    /// Windows that own at least one placement of this piece.
    pub fn windows(&self) -> BTreeSet<WindowKey> {
        self.placements.iter().map(|p| p.vfx.window).collect()
    }

    /// Owned windows whose x key lies outside this piece's 64-tile strip.
    pub fn spill_windows(&self) -> BTreeSet<WindowKey> {
        self.windows().into_iter().filter(|w| (w.0 as i64).div_euclid(PIECE_TILES) != self.piece).collect()
    }
}

/// Pieces that may own window `key`: its own piece and both neighbours.
pub fn window_pieces(key: WindowKey) -> [i64; 3] {
    if super::world::plan_tiles().is_some() {
        // Placement plan: piece 0 is the whole plan, its neighbours are empty.
        return [-1, 0, 1];
    }
    let p = (key.0 as i64).div_euclid(PIECE_TILES);
    [p - 1, p, p + 1]
}

fn ordered<'a>(pieces: &[&'a PieceVfx]) -> Vec<&'a PieceVfx> {
    let mut v = pieces.to_vec();
    v.sort_by_key(|p| p.piece);
    v.dedup_by_key(|p| p.piece);
    v
}

/// Placements owned by `window`, merged from `pieces` (any order; duplicates by
/// index ignored) in the AUTHORED region order: presets by piece, then clusters.
pub fn window_placements(window: WindowKey, pieces: &[&PieceVfx]) -> Vec<VfxPlacement> {
    let pieces = ordered(pieces);
    let mut out = Vec::new();
    for rank in [true, false] {
        for p in &pieces {
            out.extend(p.placements.iter().filter(|x| x.preset == rank && x.vfx.window == window).map(|x| x.vfx.clone()));
        }
    }
    out
}

/// All placements of `pieces` in the merged region order (the order
/// `decode_assembly` returns for the joined region assembly of those pieces).
pub fn merged_placements(pieces: &[&PieceVfx]) -> Vec<VfxPlacement> {
    let pieces = ordered(pieces);
    let mut out = Vec::new();
    for rank in [true, false] {
        for p in &pieces {
            out.extend(p.placements.iter().filter(|x| x.preset == rank).map(|x| x.vfx.clone()));
        }
    }
    out
}

/// 887 [`WindowVfx`] index of `windows` from the given pieces (equal to
/// `WindowVfx::build` over the joined region assembly of the same pieces, except
/// `assembly_sha256`, which is the AUTHORED piece identity described above).
pub fn build_window_vfx(pieces: &[&PieceVfx], windows: &[WindowKey]) -> WindowVfx {
    let pieces = ordered(pieces);
    let mut index = WindowVfx::default();
    for w in windows {
        index.windows.entry(*w).or_default();
    }
    for p in merged_placements(&pieces) {
        if let Some(rows) = index.windows.get_mut(&p.window) {
            rows.push(p);
        }
    }
    let mut h = Sha256::new();
    for p in &pieces {
        h.update(format!("{}:{}\n", p.piece, p.vfx_rows_sha256).as_bytes());
    }
    index.assembly_sha256 = hex(&h.finalize());
    index
}

/// Per-window counts (diagnostics).
pub fn window_counts(index: &WindowVfx) -> BTreeMap<String, usize> {
    index.windows.iter().map(|(k, v)| (map_vfx::window_name(*k), v.len())).collect()
}

/// Window name `"X-Z"` with negative X allowed (`"-112-0"`): splits at the last `-`.
/// (`map_vfx::parse_window` splits at the first `-` and rejects negative X; Z is
/// never negative inside the authored corridor, so `"X--16"` is also accepted here.)
pub fn parse_window_key(name: &str) -> Result<WindowKey> {
    let (x, z) = match name.rsplit_once('-') {
        Some(("", _)) => return Err(bad(format!("window name {name}"))),
        Some((x, z)) if x.ends_with('-') => (x.strip_suffix('-').unwrap_or(x), format!("-{z}")),
        Some((x, z)) => (x, z.to_owned()),
        None => return Err(bad(format!("window name {name}"))),
    };
    Ok((x.parse().map_err(|_| bad("window x"))?, z.parse().map_err(|_| bad("window z"))?))
}

/// `anchor[:3]` of `bank45/shore27/anchor-proof.json` (the region path's anchor).
pub fn anchor_from_proof_json(bytes: &[u8]) -> Result<[f64; 3]> {
    let v: Value = serde_json::from_slice(bytes).map_err(|e| bad(e.to_string()))?;
    let a = v["anchor"].as_array().filter(|a| a.len() >= 3).ok_or_else(|| bad("anchor"))?;
    let f = |i: usize| a[i].as_f64().filter(|x| x.is_finite()).ok_or_else(|| bad("anchor number"));
    Ok([f(0)?, f(1)?, f(2)?])
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn ent(kind: &str, off: [f64; 3], file: &str) -> Value {
        json!({"entity":"fx","id":1,"source":"s.json","offsetWorld":off,"placement":{"kind":kind},
               "transformChain":[{"transform":null}],
               "components":[{"type":"VfxDefinitionComponent","filename":file}]})
    }
    #[test]
    fn negative_windows_and_region_order() {
        let a = json!({"entities":[
            ent("preset", [-80.0, 0.0, 10.0], "a.particles"),
            json!({"entity":"m","components":[{"type":"ModelDefinitionComponent"}]}),
            ent("cluster", [-650.0, 0.0, 170.0], "b.particles")]});
        let b = json!({"entities":[ent("preset", [0.0, 0.0, 0.0], "c.particles"), ent("cluster", [5.0, 0.0, 0.0], "d.particles")]});
        let pa = PieceVfx::from_assembly(-1, &a, [1.0, 0.0, 1.0]).unwrap();
        let pb = PieceVfx::from_assembly(0, &b, [1.0, 0.0, 1.0]).unwrap();
        assert_eq!(pa.placements[0].vfx.window, (-16, 0));
        assert_eq!(pa.placements[0].vfx.position(), [-79.0, 0.0, 11.0]);
        assert_eq!(pa.placements[1].vfx.window, (-80, 16));
        assert_eq!(pa.spill_windows(), [(-80, 16)].into_iter().collect());
        assert_eq!(window_pieces((-16, 0)), [-2, -1, 0]);
        let files: Vec<String> = merged_placements(&[&pb, &pa]).into_iter().map(|p| p.filename).collect();
        assert_eq!(files, ["a.particles", "c.particles", "b.particles", "d.particles"]);
        let idx = build_window_vfx(&[&pa, &pb], &[(-16, 0), (0, 0), (-80, 16)]);
        assert_eq!(idx.total(), 4);
        assert_eq!(window_placements((0, 0), &[&pa, &pb, &pb]).len(), 2);
    }
    #[test]
    fn window_names_with_negative_x() {
        for k in [(-112, 0), (224, 16), (-16, 48), (0, 0), (-5, -16)] {
            assert_eq!(parse_window_key(&map_vfx::window_name(k)).unwrap(), k);
        }
        for bad in ["-112", "12-", "x-1", ""] {
            assert!(parse_window_key(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn piece_vfx_fast_gate_and_matches_legacy_exact() {
        assert!(piece_vfx_fast_for(None));
        assert!(piece_vfx_fast_for(Some("1")));
        assert!(!piece_vfx_fast_for(Some("0")));
        assert!(!piece_vfx_fast_for(Some(" 0 ")));
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let tr = json!({"type":"TransformDefinitionComponent",
            "position":{"x":10.0,"y":1.5,"z":-4.0},
            "orientation":{"x":0.0,"y":s,"z":0.0,"w":s},
            "scale":{"x":1.0,"y":1.0,"z":1.0},"inheritOnlyPosition":false});
        let a = json!({"entities":[
            {"entity":"fx1","id":7,"source":"a.json","offsetWorld":[-80.0,0.0,10.0],"placement":{"kind":"preset"},
             "transformChain":[{"transform":tr}],
             "components":[
                {"type":"VfxDefinitionComponent","filename":"a.particles","hardKillOnDestroy":true},
                {"type":"ModelDefinitionComponent"},
                {"type":"VfxDefinitionComponent","filename":"b.particles","hardKillOnDestroy":false}
             ]},
            {"entity":"m","id":8,"source":"a.json","offsetWorld":[0.0,0.0,0.0],"placement":{"kind":"preset"},
             "transformChain":[{"transform":null}],
             "components":[{"type":"ModelDefinitionComponent"}]},
            {"entity":"fx2","id":9,"source":"c.json","offsetWorld":[320.0,2.0,-170.0],"placement":{"kind":"cluster"},
             "transformChain":[{"transform":null}],
             "components":[{"type":"VfxDefinitionComponent","filename":"c.particles"}]}
        ]});
        let asm = AssembledPiece::from_json(&a).unwrap();
        let anchor = [12.5, -0.25, 33.0];
        let legacy = PieceVfx::from_piece_with(0, &asm, anchor, false, true).unwrap();
        let fast_sha = PieceVfx::from_piece_with(0, &asm, anchor, true, true).unwrap();
        let fast_rt = PieceVfx::from_piece_with(0, &asm, anchor, true, false).unwrap();
        assert_eq!(legacy, fast_sha);
        assert_eq!(legacy.placements, fast_rt.placements);
        assert!(fast_rt.vfx_rows_sha256.is_empty());
    }
}
