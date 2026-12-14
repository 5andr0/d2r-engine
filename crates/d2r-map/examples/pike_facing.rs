//! light1124: which way the camera-facing surfaces of a placed model point (night plant item, CPU).
//! For each placement rotation given (row-vector 3x3, rows = images of the model X, Y, Z axes) it
//! transforms the decoded vertex normals and the triangle face normals of every part, keeps the
//! triangles facing the original gameplay camera (direction to the eye (0.612, 0.5, 0.612),
//! map_terrain GAMEPLAY_NATIVE_ROTATION), and prints the area-weighted distribution of the
//! world normal's up component, plus how often vertex normals agree with the face winding.
//! Usage: pike_facing ROOT MODEL "r00,r01,r02,r10,...,r22" [more rotations]
use d2r_map::generation::model_import::import_model;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let root = PathBuf::from(&args[1]);
    let m = import_model(&args[2], &std::fs::read(root.join(&args[2]))?)?;
    let cam = { let c = [0.612_372_46f64, 0.5, 0.612_372_46]; let l = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt(); c.map(|v| v / l) };
    for rs in &args[3..] {
        let r: Vec<f64> = rs.split(',').map(|v| v.parse().unwrap()).collect();
        let xf = |v: [f64; 3]| -> [f64; 3] { std::array::from_fn(|c| v[0] * r[c] + v[1] * r[3 + c] + v[2] * r[6 + c]) };
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let (mut hist, mut total, mut agree, mut tris) = ([0f64; 5], 0f64, 0usize, 0usize);
        let (mut up_area, mut vis_ny) = (0f64, 0f64);
        for p in &m.parts {
            let pos = |i: u32| -> [f64; 3] { let k = i as usize * 3; [p.positions[k] as f64, p.positions[k + 1] as f64, p.positions[k + 2] as f64] };
            let nrm = |i: u32| -> [f64; 3] { let k = i as usize * 3; [p.normals[k] as f64, p.normals[k + 1] as f64, p.normals[k + 2] as f64] };
            for t in p.indices.chunks_exact(3) {
                let (a, b, c) = (xf(pos(t[0])), xf(pos(t[1])), xf(pos(t[2])));
                let (e1, e2) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
                let f = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
                let area = dot(f, f).sqrt() * 0.5;
                if area <= 0. { continue; }
                let fu = f.map(|v| v / (2. * area));
                let vn = { let s = [nrm(t[0]), nrm(t[1]), nrm(t[2])]; let v = xf([s[0][0] + s[1][0] + s[2][0], s[0][1] + s[1][1] + s[2][1], s[0][2] + s[1][2] + s[2][2]]); let l = dot(v, v).sqrt().max(1e-9); v.map(|x| x / l) };
                tris += 1;
                if dot(fu, vn) > 0. { agree += 1; }
                // camera-facing by the shaded (vertex) normal; the pass draws with cull NONE.
                if dot(vn, cam) <= 0. { continue; }
                let ny = vn[1];
                let bin = (((ny + 1.) * 2.5).floor() as usize).min(4);
                let proj = area * dot(vn, cam);
                hist[bin] += proj;
                total += proj;
                vis_ny += proj * ny;
                if ny > 0. { up_area += proj; }
            }
        }
        println!("rotation [{rs}]: {tris} tris, vertex normals agree with CCW face winding on {:.1} %", 100. * agree as f64 / tris.max(1) as f64);
        println!("  camera-facing projected area by world normal up component (-1..-0.6, ..-0.2, ..0.2, ..0.6, ..1): {}",
            hist.iter().map(|h| format!("{:.1} %", 100. * h / total.max(1e-12))).collect::<Vec<_>>().join(", "));
        println!("  mean up component {:.3}; area facing up {:.1} %", vis_ny / total.max(1e-12), 100. * up_area / total.max(1e-12));
    }
    Ok(())
}
