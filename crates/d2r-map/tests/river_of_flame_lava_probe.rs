//! rof probe (ignored; needs `D2R_GAME_FILES`): parts, render layers, surfaces, techniques
//! and material maps of the River of Flame lava models, read from the installed game storage.
//! Run: `cargo test -p d2r-map --test river_of_flame_lava_probe -- --ignored --nocapture`.

use d2r_map::generation::model_import::ModelRoots;

const MODELS: &[&str] = &[
    "data/hd/env/model/act4/lava/act4_lava_river_flow/lava_lavan_lod0.model",
    "data/hd/env/preset/act4/lava/lavan/terrain_lod0.model",
    "data/hd/env/model/global/prop/act4/lava/act4_lava_lava_kits/lava01_med_lod0.model",
    "data/hd/env/model/global/prop/act4/lava/act4_lava_lava_kits/lava02_med_lod0.model",
    "data/hd/env/model/global/prop/act4/lava/act4_lava_lava_kits/lava01_dim_lod0.model",
    "data/hd/env/model/global/prop/act4/lava/act4_lava_lava_kits/lava01_low_lod0.model",
];

#[test]
#[ignore]
fn lava_model_techniques() {
    let g = d2r_assets::gamefiles::require();
    let roots = ModelRoots(vec![g.mirror().to_path_buf()]);
    for path in MODELS {
        match roots.import(path) {
            Ok(x) => {
                println!("{path}: type {:?}", x.model_type);
                for p in &x.parts {
                    let maps: Vec<_> = p.material_maps.iter().map(|(u, v)| format!("{u}={v}")).collect();
                    println!("  part {} layer {:?} surface {} maps {maps:?}", p.name, p.render_layer, p.surface.name());
                }
                for t in &x.materials {
                    println!("  material {} {:?} technique {:?} scalars {:?} maps {:?}", t.mesh, t.material, t.technique, t.scalar_block, t.maps);
                }
            }
            Err(e) => println!("{path}: import error {e:?}"),
        }
    }
}

/// The ExtendedData members (name, kind, array, values) of every LavaMaterial binding of the
/// river flow model, and its raw vertex declaration.
#[test]
#[ignore]
fn lava_material_fields() {
    use d2r_assets::gr2::Reader;
    let g = d2r_assets::gamefiles::require();
    let roots = ModelRoots(vec![g.mirror().to_path_buf()]);
    let path = MODELS[0];
    let bytes = roots.read(path).expect("model");
    let mut r = Reader::new(&bytes).expect("gr2");
    let m = d2r_assets::model::read_model(&mut r).expect("model");
    for mesh in &m.meshes {
        let raw = &mesh.raw_vertices;
        let f: Vec<_> = raw.fields().iter().map(|f| (f.name.clone(), f.original_kind, f.array_len, f.offset, f.byte_size)).collect();
        println!("mesh {} layer {} skinned {} scale {} stride {} count {} indices {} groups {:?} fields {f:?}", mesh.name, mesh.render_layer, mesh.skinned, mesh.vertex_scale, raw.stride(), raw.count(), mesh.indices.len(),
            mesh.groups.iter().map(|g| (g.material, g.first_index, g.index_count)).collect::<Vec<_>>());
    }
    let root = r.root();
    let meshes = { let f = r.find(root, "Meshes").unwrap(); r.array(f).unwrap() };
    for (mi, n) in meshes.into_iter().enumerate() {
        let bindings = { let f = r.find(n, "MaterialBindings").unwrap(); r.array(f).unwrap() };
        for (bi, b) in bindings.into_iter().enumerate() {
            let mat = { let f = r.find(b, "Material").unwrap(); r.object(f).unwrap() };
            if !r.has(mat, "ExtendedData").unwrap() { continue; }
            let ext = { let f = r.find(mat, "ExtendedData").unwrap(); r.object(f).unwrap() };
            dump(&mut r, ext, &format!("mesh {mi} binding {bi}"), 0);
        }
    }
}

fn dump(r: &mut d2r_assets::gr2::Reader, n: d2r_assets::gr2::Node, at: &str, depth: usize) {
    if depth > 4 {
        return;
    }
    for mem in r.members(n).unwrap_or_default() {
        let Ok(f) = r.find(n, &mem.name) else { continue };
        let here = format!("{at}.{}", mem.name);
        match mem.kind {
            8 => println!("{here} = {:?}", r.string(f).unwrap_or_default()),
            2 => match r.object(f) {
                Ok(o) => dump(r, o, &here, depth + 1),
                Err(e) => println!("{here} (object error {e:?})"),
            },
            3 => match r.array(f) {
                Ok(v) => {
                    println!("{here}: {} elements", v.len());
                    for (i, e) in v.into_iter().enumerate() {
                        dump(r, e, &format!("{here}[{i}]"), depth + 1);
                    }
                }
                Err(e) => println!("{here} (array error {e:?})"),
            },
            10 | 12..=20 => {
                let k = mem.array.max(1);
                let v: Vec<f32> = (0..k).map(|i| r.number(f.clone(), i).unwrap_or(f32::NAN)).collect();
                println!("{here} kind {} array {} = {v:?}", mem.kind, mem.array);
            }
            k => println!("{here} (kind {k} array {})", mem.array),
        }
    }
}

/// `window_packets::lava::read_lava_model` on the river flow model: sections, maps and the
/// CB4 rows the lava pass binds.
#[test]
#[ignore]
fn lava_reader_rows() {
    use d2r_map::generation::window_packets::lava::{material_rows, read_lava_model};
    let g = d2r_assets::gamefiles::require();
    let roots = ModelRoots(vec![g.mirror().to_path_buf()]);
    let path = MODELS[0];
    let bytes = roots.read(path).expect("model");
    let m = read_lava_model(path, &bytes).expect("lava model");
    println!("{path}: {} lava meshes, withheld {:?}", m.meshes.len(), m.withheld);
    assert!(m.withheld.is_empty(), "withheld {:?}", m.withheld);
    assert!(!m.meshes.is_empty(), "no LavaMaterial section");
    for mesh in &m.meshes {
        println!("mesh {} layer {} scale {} stride {} vertices {} indices {}", mesh.name, mesh.render_layer, mesh.vertex_scale, mesh.stride, mesh.vertex_count, mesh.indices.len());
        for s in &mesh.sections {
            println!("  section {}+{} flow {} maps {:?}", s.first_index, s.index_count, s.flow, s.maps);
            for (i, r) in material_rows(s).iter().enumerate() {
                println!("    cb4[{i:2}] {:?}", r.map(f32::from_bits));
            }
        }
    }
}
