//! Streamed-map reflective planes (893): the original `ReflectivePlanes` of the
//! region's placed models and the original per-frame plane collection that
//! feeds the PPR (projected planar reflection) constant block CB13.
//!
//! Source data: every placement model of the region assembly is read with the
//! original GR2 decoder; `Meshes[i].ExtendedData.ReflectivePlanes[j]` carries
//! `Position`, `Normal`, `Size` (f32x3 each, 36 bytes, model space).
//!
//! Collection follows the original collector: for every visible entity and every
//! source plane, the local corners `Position -/+ 0.5*Size.xz` are transformed
//! by the entity world matrix; the record origin is `Position + translation`
//! with `y + 0.15` (original constant); the record extent is the
//! world `(dx, dz)` of the two transformed corners. The basis rows are never
//! written by the collector, so every record keeps the reset basis (U = +X,
//! V = +Z, N = +Y): the source `Normal` is not consumed. A plane whose height
//! matches an existing record (absolute or relative epsilon) is merged into
//! that record's union rectangle (first height kept). At most 15 records.
//!
//! Unresolved (labelled, never substituted silently):
//! - the entity visibility helper and the entity bounds it
//!   tests; [`collect`] takes the visibility decision from the caller;
//! - the exact height epsilon constant (unknown);
//!   [`HEIGHT_EPSILON`] is only applied to the exact-equal heights that occur
//!   in the streamed region (all placements are at y = 0);
//! - the degenerate-plane branch (dx and dz below epsilon); such planes are
//!   refused as unresolved instead of collected.
use d2r_assets::gr2::{Node, Reader};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Original height bias added to every collected plane (f32 bits 0x3e19999a).
pub const HEIGHT_BIAS: f32 = f32::from_bits(0x3e19_999a);
/// Original record capacity of the PPR context.
pub const CAPACITY: usize = 15;
/// Record stride (6 rows of 16 bytes).
pub const RECORD_BYTES: usize = 96;
/// Bytes the original uploads for the context (0x5b0): 15 records, count, padding.
pub const CB13_BYTES: usize = 1456;
/// Height match tolerance used for exactly representable equal heights only.
/// The original constant is unresolved (see module docs).
pub const HEIGHT_EPSILON: f32 = 0.0;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("original decoder: {0}")]
    Asset(#[from] d2r_assets::Error),
    #[error("original model {path}: {message}")]
    Model { path: String, message: String },
    #[error("region assembly: {0}")]
    Assembly(&'static str),
    #[error("unresolved: rotated/scaled reflective-plane placement (collector proven for translation-only)")]
    UnsupportedPlacementTransform,
    #[error("unresolved: {0}")]
    Unresolved(String),
}
pub type Result<T> = std::result::Result<T, Error>;

/// One source `ReflectivePlanes` entry, model space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SourcePlane {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub size: [f32; 3],
}

fn vec3(r: &mut Reader, n: Node, key: &str) -> d2r_assets::Result<[f32; 3]> {
    let f = r.find(n, key)?;
    if f.member.array != 3 {
        return Err(d2r_assets::Error(format!("ReflectivePlanes {key} is not f32x3")));
    }
    Ok([r.number(f.clone(), 0)?, r.number(f.clone(), 1)?, r.number(f, 2)?])
}

/// Every `Meshes[i].ExtendedData.ReflectivePlanes[j]` of an original `.model`,
/// in mesh then plane order. A mesh without the field contributes nothing.
pub fn model_planes(bytes: &[u8]) -> d2r_assets::Result<Vec<SourcePlane>> {
    let mut r = Reader::new(bytes)?;
    let root = r.root();
    let f = r.find(root, "Meshes")?;
    let mut out = vec![];
    for mesh in r.array(f)? {
        if !r.has(mesh, "ExtendedData")? {
            continue;
        }
        let f = r.find(mesh, "ExtendedData")?;
        let ext = r.object(f)?;
        if !ext.data.valid() || !ext.type_ref.valid() || !r.has(ext, "ReflectivePlanes")? {
            continue;
        }
        let f = r.find(ext, "ReflectivePlanes")?;
        for p in r.array(f)? {
            out.push(SourcePlane {
                position: vec3(&mut r, p, "Position")?,
                normal: vec3(&mut r, p, "Normal")?,
                size: vec3(&mut r, p, "Size")?,
            });
        }
    }
    Ok(out)
}

