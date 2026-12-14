//! face CPU inventory: every mesh / material group of original `.model` files with the
//! material name, ExtendedData technique and scalar members, maps, render layer and index
//! counts. Reads only the given original files (no repository data).
//!
//! `cargo run --offline -p d2r-assets --example head_inventory -- <file.model>...`
use d2r_assets::gr2::{Node, Reader};
use d2r_assets::model::{TextureMaps, material_maps};

fn scalar(r: &mut Reader, n: Node, name: &str, kind: u32, array: u32) -> String {
    let Ok(f) = r.find(n, name) else { return "?".into() };
    if kind == 8 {
        return r.string(f).map(|s| format!("{s:?}")).unwrap_or_else(|_| "?".into());
    }
    let count = array.max(1).min(4);
    let v: Vec<String> = (0..count).filter_map(|i| r.number(f.clone(), i).ok()).map(|x| format!("{x}")).collect();
    if v.is_empty() { format!("(kind {kind})") } else { v.join(",") }
}

fn main() {
    for path in std::env::args().skip(1) {
        let bytes = std::fs::read(&path).expect("read model");
        let mut r = Reader::new(&bytes).expect("gr2");
        let model = {
            let mut r2 = Reader::new(&bytes).unwrap();
            d2r_assets::model::read_model(&mut r2).expect("model")
        };
        println!("# {path}");
        let root = r.root();
        let f = r.find(root, "Meshes").unwrap();
        let meshes = r.array(f).unwrap();
        for (mi, node) in meshes.into_iter().enumerate() {
            let f = r.find(node, "Name").unwrap();
            let name = r.string(f).unwrap();
            let m = &model.meshes[mi];
            println!("mesh {name} vertices {} indices {} layer {} skinned {} stride {}", m.vertices.len(), m.indices.len(), m.render_layer, m.skinned, m.raw_vertices.stride());
            // UV extent (TextureCoordinates0 of the raw rows) and a 16x16 occupancy grid of the UV square.
            let mut lo = [f32::MAX; 2];
            let mut hi = [f32::MIN; 2];
            let mut grid = [[false; 16]; 16];
            for i in 0..m.raw_vertices.count() {
                if let Ok(uv) = m.raw_vertices.attribute(i, "TextureCoordinates0") {
                    for k in 0..2 {
                        lo[k] = lo[k].min(uv[k]);
                        hi[k] = hi[k].max(uv[k]);
                    }
                    let (gx, gy) = ((uv[0].rem_euclid(1.) * 16.) as usize, (uv[1].rem_euclid(1.) * 16.) as usize);
                    grid[gy.min(15)][gx.min(15)] = true;
                }
            }
            println!("  uv0 min {lo:?} max {hi:?}");
            for row in &grid {
                println!("  uv |{}|", row.iter().map(|&b| if b { '#' } else { '.' }).collect::<String>());
            }
            if !r.has(node, "MaterialBindings").unwrap() {
                println!("  (no material bindings)");
                continue;
            }
            let f = r.find(node, "MaterialBindings").unwrap();
            let bindings = r.array(f).unwrap();
            for (bi, b) in bindings.into_iter().enumerate() {
                let groups: Vec<String> = m.groups.iter().filter(|g| g.material as usize == bi).map(|g| format!("{}+{}", g.first_index, g.index_count)).collect();
                let f = r.find(b, "Material").unwrap();
                let mat = r.object(f).unwrap();
                let mname = if r.has(mat, "Name").unwrap_or(false) { let f = r.find(mat, "Name").unwrap(); r.string(f).unwrap_or_default() } else { String::new() };
                let mut maps = TextureMaps::new();
                let _ = material_maps(&mut r, mat, &mut maps, "", 0);
                println!("  binding {bi} material {mname:?} groups {groups:?}");
                for (k, v) in &maps {
                    println!("    map {k} = {v}");
                }
                if r.has(mat, "ExtendedData").unwrap_or(false) {
                    let f = r.find(mat, "ExtendedData").unwrap();
                    let x = r.object(f).unwrap();
                    if x.data.valid() && x.type_ref.valid() {
                        let members = r.members(x).unwrap();
                        let mut line = String::new();
                        for mm in members {
                            let v = scalar(&mut r, x, &mm.name, mm.kind, mm.array);
                            line += &format!(" {}={}", mm.name, v);
                        }
                        println!("    ext:{line}");
                    }
                }
            }
        }
    }
}
