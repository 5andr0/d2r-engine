//! Original `.physics` static triangle sections (port of `physics_floor.parse`).
//!
//! Only the section layout is read: header `<3Q6I` (node/vertex/triangle offsets,
//! node/vertex/triangle counts, three retained u32), 32-byte nodes, 16-byte
//! vertices (xyz + w) and 32-byte triangle records whose first three u32 are
//! vertex indices. Node (BVH) and remaining triangle fields are not executed.
//! Unsupported layouts fail closed, like the Python reader.
use super::{GroundError, Result};

/// Parsed static triangle mesh: vertex xyz (f32 source values) and index triples.
#[derive(Debug)]
pub struct PhysicsMesh {
    pub vertices: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

pub fn parse(raw: &[u8]) -> Result<PhysicsMesh> {
    if raw.len() < 48 {
        return Err(GroundError("short physics header".into()));
    }
    let (no, vo, to) = (u64_at(raw, 0), u64_at(raw, 8), u64_at(raw, 16));
    let (nn, nv, nt) = (u32_at(raw, 24) as u64, u32_at(raw, 28) as u64, u32_at(raw, 32) as u64);
    let layout_ok = no == 48
        && vo == no + nn * 32
        && to == vo + nv * 16
        && raw.len() as u64 == to + nt * 32;
    if !layout_ok {
        return Err(GroundError("unsupported physics section layout".into()));
    }
    let mut vertices = Vec::with_capacity(nv as usize);
    for i in 0..nv as usize {
        let at = vo as usize + i * 16;
        let v: [f32; 4] = std::array::from_fn(|k| f32::from_le_bytes(raw[at + 4 * k..at + 4 * k + 4].try_into().unwrap()));
        if !v.iter().all(|x| x.is_finite()) {
            return Err(GroundError("invalid physics vertices/indices".into()));
        }
        vertices.push([v[0], v[1], v[2]]);
    }
    let mut triangles = Vec::with_capacity(nt as usize);
    for i in 0..nt as usize {
        let at = to as usize + i * 32;
        let t = [u32_at(raw, at), u32_at(raw, at + 4), u32_at(raw, at + 8)];
        if t.iter().any(|&x| x as u64 >= nv) {
            return Err(GroundError("invalid physics vertices/indices".into()));
        }
        triangles.push(t);
    }
    Ok(PhysicsMesh { vertices, triangles })
}
