//! 908 step G: ground surface (BMGND) per piece.
//!
//! Port of the project's Python region-5 ground generator, including its
//! physics floor parser, scene transforms and terrain classification.
//! Input is an assembly manifest
//! (`assemble(...)` output, e.g. [`PieceRecord::assembly`]); output is the
//! triangle soup the Python wrote to `terrain/ground-surface.bin`:
//!
//! `b"BMGND152"`, u32 triangle count, u32 physics triangle count, then
//! `count x 3 vertices x xyz` little-endian f32.
//!
//! Order (as in Python): first every floor-tagged physics triangle in entity
//! order (first occurrence of each `(file, world)` pair, file triangle order),
//! then every TerrainMaterial triangle in placement order followed by
//! `roomGround` order (part order, source triangle order). Triangles whose XZ
//! projection has `|cross| <= 1e-7` are dropped in both groups.
//!
//! Original: `.physics` static triangle sections, `PhysicsBodyDefinitionComponent`
//! data (filter, bodytype, fixtures), model meshes, material techniques and the
//! HD transform chains in the assembly.
//! AUTHORED (from_window_sources host adapter rules, retained unchanged): the preset anchor
//! translation (`bank45/shore27/anchor-proof.json`, added to `preset` placements
//! only), flat `roomGround` fixtures, the floor-before-terrain ordering used by
//! the host's "highest floor, terrain fallback" lookup, the 1e-7 degenerate
//! filter, and the importer first-part rule (see [`model`]).
//! UNRESOLVED (as in Python): native floor selection/collision policy; scene
//! computes a normal matrix inverse per placement, which is not needed here and
//! is not reproduced (a singular placement matrix does not fail).
mod model;
mod physics;

pub use model::{ModelGround, TerrainPart};
pub use physics::PhysicsMesh;

use super::assembled::{AssembledPiece, Link, Offset};
use super::world::PieceRecord;
use d2r_assets::source::AssetSource;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

pub const MAGIC: &[u8; 8] = b"BMGND152";

#[derive(Debug, Clone)]
pub struct GroundError(pub String);
impl std::fmt::Display for GroundError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for GroundError {}
pub type Result<T> = std::result::Result<T, GroundError>;

/// Horizontal displacement per unit of height along the original unit ground
/// ray. Its two symmetric endpoints use offsets 612.37244 HD and 499.99994 HD.
pub const UNIT_GROUND_SHEAR: f64 = 612.37244_f32 as f64 / 499.99994_f32 as f64;
fn err<T>(m: impl Into<String>) -> Result<T> {
    Err(GroundError(m.into()))
}

type Mat = [[f64; 4]; 4];

/// Immutable inputs and caches shared by every producer thread.
pub struct GroundShared {
    /// AUTHORED preset anchor (xyz), added to `preset` placements.
    pub anchor: [f64; 3],
    models: Mutex<HashMap<String, Arc<ModelGround>>>,
    physics: Mutex<HashMap<String, Arc<PhysicsMesh>>>,
}

