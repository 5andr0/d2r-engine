//! CPU facing statistics of clutter models.
//!
//! `clutter_faces ROOT MODEL...`: ROOT holds the installed files at their `data/...` paths. For every part it
//! prints the triangle area split by the winding normal `cross(p1 - p0, p2 - p0)` (up / down) and by its agreement
//! with the mean stored vertex normal of the triangle, and the area-weighted mean of the stored normal.
use d2r_map::generation::model_import::import_model;
use std::path::PathBuf;

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        return Err("usage: clutter_faces ROOT MODEL...".into());
    }
    let root = PathBuf::from(&args[1]);
    // Unit view directions (towards the scene) for the facing split: straight down and four 45-degree diagonals.
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let views: [(&str, [f32; 3]); 5] = [
        ("down", [0.0, -1.0, 0.0]),
        ("+x+z", [0.5, -s, 0.5]),
        ("+x-z", [0.5, -s, -0.5]),
        ("-x+z", [-0.5, -s, 0.5]),
        ("-x-z", [-0.5, -s, -0.5]),
    ];
    for path in &args[2..] {
        let bytes = std::fs::read(root.join(path)).map_err(|e| format!("{path}: {e}"))?;
        let m = import_model(path, &bytes)?;
        println!("model {path}: parts {}", m.parts.len());
        for p in &m.parts {
            let mat = p.material_row.and_then(|r| m.materials.get(r));
            let pos = |i: u32| [p.positions[i as usize * 3], p.positions[i as usize * 3 + 1], p.positions[i as usize * 3 + 2]];
            let nrm = |i: u32| [p.normals[i as usize * 3], p.normals[i as usize * 3 + 1], p.normals[i as usize * 3 + 2]];
            let (mut total, mut up, mut agree) = (0f64, 0f64, 0f64);
            let mut mean_n = [0f64; 3];
            let mut front = [0f64; 5];
            let mut normal_to_viewer = [0f64; 5];
            let mut normal_up_count = 0usize;
            for i in 0..p.normals.len() / 3 {
                if p.normals[i * 3 + 1] > 0.0 {
                    normal_up_count += 1;
                }
            }
            for t in p.indices.chunks_exact(3) {
                let (a, b, c) = (pos(t[0]), pos(t[1]), pos(t[2]));
                let g = cross(sub(b, a), sub(c, a));
                let area = 0.5 * dot(g, g).sqrt() as f64;
                if area <= 0.0 {
                    continue;
                }
                let n = {
                    let (x, y, z) = (nrm(t[0]), nrm(t[1]), nrm(t[2]));
                    [x[0] + y[0] + z[0], x[1] + y[1] + z[1], x[2] + y[2] + z[2]]
                };
                total += area;
                if g[1] > 0.0 {
                    up += area;
                }
                if dot(g, n) > 0.0 {
                    agree += area;
                }
                let len = dot(n, n).sqrt().max(1e-9);
                for k in 0..3 {
                    mean_n[k] += area * (n[k] / len) as f64;
                }
                for (v, (_, d)) in views.iter().enumerate() {
                    if dot(g, *d) < 0.0 {
                        front[v] += area;
                    }
                    if dot(n, *d) < 0.0 {
                        normal_to_viewer[v] += area;
                    }
                }
            }
            let t = total.max(1e-12);
            println!(
                "  part {} tris {} verts {} (normal.y>0 {}) material {} double_sided {} | winding up {:.3} winding.normal>0 {:.3} mean normal ({:.2},{:.2},{:.2})",
                p.name,
                p.indices.len() / 3,
                p.normals.len() / 3,
                normal_up_count,
                mat.and_then(|m| m.material.as_deref()).unwrap_or("-"),
                mat.map_or(-1, |m| m.grunge.is_double_sided as i32),
                up / t,
                agree / t,
                mean_n[0] / t,
                mean_n[1] / t,
                mean_n[2] / t,
            );
            let row: Vec<String> = views.iter().enumerate().map(|(v, (name, _))| format!("{name}: ccw-front {:.3} normal-to-viewer {:.3}", front[v] / t, normal_to_viewer[v] / t)).collect();
            println!("    {}", row.join(" | "));
        }
    }
    Ok(())
}
