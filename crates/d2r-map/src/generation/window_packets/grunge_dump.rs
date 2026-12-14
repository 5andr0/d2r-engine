//! Diagnostic dump of the GrungeMaterial decal placements of a window (G4).
//!
//! Not a game behaviour: a host probe, off unless `D2R_GRUNGE_DUMP` names a directory. For every
//! grunge-pass part the window packet emits, it appends one JSON line to `<dir>/grunge.jsonl`: model,
//! entity, part name, the world matrix, and the world-space bounds of the part's vertices. With
//! `D2R_GRUNGE_DUMP_AT=x,z` it also writes the window terrain height at that point (the highest
//! window terrain triangle over it, the same rule the viewer floor uses), so the decal surface can be
//! compared with the floor under the player.
use super::scene::{Part, Place, WindowTerrain};
use std::io::Write;
use std::path::PathBuf;

fn target() -> Option<PathBuf> {
    std::env::var_os("D2R_GRUNGE_DUMP").filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn at() -> Option<[f64; 2]> {
    let v = std::env::var("D2R_GRUNGE_DUMP_AT").ok()?;
    let (x, z) = v.split_once(',')?;
    Some([x.trim().parse().ok()?, z.trim().parse().ok()?])
}

/// World-space bounds (min xyz, max xyz) of `positions` (xyz f32 triples) under the row-vector
/// matrix `w` (translation in row 3).
pub fn world_bounds(positions: &[f32], w: &[[f64; 4]; 4]) -> Option<([f64; 3], [f64; 3])> {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in positions.chunks_exact(3) {
        for j in 0..3 {
            let v = p[0] as f64 * w[0][j] + p[1] as f64 * w[1][j] + p[2] as f64 * w[2][j] + w[3][j];
            lo[j] = lo[j].min(v);
            hi[j] = hi[j].max(v);
        }
    }
    lo[0].is_finite().then_some((lo, hi))
}

/// Highest triangle of `vertices`/`indices` (xyz in the first three lanes) over the point `p` (x, z).
pub fn height_at(vertices: &[[f32; 7]], indices: &[u32], p: [f64; 2]) -> Option<f64> {
    let mut best: Option<f64> = None;
    for t in indices.chunks_exact(3) {
        let v: Vec<[f64; 3]> = t.iter().filter_map(|&i| vertices.get(i as usize)).map(|v| [v[0] as f64, v[1] as f64, v[2] as f64]).collect();
        if v.len() != 3 {
            continue;
        }
        let d = (v[1][2] - v[2][2]) * (v[0][0] - v[2][0]) + (v[2][0] - v[1][0]) * (v[0][2] - v[2][2]);
        if d.abs() < 1e-12 {
            continue;
        }
        let a = ((v[1][2] - v[2][2]) * (p[0] - v[2][0]) + (v[2][0] - v[1][0]) * (p[1] - v[2][2])) / d;
        let b = ((v[2][2] - v[0][2]) * (p[0] - v[2][0]) + (v[0][0] - v[2][0]) * (p[1] - v[2][2])) / d;
        let c = 1.0 - a - b;
        if a < -1e-9 || b < -1e-9 || c < -1e-9 {
            continue;
        }
        let y = a * v[0][1] + b * v[1][1] + c * v[2][1];
        best = Some(best.map_or(y, |h: f64| h.max(y)));
    }
    best
}

/// Appends the record of one grunge part of window `key` when the probe is on.
pub fn note(key: [i32; 2], place: &Place, part: &Part, terrain: &WindowTerrain) {
    let Some(dir) = target() else { return };
    let f = part.positions;
    let pos: Vec<f32> = part.mesh.get(f.offset..f.offset + f.count * 4).unwrap_or(&[]).chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
    let bounds = world_bounds(&pos, &place.world);
    let floor = at().map(|p| (p, height_at(&terrain.vertices, &terrain.indices, p)));
    let line = serde_json::json!({
        "probe": "grassref grunge placement (HOST diagnostic)",
        "window": key,
        "model": place.model.as_ref(),
        "entity": place.entity.as_ref(),
        "part": part.name,
        "world": place.world,
        "bounds_min": bounds.map(|b| b.0),
        "bounds_max": bounds.map(|b| b.1),
        "floor_at": floor.map(|f| f.0),
        "floor_y": floor.and_then(|f| f.1),
    });
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut out) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("grunge.jsonl")) {
        let _ = writeln!(out, "{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_apply_row_vector_translation_and_scale() {
        let w = [[2.0, 0.0, 0.0, 0.0], [0.0, 3.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [10.0, -0.1, 5.0, 1.0]];
        let (lo, hi) = world_bounds(&[0.0, 0.0, 0.0, 1.0, 0.2, -1.0], &w).unwrap();
        assert_eq!(lo, [10.0, -0.1, 4.0]);
        assert!((hi[1] - 0.5).abs() < 1e-6 && hi[0] == 12.0 && hi[2] == 5.0);
    }

    #[test]
    fn height_takes_the_highest_triangle_over_the_point() {
        let v = |x: f32, y: f32, z: f32| [x, y, z, 0.0, 0.0, 1.0, 0.0];
        let verts = [v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0), v(0.0, 0.0, 10.0), v(0.0, 1.0, 0.0), v(10.0, 1.0, 0.0), v(0.0, 1.0, 10.0)];
        assert_eq!(height_at(&verts, &[0, 1, 2, 3, 4, 5], [2.0, 2.0]), Some(1.0));
        assert_eq!(height_at(&verts, &[0, 1, 2], [9.0, 9.0]), None);
    }
}