/// A placed model with source planes, world transform as row-vector 4x4
/// (`p_world = p_local * M`). Only translation-only chains are admitted.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedPlanes {
    pub record: String,
    pub model: String,
    pub translation: [f32; 3],
    /// Diagonal world scale (room ground: `scale`; placements: 1).
    pub scale: [f32; 3],
    pub planes: Vec<SourcePlane>,
}

pub(crate) fn chain_translation_only(chain: &[std::sync::Arc<Value>]) -> Result<([f64; 3], bool)> {
    let get = |o: &Value, k: &str| o.get(k).and_then(Value::as_f64);
    let mut t = [0f64; 3];
    let mut translation_only = true;
    for link in chain {
        let Some(tr) = link.get("transform").filter(|t| !t.is_null()) else { continue };
        let p = tr.get("position").ok_or(Error::Assembly("transform position"))?;
        let q = tr.get("orientation").ok_or(Error::Assembly("transform orientation"))?;
        let s = tr.get("scale").ok_or(Error::Assembly("transform scale"))?;
        for (key, expected) in [("x", 0.), ("y", 0.), ("z", 0.), ("w", 1.)] {
            translation_only &= get(q, key).ok_or(Error::Assembly("orientation component"))? == expected;
        }
        for key in ["x", "y", "z"] {
            translation_only &= get(s, key).ok_or(Error::Assembly("scale component"))? == 1.;
        }
        for (i, k) in ["x", "y", "z"].iter().enumerate() {
            t[i] += get(p, k).ok_or(Error::Assembly("position component"))?;
        }
    }
    Ok((t, translation_only))
}

pub(crate) fn translation_only(v: &Value) -> Result<[f64; 3]> {
    let get = |o: &Value, k: &str| o.get(k).and_then(Value::as_f64);
    let mut t = [0f64; 3];
    let mut translation_only = true;
    let chain = v.get("transformChain").and_then(Value::as_array).ok_or(Error::Assembly("transformChain"))?;
    for link in chain {
        let Some(tr) = link.get("transform").filter(|t| !t.is_null()) else { continue };
        let p = tr.get("position").ok_or(Error::Assembly("transform position"))?;
        let q = tr.get("orientation").ok_or(Error::Assembly("transform orientation"))?;
        let s = tr.get("scale").ok_or(Error::Assembly("transform scale"))?;
        for (key, expected) in [("x", 0.), ("y", 0.), ("z", 0.), ("w", 1.)] {
            translation_only &= get(q, key).ok_or(Error::Assembly("orientation component"))? == expected;
        }
        for key in ["x", "y", "z"] {
            translation_only &= get(s, key).ok_or(Error::Assembly("scale component"))? == 1.;
        }
        for (i, k) in ["x", "y", "z"].iter().enumerate() {
            t[i] += get(p, k).ok_or(Error::Assembly("position component"))?;
        }
    }
    let o = v.get("offsetWorld").and_then(Value::as_array).ok_or(Error::Assembly("offsetWorld"))?;
    for i in 0..3 {
        t[i] += o.get(i).and_then(Value::as_f64).ok_or(Error::Assembly("offsetWorld component"))?;
    }
    if translation_only { Ok(t) } else { Err(Error::UnsupportedPlacementTransform) }
}

/// Transform horizontal rotated/scaled reflective planes (water pools, Kurast rivers,
/// Durance blood moats, Act V Ice Caves/Frozen River ice sheets, Lut Gholein/Oasis/Harem pools) into exact
/// world-space AABB `SourcePlane`s (reset basis U=+X, V=+Z, N=+Y) instead of withholding them.
/// Off: `D2R_ROTATED_PLANES=0`.
pub fn rotated_planes_on() -> bool {
    std::env::var("D2R_ROTATED_PLANES").map_or(true, |v| v.trim() != "0")
}