impl GroundShared {
    pub fn new(anchor: [f64; 3]) -> Self {
        Self { anchor, models: Mutex::default(), physics: Mutex::default() }
    }
    /// Anchor from `artifacts/developer-update43/bank45/shore27/anchor-proof.json`
    /// (`anchor[:3]`), the file both Python scripts read.
    pub fn load(repo: &std::path::Path) -> Result<Self> {
        // arrow GameFiles: the AUTHORED preset anchor constant, no repository proof file.
        if d2r_assets::gamefiles::active().is_some() {
            return Ok(Self::new(super::window_packets::PRESET_ANCHOR));
        }
        let p = repo.join("artifacts/developer-update43/bank45/shore27/anchor-proof.json");
        let bytes = std::fs::read(&p).map_err(|e| GroundError(format!("{}: {e}", p.display())))?;
        Self::from_anchor_json(&bytes)
    }
    pub fn from_anchor_json(bytes: &[u8]) -> Result<Self> {
        let v: Value = serde_json::from_slice(bytes).map_err(|e| GroundError(e.to_string()))?;
        let a = v["anchor"].as_array().filter(|a| a.len() >= 3).ok_or_else(|| GroundError("anchor".into()))?;
        let f = |i: usize| a[i].as_f64().ok_or_else(|| GroundError("anchor number".into()));
        Ok(Self::new([f(0)?, f(1)?, f(2)?]))
    }
    fn model(&self, name: &str, source: &mut dyn AssetSource) -> Result<Arc<ModelGround>> {
        if let Some(m) = self.models.lock().unwrap().get(name) {
            return Ok(m.clone());
        }
        let a = source.read(name).map_err(|e| GroundError(format!("{name}: {e}")))?;
        let m = Arc::new(model::read(a.bytes()).map_err(|e| GroundError(format!("{name}: {e}")))?);
        Ok(self.models.lock().unwrap().entry(name.to_string()).or_insert(m).clone())
    }
    fn physics(&self, name: &str, source: &mut dyn AssetSource) -> Result<Arc<PhysicsMesh>> {
        if let Some(m) = self.physics.lock().unwrap().get(name) {
            return Ok(m.clone());
        }
        let a = source.read(name).map_err(|e| GroundError(format!("{name}: {e}")))?;
        let m = Arc::new(physics::parse(a.bytes()).map_err(|e| GroundError(format!("{name}: {e}")))?);
        Ok(self.physics.lock().unwrap().entry(name.to_string()).or_insert(m).clone())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReceiptKind {
    Physics,
    Terrain,
    RoomGround,
}

/// Contiguous triangle range contributed by one source instance.
#[derive(Debug, Clone)]
pub struct GroundReceipt {
    pub kind: ReceiptKind,
    pub source: String,
    /// Entity index (physics), placement index (terrain) or roomGround index.
    pub record: usize,
    /// Assembly provenance: entity/placement `placement`, or roomGround `cell`.
    pub provenance: Value,
    pub first: usize,
    pub count: usize,
}

#[derive(Debug, Clone, Default)]
pub struct GroundSurface {
    pub triangles: Vec<[[f32; 3]; 3]>,
    pub physics_triangles: usize,
    pub receipts: Vec<GroundReceipt>,
    /// Floor fixtures the Python reader rejects (non-static, non-file shape, bone-bound).
    pub unsupported_fixtures: usize,
}

impl GroundSurface {
    /// BMGND bytes in the original Python ground generator's output order.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16 + self.triangles.len() * 36);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&(self.triangles.len() as u32).to_le_bytes());
        out.extend_from_slice(&(self.physics_triangles as u32).to_le_bytes());
        for t in &self.triangles {
            for v in t {
                for x in v {
                    out.extend_from_slice(&x.to_le_bytes());
                }
            }
        }
        out
    }
}

/// Parse BMGND bytes into (triangles, physics triangle count).
pub fn parse_bytes(raw: &[u8]) -> Result<(Vec<[[f32; 3]; 3]>, usize)> {
    if raw.len() < 16 || &raw[..8] != MAGIC {
        return err("not BMGND");
    }
    let n = u32::from_le_bytes(raw[8..12].try_into().unwrap()) as usize;
    let p = u32::from_le_bytes(raw[12..16].try_into().unwrap()) as usize;
    if raw.len() != 16 + n * 36 || p > n {
        return err("BMGND length");
    }
    let f = |at: usize| f32::from_le_bytes(raw[at..at + 4].try_into().unwrap());
    let tris = (0..n)
        .map(|i| std::array::from_fn(|v| std::array::from_fn(|k| f(16 + i * 36 + v * 12 + k * 4))))
        .collect();
    Ok((tris, p))
}

/// scene `world`: product of the reversed transform chain, `+ offsetWorld`,
/// `+ anchor` for preset placements.
fn chain_world(chain: &[Link], offset: &Offset, preset: bool, anchor: &[f64; 3]) -> Result<Mat> {
    let mut w = crate::terrain::chain_world(chain).map_err(|e| GroundError(format!("transform: {e}")))?;
    let off = offset.f64s().ok_or_else(|| GroundError("three vector".into()))?;
    for k in 0..3 {
        w[3][k] += off[k];
    }
    if preset {
        for k in 0..3 {
            w[3][k] += anchor[k];
        }
    }
    Ok(w)
}

/// Exact planar world transform used by an authored static floor fixture.
pub fn planar_fixture_transform(entity: &super::assembled::Entity, anchor: [f64; 3]) -> Result<[[f64; 4]; 4]> {
    chain_world(&entity.row.chain, &entity.offset, entity.placement.is_preset(), &anchor)
}

fn vec3(v: &Value) -> Result<[f64; 3]> {
    let a = v.as_array().filter(|a| a.len() == 3).ok_or_else(|| GroundError("three vector".into()))?;
    let f = |i: usize| a[i].as_f64().ok_or_else(|| GroundError("vector number".into()));
    Ok([f(0)?, f(1)?, f(2)?])
}

/// numpy `p @ world[:3,:3] + world[3,:3]` in float64.
#[inline]
fn apply(p: [f32; 3], m: &Mat) -> [f64; 3] {
    let p = [p[0] as f64, p[1] as f64, p[2] as f64];
    let mut q = [0.0f64; 3];
    for (j, out) in q.iter_mut().enumerate() {
        let mut s = 0.0;
        for k in 0..3 {
            s += p[k] * m[k][j];
        }
        *out = s + m[3][j];
    }
    q
}

/// Append the non-degenerate triangles (XZ cross > 1e-7, float64) as f32.
fn emit(out: &mut Vec<[[f32; 3]; 3]>, verts: &[[f64; 3]], tris: impl Iterator<Item = [u32; 3]>) -> Result<usize> {
    let before = out.len();
    for t in tris {
        let [a, b, c] = t.map(|i| verts.get(i as usize).copied());
        let (Some(a), Some(b), Some(c)) = (a, b, c) else { return err("triangle index out of range") };
        let (ux, uz) = (b[0] - a[0], b[2] - a[2]);
        let (vx, vz) = (c[0] - a[0], c[2] - a[2]);
        if (ux * vz - uz * vx).abs() > 1e-7 {
            out.push([a, b, c].map(|v| v.map(|x| x as f32)));
        }
    }
    Ok(out.len() - before)
}

/// Ground surface of a JSON assembly manifest (one piece or a whole region):
/// [`ground_piece`] of its consumer view.
pub fn ground_surface(assembly: &Value, shared: &GroundShared, source: &mut dyn AssetSource) -> Result<GroundSurface> {
    ground_piece(&AssembledPiece::from_json(assembly).map_err(GroundError)?, shared, source)
}

/// Ground surface of a typed assembly (one piece or a whole region).
/// Deterministic; callable concurrently with one `source` per thread.
pub fn ground_piece(assembly: &AssembledPiece, shared: &GroundShared, source: &mut dyn AssetSource) -> Result<GroundSurface> {
    let mut s = floor_physics(assembly, shared, source, 0.0)?;
    let mut verts = Vec::new();
    // --- scene.scene terrain surfaces (placements, then roomGround) ---
    for (pi, p) in assembly.placements.iter().enumerate() {
        let name = &*p.row.resolved_model;
        let mask = p.row.visible_layers().ok_or_else(|| GroundError("visibleLayers".into()))?;
        let model = shared.model(name, source)?;
        if model.parts.is_empty() {
            continue;
        }
        let world = chain_world(&p.row.chain, &p.offset, p.placement.is_preset(), &shared.anchor)?;
        terrain_parts(&mut s, &model, &world, mask, ReceiptKind::Terrain, name, pi, p.placement.value.clone(), &mut verts)?;
    }
    for (ri, g) in assembly.room_ground.iter().enumerate() {
        let name = g["model"].as_str().ok_or_else(|| GroundError("roomGround model".into()))?;
        let scale = vec3(&g["scale"])?;
        let off = vec3(&g["offsetWorld"])?;
        let mut world = crate::terrain::identity();
        for k in 0..3 {
            world[k][k] = scale[k];
            world[3][k] = off[k];
        }
        let model = shared.model(name, source)?;
        terrain_parts(&mut s, &model, &world, u32::MAX as u64, ReceiptKind::RoomGround, name, ri, g["cell"].clone(), &mut verts)?;
    }
    Ok(s)
}

/// Static floor fixtures in the planar coordinates used by unit paths. Keep
/// faces parallel to the world Y axis when the oblique ground ray can hit them.
pub fn unit_floor_physics(assembly: &AssembledPiece, shared: &GroundShared, source: &mut dyn AssetSource) -> Result<GroundSurface> {
    floor_physics(assembly, shared, source, UNIT_GROUND_SHEAR)
}

/// The static floor fixtures alone, unsheared (the physics prefix of [`ground_piece`]), for hosts
/// that sample their floor at planar x/z (the world host's bridge decks).
pub fn planar_floor_physics(assembly: &AssembledPiece, shared: &GroundShared, source: &mut dyn AssetSource) -> Result<GroundSurface> {
    floor_physics(assembly, shared, source, 0.0)
}

fn floor_physics(assembly: &AssembledPiece, shared: &GroundShared, source: &mut dyn AssetSource, shear: f64) -> Result<GroundSurface> {
    let mut s = GroundSurface::default();
    // --- physics_floor.prepare ---
    let mut seen: HashSet<(String, [u64; 16])> = HashSet::new();
    let mut entries: Vec<(String, Mat, usize)> = Vec::new();
    let empty = Vec::new();
    for (ei, e) in assembly.entities.iter().enumerate() {
        for body in e.row.components.iter() {
            if body["type"] != "PhysicsBodyDefinitionComponent" || body["filter"] != "floor" {
                continue;
            }
            for fixture in body["fixturedefs"].as_array().unwrap_or(&empty) {
                let shape = &fixture["shapetype"];
                let bone = fixture.get("boneindex").map_or(Some(-1), Value::as_i64);
                if body["bodytype"] != "static" || shape["type"] != "PhysicsFileDefinition" || bone != Some(-1) {
                    s.unsupported_fixtures += 1;
                    continue;
                }
                let name = shape["filename"].as_str().ok_or_else(|| GroundError("physics filename".into()))?.to_lowercase();
                let world = chain_world(&e.row.chain, &e.offset, e.placement.is_preset(), &shared.anchor)?;
                let mut bits = [0u64; 16];
                for (i, b) in bits.iter_mut().enumerate() {
                    *b = world[i / 4][i % 4].to_bits();
                }
                if seen.insert((name.clone(), bits)) {
                    entries.push((name, world, ei));
                }
            }
        }
    }
    let mut verts = Vec::new();
    for (name, world, ei) in &entries {
        let mesh = shared.physics(name, source)?;
        verts.clear();
        verts.extend(mesh.vertices.iter().map(|p| {
            let [x, y, z] = apply(*p, world);
            if shear == 0.0 { [x, y, z] } else { [x - shear * y, y, z - shear * y] }
        }));
        let first = s.triangles.len();
        let count = emit(&mut s.triangles, &verts, mesh.triangles.iter().copied())?;
        s.receipts.push(GroundReceipt {
            kind: ReceiptKind::Physics,
            source: name.clone(),
            record: *ei,
            provenance: assembly.entities[*ei].placement.value.clone(),
            first,
            count,
        });
    }
    s.physics_triangles = s.triangles.len();
    Ok(s)
}

#[allow(clippy::too_many_arguments)]
fn terrain_parts(
    s: &mut GroundSurface,
    model: &ModelGround,
    world: &Mat,
    mask: u64,
    kind: ReceiptKind,
    name: &str,
    record: usize,
    provenance: Value,
    verts: &mut Vec<[f64; 3]>,
) -> Result<()> {
    for part in &model.parts {
        if mask & part.render_layer as u64 == 0 {
            continue;
        }
        verts.clear();
        verts.extend(part.positions.iter().map(|p| apply(*p, world)));
        let first = s.triangles.len();
        let tris = part.indices.chunks_exact(3).map(|t| [t[0], t[1], t[2]]);
        let count = emit(&mut s.triangles, verts, tris)?;
        s.receipts.push(GroundReceipt {
            kind,
            source: name.to_string(),
            record,
            provenance: provenance.clone(),
            first,
            count,
        });
    }
    Ok(())
}

/// Ground surface of one produced piece (its region-coordinate assembly).
pub fn piece_ground(rec: &PieceRecord, shared: &GroundShared, source: &mut dyn AssetSource) -> Result<GroundSurface> {
    let a = rec.assembly.as_ref().ok_or_else(|| GroundError(format!("piece {}: no assembly", rec.index)))?;
    ground_piece(a, shared, source)
}
