use super::*;
use serde_json::json;

fn layers() -> Value {
    json!([
        {"ClutterDensity": 0.15, "Clutter": [
            {"ModelFilename": "a.model", "Density": 0.2, "Scale": {"x": 1.0, "y": 1.5}, "Sink": {"x": -0.095, "y": 0.0}, "RotationMax": 180.0, "IsFloorModel": false},
            {"ModelFilename": "b.model", "Density": 0.5, "Scale": {"x": 0.5, "y": 0.6}, "Sink": {"x": 0.0, "y": 0.0}, "RotationMax": 90.0}]},
        {"ClutterDensity": 0.5, "Clutter": [
            {"ModelFilename": "b.model", "Density": 0.1, "Scale": {"x": 1.0, "y": 1.0}, "Sink": {"x": 0.0, "y": 0.0}, "RotationMax": 0.0},
            {"ModelFilename": "c.model", "Density": 0.0, "Scale": {"x": 1.0, "y": 1.0}, "Sink": {"x": 0.0, "y": 0.0}, "RotationMax": 0.0}]},
        {"GrassDensity": 0.7}
    ])
}

#[test]
fn intervals_follow_the_encoder() {
    let t = ClutterTable::new(&layers(), &|m| if m == "a.model" { [2.0, 3.0] } else { [1.0, 1.0] }).unwrap();
    assert_eq!(t.types, ["a.model", "b.model", "c.model"]);
    // Layer 0: sum 0.7 > 0.15 -> k = 0.15 / 0.7.
    let k = 0.15f32 / 0.7;
    let e = &t.layers[0];
    assert_eq!((e[0].start, e[0].end), (0.0, 0.2 * k));
    assert_eq!((e[1].start, e[1].end), (0.2 * k, 0.5 * k + 0.2 * k));
    assert!((e[1].end - 0.15).abs() < 1e-6);
    assert_eq!(e[0].extent, [2.0, 3.0]);
    assert!((e[1].rotation_max - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    // Layer 1: sum 0.1 <= 0.5 -> k = 1; the zero-density model keeps an empty interval.
    let e = &t.layers[1];
    assert_eq!((e[0].ty, e[0].start, e[0].end), (1, 0.0, 0.1));
    assert_eq!((e[1].ty, e[1].start, e[1].end), (2, 0.1, 0.1));
    assert!(t.layers[2].is_empty());
    assert_eq!(t.placed_types(), [0, 1]);
}

#[test]
fn rows_land_where_the_cs_reads_them() {
    let t = ClutterTable::new(&layers(), &|_| [1.5, 2.5]).unwrap();
    let mut c11 = vec![0u8; CB11_BYTES];
    c11[2920 * 16..2920 * 16 + 4].copy_from_slice(&0.7f32.to_bits().to_le_bytes());
    t.write(&mut c11).unwrap();
    let w = |row: usize, col: usize| u32::from_le_bytes(c11[(row * 4 + col) * 4..][..4].try_into().unwrap());
    let f = |row: usize, col: usize| f32::from_bits(w(row, col));
    assert_eq!((w(0, 0), w(1, 0), w(2, 0)), (2, 2, 0));
    // Layer 1 entry 0: rows 40 + (0*240 + 1*24 + 0)*3.
    let r = 40 + 24 * 3;
    assert_eq!(w(r, 0), 1);
    assert_eq!((f(r, 1), f(r, 2), f(r, 3)), (0.0, 0.1, 1.0));
    assert_eq!((f(r + 2, 0), f(r + 2, 1)), (1.5, 2.5));
    assert_eq!(w(TYPE_BASE_ROW, 0), 0);
    // The grass rows stay as they were.
    assert_eq!(f(2920, 0), 0.7);
    assert!(t.write(&mut [0u8; 16]).is_err());
}

#[test]
fn limits_are_the_games() {
    let many: Vec<Value> = (0..25).map(|i| json!({"ModelFilename": format!("m{i}"), "Density": 0.1, "Scale": {"x": 1, "y": 1}, "Sink": {"x": 0, "y": 0}, "RotationMax": 0})).collect();
    assert!(ClutterTable::new(&json!([{"ClutterDensity": 1.0, "Clutter": many}]), &|_| [0.0; 2]).is_err());
    assert!(ClutterTable::new(&json!([{"ClutterDensity": 1.0, "Clutter": [{"ModelFilename": "x", "Density": "a"}]}]), &|_| [0.0; 2]).is_err());
}

#[test]
fn second_biome_types_start_after_the_first() {
    let mut v = layers().as_array().unwrap().clone();
    v.resize(10, json!({}));
    v.extend(layers().as_array().unwrap().iter().cloned());
    let t = ClutterTable::new(&Value::Array(v), &|_| [0.0; 2]).unwrap();
    assert_eq!(t.base, [0, 3, 0, 0]);
    assert_eq!(t.types.len(), 6);
    assert_eq!(t.layers[10][0].ty, 3);
}

#[test]
fn cpu_placement_density_matches_the_layer_cap() {
    // One layer: total chance min(sum, ClutterDensity) = 0.15 per point.
    let t = ClutterTable::new(&layers(), &|_| [0.0; 2]).unwrap();
    let r = place_cpu(&t, [1000.0, 2000.0], 0.1, &|_| (0, 0));
    let share = r.len() as f32 / (GRID * GRID) as f32;
    assert!((share - 0.15).abs() < 0.03, "share {share}");
    let a = r.iter().filter(|r| r.ty == 0).count() as f32 / r.len() as f32;
    assert!((a - 0.2 / 0.7).abs() < 0.08, "a share {a}");
    for x in &r {
        assert!(x.scale >= 0.5 && x.scale <= 1.5);
        assert!(x.pos[1] <= 512.0 - 409.6 + 1e-3 && x.pos[1] >= 512.0 - 409.6 - 0.095 - 1e-3);
        assert!(x.pos[0] >= 1000.0 - 2.5 && x.pos[0] <= 1000.0 + 180.0);
    }
}

fn act1_outdoors_table(game: &d2r_assets::gamefiles::GameFiles) -> ClutterTable {
    let path = crate::bank_template::ACT1_OUTDOORS_BIOME;

    let b = game.read_io(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let v: Value = serde_json::from_slice(b.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&b))
        .unwrap_or_else(|e| panic!("{path}: {e}"));
    let t = ClutterTable::new(&v["terrainDataUltra"]["terrainLayers"], &|_| [0.0; 2])
        .unwrap_or_else(|e| panic!("{path}: terrainDataUltra.terrainLayers: {e}"));
    assert_eq!(t.layers.len(), LAYERS_PER_BIOME, "{path}: unexpected Ultra layer count");
    assert!(!t.placed_types().is_empty(), "{path}: no placeable Ultra clutter types");
    t
}

/// Counts on the installed act1_outdoors Very High table (CPU reference, flat ground, one layer per
/// square). Run with `--ignored --nocapture`.
#[test]
#[ignore = "requires installed game files (D2R_GAME_FILES)"]
fn act1_outdoors_counts() {
    let t = act1_outdoors_table(d2r_assets::gamefiles::require());
    for l in 0..LAYERS_PER_BIOME {
        let r = place_cpu(&t, [3000.0, 1000.0], 0.1, &|_| (0, l));
        eprintln!("layer {l}: {} records per 180 square", r.len());
    }
    eprintln!("types {} placed {:?}", t.types.len(), t.placed_types());
}

/// Inventory of the placed act1_outdoors Very High types (LOD0): technique, scalar block, maps,
/// vertex strides and extents. Run with `--ignored --nocapture`.
#[test]
#[ignore = "requires installed game files (D2R_GAME_FILES)"]
fn act1_outdoors_inventory() {
    let game = d2r_assets::gamefiles::require();
    let t = act1_outdoors_table(game);
    for ty in t.placed_types() {
        let declared = &t.types[ty as usize];
        let path = lod0_path(declared);
        let bytes = game.read_io(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let m = crate::generation::model_import::import_model(&path, &bytes).unwrap_or_else(|e| panic!("{path}: {e}"));
        let strides: Vec<u32> = m.raw.iter().filter_map(|r| r.vertices.as_ref().map(|v| v.stride)).collect();
        let verts: Vec<u32> = m.raw.iter().filter_map(|r| r.vertices.as_ref().map(|v| v.count)).collect();
        let tris: usize = m.parts.iter().map(|p| p.indices.len() / 3).sum();
        eprintln!("TYPE {ty} {path} extent {:?} strides {strides:?} verts {verts:?} tris {tris}", model_extent(&m));
        for mat in &m.materials {
            eprintln!("  mat {:?} tech {:?} ate {:?} scalars {:08x?} at {:08x} maps {:?}", mat.material, mat.technique, mat.alpha_threshold_enabled, mat.scalar_block, mat.alpha_threshold, mat.maps);
        }
        for r in &m.raw {
            if let Some(v) = &r.vertices {
                eprintln!("  raw {} fields {:?}", r.name, v.fields.iter().map(|f| (f.name.as_str(), f.kind, f.array, f.offset)).collect::<Vec<_>>());
            }
        }
    }
}