/// Transform `planes` by the full `transformChain` + `offsetWorld` row-vector matrix.
/// Returns `Ok(Some(world_planes))` when every source plane remains coplanar horizontal (constant world Y
/// within `1e-3`, e.g. Y-axis rotation + scale + translation); returns `Ok(None)` for tilted/non-horizontal
/// placements so callers can safely withhold them.
pub(crate) fn horizontal_world_planes(v: &Value, planes: &[SourcePlane]) -> Result<Option<Vec<SourcePlane>>> {
    let chain = v.get("transformChain").and_then(Value::as_array).ok_or(Error::Assembly("transformChain"))?;
    let o = v.get("offsetWorld").and_then(Value::as_array).ok_or(Error::Assembly("offsetWorld"))?;
    let mut off = [0.0f64; 3];
    for i in 0..3 {
        off[i] = o.get(i).and_then(Value::as_f64).ok_or(Error::Assembly("offsetWorld component"))?;
    }
    let Ok(mut world) = crate::terrain::chain_world(chain) else {
        return Ok(None);
    };
    for i in 0..3 {
        world[3][i] += off[i];
    }
    if !world.iter().flatten().all(|x| x.is_finite()) {
        return Ok(None);
    }
    let xform = |p: [f64; 3]| -> [f64; 3] {
        [
            p[0] * world[0][0] + p[1] * world[1][0] + p[2] * world[2][0] + world[3][0],
            p[0] * world[0][1] + p[1] * world[1][1] + p[2] * world[2][1] + world[3][1],
            p[0] * world[0][2] + p[1] * world[1][2] + p[2] * world[2][2] + world[3][2],
        ]
    };
    let mut out = Vec::with_capacity(planes.len());
    for s in planes {
        let hx = 0.5 * f64::from(s.size[0]);
        let hz = 0.5 * f64::from(s.size[2]);
        let px = f64::from(s.position[0]);
        let py = f64::from(s.position[1]);
        let pz = f64::from(s.position[2]);
        let cs = [
            xform([px - hx, py, pz - hz]),
            xform([px + hx, py, pz - hz]),
            xform([px - hx, py, pz + hz]),
            xform([px + hx, py, pz + hz]),
        ];
        if !cs.iter().flatten().all(|x| x.is_finite()) {
            return Ok(None);
        }
        let min_y = cs.iter().map(|c| c[1]).fold(f64::INFINITY, f64::min);
        let max_y = cs.iter().map(|c| c[1]).fold(f64::NEG_INFINITY, f64::max);
        if max_y - min_y > 1e-3 {
            return Ok(None);
        }
        let min_x = cs.iter().map(|c| c[0]).fold(f64::INFINITY, f64::min);
        let max_x = cs.iter().map(|c| c[0]).fold(f64::NEG_INFINITY, f64::max);
        let min_z = cs.iter().map(|c| c[2]).fold(f64::INFINITY, f64::min);
        let max_z = cs.iter().map(|c| c[2]).fold(f64::NEG_INFINITY, f64::max);
        let dx = max_x - min_x;
        let dz = max_z - min_z;
        if dx <= 1e-5 || dz <= 1e-5 {
            continue;
        }
        out.push(SourcePlane {
            position: [(0.5 * (min_x + max_x)) as f32, (0.5 * (min_y + max_y)) as f32, (0.5 * (min_z + max_z)) as f32],
            normal: [0., 1., 0.],
            size: [dx as f32, 0., dz as f32],
        });
    }
    if out.is_empty() { Ok(None) } else { Ok(Some(out)) }
}

/// Region census of reflective planes.
#[derive(Clone, Debug)]
pub struct PlaneCensus {
    pub assembly_sha256: [u8; 32],
    pub models: usize,
    pub instances: usize,
    /// Distinct models that carry at least one source plane.
    pub plane_models: BTreeMap<String, Vec<SourcePlane>>,
    /// Placements of those models, assembly order.
    pub placed: Vec<PlacedPlanes>,
}

impl PlaneCensus {
    /// `planes` returns the source planes of one model path (production:
    /// read original bytes and call [`model_planes`]).
    pub fn classify(assembly_bytes: &[u8], mut planes: impl FnMut(&str) -> Result<Vec<SourcePlane>>) -> Result<Self> {
        let assembly: Value = serde_json::from_slice(assembly_bytes).map_err(|_| Error::Assembly("assembly JSON"))?;
        let placements = assembly.get("placements").and_then(Value::as_array).ok_or(Error::Assembly("placements"))?;
        let ground = assembly.get("roomGround").and_then(Value::as_array).ok_or(Error::Assembly("roomGround"))?;
        let mut by_model: BTreeMap<String, Vec<SourcePlane>> = BTreeMap::new();
        let mut placed = vec![];
        for (i, p) in placements.iter().enumerate() {
            let model = p.get("resolvedModel").and_then(Value::as_str).ok_or(Error::Assembly("resolvedModel"))?.replace('\\', "/");
            if !by_model.contains_key(&model) {
                let v = planes(&model)?;
                by_model.insert(model.clone(), v);
            }
            let src = &by_model[&model];
            if !src.is_empty() {
                let t = translation_only(p)?;
                placed.push(PlacedPlanes {
                    record: format!("placements[{i}]"),
                    model: model.clone(),
                    translation: t.map(|x| x as f32),
                    scale: [1.; 3],
                    planes: src.clone(),
                });
            }
        }
        // Room ground: world = diag(scale) then offsetWorld (the ground draw's matrix).
        for (i, g) in ground.iter().enumerate() {
            let model = g.get("model").and_then(Value::as_str).ok_or(Error::Assembly("roomGround model"))?.replace('\\', "/");
            if !by_model.contains_key(&model) {
                let v = planes(&model)?;
                by_model.insert(model.clone(), v);
            }
            let src = &by_model[&model];
            if !src.is_empty() {
                let v3 = |k: &str| -> Result<[f32; 3]> {
                    let a = g.get(k).and_then(Value::as_array).ok_or(Error::Assembly("roomGround offsetWorld/scale"))?;
                    let mut o = [0f32; 3];
                    for j in 0..3 {
                        o[j] = a.get(j).and_then(Value::as_f64).ok_or(Error::Assembly("roomGround component"))? as f32;
                    }
                    Ok(o)
                };
                placed.push(PlacedPlanes {
                    record: format!("roomGround[{i}]"),
                    model: model.clone(),
                    translation: v3("offsetWorld")?,
                    scale: v3("scale")?,
                    planes: src.clone(),
                });
            }
        }
        Ok(Self {
            assembly_sha256: Sha256::digest(assembly_bytes).into(),
            models: by_model.len(),
            instances: placements.len() + ground.len(),
            plane_models: by_model.into_iter().filter(|(_, v)| !v.is_empty()).collect(),
            placed,
        })
    }
    /// Placed planes whose world rectangle intersects `bounds` = [x0, z0, x1, z1].
    pub fn in_bounds(&self, bounds: [f32; 4]) -> Vec<&PlacedPlanes> {
        self.placed
            .iter()
            .filter(|p| {
                p.planes.iter().any(|s| {
                    let (lo, hi) = corners(p, s);
                    hi[0] >= bounds[0] && lo[0] <= bounds[2] && hi[2] >= bounds[1] && lo[2] <= bounds[3]
                })
            })
            .collect()
    }
}

/// One collected PPR record (CB13 rows 6i..6i+5).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaneRecord {
    /// Rows 0..3: reset basis, never written by the collector.
    pub basis: [[f32; 4]; 4],
    /// Row 4: origin (w = mean of the transformed corner w lanes on merge, else 0).
    pub origin: [f32; 4],
    /// Row 5: extent (dx, dz, 0, 0).
    pub extent: [f32; 4],
}
/// Original reset basis rows.
pub const RESET_BASIS: [[f32; 4]; 4] = [[1., 0., 0., 0.], [0., 0., 1., 0.], [0., 1., 0., 0.], [0., 0., 0., 1.]];
/// Original reset origin/extent rows of an inactive slot.
pub const RESET_ORIGIN: [f32; 4] = [0.; 4];
pub const RESET_EXTENT: [f32; 4] = [100., 100., 0., 0.];

/// Collection result for one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Collected {
    pub records: Vec<PlaneRecord>,
    /// Entities whose planes were offered (visible), in order.
    pub entities: Vec<String>,
    /// Planes dropped by the capacity clamp.
    pub overflow: usize,
    /// Planes merged into an earlier record at the same height.
    pub merged: usize,
}

/// Local corners `Position -/+ 0.5*Size.xz` through the entity world matrix
/// (diagonal scale then translation, as the original mulps/addps rows).
pub fn corners(e: &PlacedPlanes, s: &SourcePlane) -> ([f32; 3], [f32; 3]) {
    let (hx, hz) = (s.size[0] * 0.5, s.size[2] * 0.5);
    let w = |p: [f32; 3]| [p[0] * e.scale[0] + e.translation[0], p[1] * e.scale[1] + e.translation[1], p[2] * e.scale[2] + e.translation[2]];
    (w([s.position[0] - hx, s.position[1], s.position[2] - hz]), w([s.position[0] + hx, s.position[1], s.position[2] + hz]))
}

fn same_height(a: f32, b: f32) -> bool {
    let d = (a - b).abs();
    d <= HEIGHT_EPSILON || d == 0.
}

/// Original collector over the visible entities, in caller order.
pub fn collect<'a>(entities: impl IntoIterator<Item = &'a PlacedPlanes>, mut visible: impl FnMut(&PlacedPlanes) -> bool) -> Result<Collected> {
    let mut out = Collected { records: vec![], entities: vec![], overflow: 0, merged: 0 };
    for e in entities {
        if !visible(e) {
            continue;
        }
        out.entities.push(e.record.clone());
        let t = e.translation;
        for s in &e.planes {
            let (min, max) = corners(e, s);
            let (dx, dz) = (max[0] - min[0], max[2] - min[2]);
            if !(dx > 0. && dz > 0.) {
                return Err(Error::Unresolved(format!("degenerate reflective plane in {}", e.model)));
            }
            let origin = [s.position[0] + t[0], s.position[1] + HEIGHT_BIAS + t[1], s.position[2] + t[2], 0.];
            if let Some(r) = out.records.iter_mut().find(|r| same_height(r.origin[1], origin[1])) {
                let (ox, oz) = (r.origin[0], r.origin[2]);
                let (ex, ez) = (r.extent[0] * 0.5, r.extent[1] * 0.5);
                let lo = [(ox - ex).min(min[0]), (oz - ez).min(min[2])];
                let hi = [(ox + ex).max(max[0]), (oz + ez).max(max[2])];
                let y = r.origin[1];
                // Original lane arithmetic: 0.5*max + 0.5*min (corner w lanes are 1).
                r.origin = [0.5 * hi[0] + 0.5 * lo[0], y, 0.5 * hi[1] + 0.5 * lo[1], 0.5 * 1. + 0.5 * 1.];
                r.extent = [(hi[0] - lo[0]).abs(), (hi[1] - lo[1]).abs(), 0., 0.];
                out.merged += 1;
            } else if out.records.len() == CAPACITY {
                out.overflow += 1;
            } else {
                out.records.push(PlaneRecord { basis: RESET_BASIS, origin, extent: [dx, dz, 0., 0.] });
            }
        }
    }
    Ok(out)
}

/// CB13 bytes as uploaded: 15 records (inactive slots keep the reset rows),
/// count at row 90.x (i32), zero padding to 1456 bytes.
pub fn cb13_bytes(c: &Collected) -> Vec<u8> {
    let mut b = vec![0u8; CB13_BYTES];
    let mut put = |at: usize, row: [f32; 4]| {
        for (i, v) in row.iter().enumerate() {
            b[at + i * 4..at + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
    };
    for slot in 0..CAPACITY {
        let r = c.records.get(slot).copied().unwrap_or(PlaneRecord { basis: RESET_BASIS, origin: RESET_ORIGIN, extent: RESET_EXTENT });
        let at = slot * RECORD_BYTES;
        for (k, row) in r.basis.iter().enumerate() {
            put(at + k * 16, *row);
        }
        put(at + 64, r.origin);
        put(at + 80, r.extent);
    }
    b[CAPACITY * RECORD_BYTES..CAPACITY * RECORD_BYTES + 4].copy_from_slice(&(c.records.len() as i32).to_le_bytes());
    b
}

#[cfg(test)]
#[path = "reflective_planes_tests.rs"]
mod tests;
