//! 908 per-piece area environment vs the 886 `AreaIndex` over from_window_sources region-5
//! `assembly.json`. Per-piece inputs: `assemble(join_piece(chunk_i.layout, i))` and the
//! Rust producer path (`world::select_piece` + `assemble_piece`, incl. negative indices).
//! Reads original/derived data from the main repo at run time; skips if absent.
use d2r_map::environment::{AreaEnvironment, AreaIndex, BiomeSource, CELL_SIZE};
use d2r_map::generation::assembly::*;
use d2r_map::generation::layout::LayoutTables;
use d2r_map::generation::piece_environment::*;
use d2r_map::generation::world::{AssemblyShared, WorldConfig, assemble_piece, select_piece};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

const ACT: u32 = 0;
const LEVEL: u32 = 2;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}
fn read(p: PathBuf) -> Value {
    serde_json::from_slice(&std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).unwrap()
}
fn j<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap()
}

/// Every field of the joined index except the (documented) composite identity.
fn assert_index_eq(got: &AreaIndex, want: &AreaIndex, what: &str) {
    assert_eq!(got.cells, want.cells, "{what}: cells");
    assert_eq!(got.preset_biome, want.preset_biome, "{what}: preset_biome");
    assert_eq!(got.cluster_biomes, want.cluster_biomes, "{what}: cluster_biomes");
    assert_eq!(got.level_biome, want.level_biome, "{what}: level_biome");
    assert_eq!(got.act, want.act, "{what}: act");
    assert_eq!(j(&got.visual_boxes), j(&want.visual_boxes), "{what}: visual_boxes");
}

/// Sample positions: every 80-unit cell (centre and four inset corners) over the
/// region plus one cell margin, a 10-unit grid, and each box's centre/corners.
fn samples(idx: &AreaIndex, x0: f32, x1: f32) -> Vec<[f32; 2]> {
    let mut s = Vec::new();
    let (c0, c1) = ((x0 / CELL_SIZE) as i32 - 1, (x1 / CELL_SIZE) as i32 + 1);
    for cx in c0..c1 {
        for cz in -2..10 {
            let (bx, bz) = (cx as f32 * CELL_SIZE, cz as f32 * CELL_SIZE);
            for (dx, dz) in [(40., 40.), (0.5, 0.5), (79.5, 0.5), (0.5, 79.5), (79.5, 79.5)] {
                s.push([bx + dx, bz + dz]);
            }
        }
    }
    let mut x = x0 - 80.;
    while x <= x1 + 80. {
        let mut z = -80.;
        while z <= 720. {
            s.push([x, z]);
            z += 10.;
        }
        x += 10.;
    }
    for b in &idx.visual_boxes {
        s.push([(b.min[0] + b.max[0]) / 2., (b.min[2] + b.max[2]) / 2.]);
        for p in [[b.min[0], b.min[2]], [b.max[0], b.max[2]], [b.min[0], b.max[2]], [b.max[0], b.min[2]]] {
            s.push(p);
        }
    }
    s
}

fn check_resolves(got: &AreaIndex, want: &AreaIndex, x0: f32, x1: f32, what: &str) -> usize {
    let pts = samples(want, x0, x1);
    for p in &pts {
        assert_eq!(got.resolve(p[0], p[1]), want.resolve(p[0], p[1]), "{what}: resolve {p:?}");
    }
    for k in -1..6 {
        let r = [640. * k as f32, 0., 640. * (k + 1) as f32, 640.];
        assert_eq!(j(&got.boxes_in(r)), j(&want.boxes_in(r)), "{what}: boxes_in piece {k}");
    }
    for wx in (0..3200).step_by(160) {
        for wz in (0..640).step_by(160) {
            let r = [wx as f32, wz as f32, wx as f32 + 160., wz as f32 + 160.];
            assert_eq!(j(&got.boxes_in(r)), j(&want.boxes_in(r)), "{what}: boxes_in window {r:?}");
        }
    }
    pts.len()
}

fn assert_boxes_inside_own_piece(p: &PieceEnvironment) {
    if let Some([lo, hi]) = p.box_x_range() {
        let [a, b] = p.x_range();
        assert!(lo >= a && hi <= b, "piece {} boxes x {lo}..{hi} leave the piece {a}..{b}", p.index);
    }
}

struct Inputs {
    catalog: InstalledCatalog,
    presets: PresetFiles,
}
fn inputs(r: &std::path::Path) -> Inputs {
    Inputs {
        catalog: InstalledCatalog::from_paths(d2r_assets::gamefiles::require().paths().map(str::to_owned)),
        presets: PresetFiles::from_lvlprest_txt(
            &String::from_utf8(d2r_assets::gamefiles::require().read_io("data/global/excel/lvlprest.txt").unwrap()).unwrap(),
        )
        .unwrap(),
    }
}

#[test]
fn piece_environment_is_shareable() {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<PieceEnvironment>();
    send_sync::<PieceEnvironmentSet>();
    assert_eq!(piece_of_x(-0.001), -1);
    assert_eq!(piece_of_x(0.0), 0);
    assert_eq!(piece_of_x(639.99), 0);
    assert_eq!(piece_of_x(640.0), 1);
    assert_eq!(piece_of_x(-640.0), -1);
    assert_eq!(piece_of_x(-640.01), -2);
    let s = PieceEnvironmentSet::new(ACT, LEVEL).unwrap();
    assert!(s.area_index().cells.is_empty() && s.resolve(1., 1.).is_err());
}

#[test]
#[ignore = "reads the retained region-5 world capture outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn pieces_equal_region5_area_index() {
    let r = root();
    let e = r.join("artifacts/blood-moor-endless151");
    let region = e.join("pipeline17/region-5/assembly.json");
    assert!(region.exists(), "missing private input: {} absent", region.display());
    let t = Instant::now();
    let want = AreaIndex::from_assembly(&std::fs::read(&region).unwrap(), ACT, LEVEL).unwrap();
    eprintln!("region-5 AreaIndex in {:?}: {} cells, {} boxes", t.elapsed(), want.cells.len(), want.visual_boxes.len());

    let inp = inputs(&r);
    let mut roots = Roots::from_window_sources(&r).unwrap();
    let ai = AssemblyInputs { catalog: &inp.catalog, presets: &inp.presets };
    let mut reader = DefinitionReader::new(&mut roots);
    let chunks: Vec<Value> = (0..5).map(|i| read(e.join(format!("pipeline17/source-world/pieces/chunk-{i}.json")))).collect();
    let mut pieces = Vec::new();
    for (i, c) in chunks.iter().enumerate() {
        let i = i as i64;
        let a = assemble(&join_piece(&c["layout"], i), [1024, 1024], &ai, &mut reader).unwrap();
        let t = Instant::now();
        let p = PieceEnvironment::from_assembly(i, &a, ACT, LEVEL).unwrap();
        eprintln!(
            "piece {i}: {} cells, {} boxes, {} cluster sources, subset {} B in {:?}",
            p.area.cells.len(),
            p.area.visual_boxes.len(),
            p.cluster_sources.len(),
            p.subset_bytes,
            t.elapsed()
        );
        assert!(p.area.cells.keys().all(|c| c.0.div_euclid(PIECE_CELLS) as i64 == i), "piece {i} cells inside piece");
        assert_boxes_inside_own_piece(&p);
        pieces.push(Arc::new(p));
    }

    // Joined index over 0..4 equals the region index field-for-field.
    let t = Instant::now();
    let set = PieceEnvironmentSet::from_pieces(ACT, LEVEL, pieces.iter().cloned()).unwrap();
    eprintln!("join of 5 pieces in {:?}", t.elapsed());
    let got = set.area_index();
    assert_index_eq(got, &want, "pieces 0..4");
    assert_ne!(got.assembly_sha256, want.assembly_sha256, "composite identity is not the region sha");
    let n = check_resolves(got, &want, 0., 3200., "pieces 0..4");
    eprintln!("pieces 0..4: {} cells, {} boxes, {n} resolves + boxes_in equal to region-5", got.cells.len(), got.visual_boxes.len());
    for x in (0..3200).step_by(40) {
        for z in (-40..680).step_by(40) {
            assert_eq!(set.resolve(x as f32 + 0.25, z as f32).unwrap(), want.resolve(x as f32 + 0.25, z as f32));
        }
    }
    for (k, key) in set.box_keys().iter().enumerate() {
        let b = &set.piece(key.0).unwrap().area.visual_boxes[key.1];
        assert_eq!(j(b), j(&want.visual_boxes[k]), "box key {k}");
    }

    // Insertion order and incremental insert/remove do not change the join.
    let mut inc = PieceEnvironmentSet::new(ACT, LEVEL).unwrap();
    for i in [3usize, 0, 4, 1, 2] {
        inc.insert(pieces[i].clone()).unwrap();
    }
    assert_index_eq(inc.area_index(), &want, "incremental");
    inc.remove(2).unwrap();
    assert!(inc.resolve(1300., 100.).is_err(), "non-resident piece refused");
    assert!(inc.resolve(-1., 100.).is_err(), "piece -1 not resident");
    let partial = join(&[&pieces[0], &pieces[1], &pieces[3], &pieces[4]], ACT, LEVEL).unwrap().0;
    assert_index_eq(inc.area_index(), &partial, "after remove");
    for x in [100f32, 700., 2000., 2600.] {
        assert_eq!(inc.resolve(x, 100.).unwrap(), want.resolve(x, 100.), "resident piece after remove x {x}");
    }
    // A per-piece assembly labelled with another piece index is refused.
    let a1 = assemble(&join_piece(&chunks[1]["layout"], 1), [1024, 1024], &ai, &mut reader).unwrap();
    assert!(PieceEnvironment::from_assembly(2, &a1, ACT, LEVEL).is_err(), "mislabelled piece refused");

    // Negative indices: chunk k joined at k-5 is the region translated by -3200.
    let mut neg = Vec::new();
    for (k, c) in chunks.iter().enumerate() {
        let i = k as i64 - 5;
        let a = assemble(&join_piece(&c["layout"], i), [1024, 1024], &ai, &mut reader).unwrap();
        let p = PieceEnvironment::from_assembly(i, &a, ACT, LEVEL).unwrap();
        assert_boxes_inside_own_piece(&p);
        neg.push(Arc::new(p));
    }
    let both = PieceEnvironmentSet::from_pieces(ACT, LEVEL, neg.iter().cloned().chain(pieces.iter().cloned())).unwrap();
    let bi = both.area_index();
    assert_eq!(bi.cells.len(), 2 * want.cells.len());
    for ((cx, cz), s) in &want.cells {
        assert_eq!(bi.cells.get(&(cx - 40, *cz)), Some(s), "negative cell {cx},{cz}");
    }
    assert_eq!(bi.cluster_biomes, want.cluster_biomes, "cluster references counted once per source");
    assert_eq!(bi.visual_boxes.len(), 2 * want.visual_boxes.len());
    let shifted = |b: &d2r_map::environment::VisualBox| {
        let mut b = b.clone();
        b.min[0] += 3200.;
        b.max[0] += 3200.;
        b
    };
    // Box order: preset boxes of -5..4, then cluster boxes (region-5 has preset boxes only).
    for (k, wb) in want.visual_boxes.iter().enumerate() {
        let nb = shifted(&bi.visual_boxes[k]);
        assert_eq!((nb.entity.as_str(), nb.source.as_str(), nb.filename.as_str(), nb.priority), (wb.entity.as_str(), wb.source.as_str(), wb.filename.as_str(), wb.priority));
        for a in 0..3 {
            assert!((nb.min[a] - wb.min[a]).abs() < 1e-3 && (nb.max[a] - wb.max[a]).abs() < 1e-3, "negative box {k}");
        }
        assert_eq!(j(&bi.visual_boxes[k + want.visual_boxes.len()]), j(wb));
    }
    let mut cells_checked = 0;
    for cx in 0..40 {
        for cz in -1..9 {
            let (x, z) = (cx as f32 * 80. + 40., cz as f32 * 80. + 40.);
            let w = want.resolve(x, z);
            let g = both.resolve(x - 3200., z).unwrap();
            assert_eq!(g.biome, w.biome);
            let shift = |s: &BiomeSource| match s {
                BiomeSource::Preset { cell, preset } => BiomeSource::Preset { cell: [cell[0] + 40, cell[1]], preset: preset.clone() },
                BiomeSource::ActTable { cell, act } => BiomeSource::ActTable { cell: [cell[0] + 40, cell[1]], act: *act },
            };
            assert_eq!(shift(&g.source), w.source, "negative resolve cell {cx},{cz}");
            assert_eq!(g.visual_box.is_some(), w.visual_box.is_some());
            assert_eq!(both.resolve(x, z).unwrap(), AreaEnvironment { visual_box: w.visual_box.map(|b| b + want.visual_boxes.len()), ..w });
            cells_checked += 1;
        }
    }
    eprintln!("pieces -5..4: {} cells, {} boxes; {cells_checked} translated cell resolves equal", bi.cells.len(), bi.visual_boxes.len());
}

#[test]
#[ignore = "reads the retained region-5 world capture outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn producer_records_feed_piece_environment() {
    let r = root();
    let e = r.join("artifacts/blood-moor-endless151");
    let region = e.join("pipeline17/region-5/assembly.json");
    assert!(region.exists(), "missing private input: pipeline17 region-5 absent");
    let want = AreaIndex::from_assembly(&std::fs::read(&region).unwrap(), ACT, LEVEL).unwrap();
    let tables = LayoutTables::load(&mut Roots::layout(&r).unwrap()).unwrap();
    let inp = inputs(&r);
    let shared = AssemblyShared { catalog: inp.catalog, presets: inp.presets };
    let mut roots = Roots::from_window_sources(&r).unwrap();
    let mut reader = DefinitionReader::new(&mut roots);
    let cfg = WorldConfig::default();
    let mut set = PieceEnvironmentSet::new(ACT, LEVEL).unwrap();
    for i in -3..5i64 {
        let mut rec = select_piece(&tables, &cfg, i).unwrap();
        assemble_piece(&mut rec, &shared, &mut reader).unwrap();
        let t = Instant::now();
        let p = PieceEnvironment::from_record(&rec, ACT, LEVEL).unwrap();
        let dt = t.elapsed();
        assert!(p.area.cells.keys().all(|c| c.0.div_euclid(PIECE_CELLS) as i64 == i), "piece {i} cells inside piece");
        assert!(p.area.cells.values().all(|s| p.area.preset_biome[s] == want.level_biome), "piece {i} presets name act1_outdoors");
        assert_boxes_inside_own_piece(&p);
        eprintln!("record piece {i} (seed {} attempt {}): {} cells, {} boxes, env in {dt:?}", rec.layout_seed, rec.attempt, p.area.cells.len(), p.area.visual_boxes.len());
        set.insert(Arc::new(p)).unwrap();
    }
    // The 0..4 part of the joined index equals region-5; -3..-1 only add cells/boxes left of x 0.
    let g = set.area_index();
    let mine: std::collections::BTreeMap<_, _> = g.cells.iter().filter(|(c, _)| c.0 >= 0).map(|(c, s)| (*c, s.clone())).collect();
    assert_eq!(mine, want.cells, "record path cells 0..4");
    let pos = Value::Array(g.visual_boxes.iter().filter(|b| b.min[0] >= 0.).map(j).collect());
    assert_eq!(pos, j(&want.visual_boxes), "record path boxes 0..4");
    for x in (0..3200).step_by(20) {
        for z in (0..640).step_by(20) {
            let (x, z) = (x as f32 + 0.5, z as f32 + 0.5);
            let (a, w) = (set.resolve(x, z).unwrap(), want.resolve(x, z));
            assert_eq!((a.biome, a.source), (w.biome, w.source), "record resolve {x},{z}");
            assert_eq!(a.visual_box.map(|k| j(&g.visual_boxes[k])), w.visual_box.map(|k| j(&want.visual_boxes[k])));
        }
    }
    assert!(set.resolve(-1920. - 1., 10.).is_err(), "piece -4 not resident");
    eprintln!("record path -3..4: {} cells, {} boxes; 0..4 equal region-5", g.cells.len(), g.visual_boxes.len());
}

#[test]
fn preset_biome_does_not_require_a_transform_for_source_only_rows() {
    let source = "data/hd/env/preset/example.json";
    let mut assembly = serde_json::json!({
        "biomes": [{
            "source": source, "biomeFilename": "example_biome.json", "perTileBiomeOverrides": []
        }],
        "entities": [
            {
                "entity": "preset metadata",
                "transformChain": [{"source": source, "transform": null}],
                "components": [],
                "placement": {"kind": "preset", "cell": [2, 1]}
            },
            {
                "entity": "authored visual box",
                "transformChain": [{
                    "source": source,
                    "transform": {
                        "position": {"x": 1.0, "y": 2.0, "z": 3.0},
                        "orientation": {"x": 0.0, "y": 0.0, "z": 0.0, "w": 1.0},
                        "scale": {"x": 2.0, "y": 1.0, "z": 3.0}
                    }
                }],
                "offsetWorld": [160.0, 0.0, 80.0],
                "components": [{
                    "type": "VisualDataBoxDefinitionComponent",
                    "min": {"x": 0.0, "y": 0.0, "z": 0.0},
                    "max": {"x": 4.0, "y": 5.0, "z": 6.0},
                    "filename": "example_day.json"
                }],
                "placement": {"kind": "preset", "cell": [2, 1]}
            }
        ]
    });
    let piece = PieceEnvironment::from_assembly(0, &assembly, 4, 109).unwrap();
    let area = piece.area.resolve(162.0, 84.0);
    assert_eq!(area.source, BiomeSource::Preset { cell: [2, 1], preset: source.into() });
    assert_eq!(area.biome, "example_biome.json");
    assert_eq!(area.visual_box, Some(0));
    let visual_box = &piece.area.visual_boxes[0];
    assert_eq!(visual_box.min, [161.0, 2.0, 83.0]);
    assert_eq!(visual_box.max, [169.0, 7.0, 101.0]);

    let transform = &mut assembly["entities"][1]["transformChain"][0]["transform"];
    *transform = serde_json::Value::Null;
    let error = PieceEnvironment::from_assembly(0, &assembly, 4, 109).unwrap_err();
    assert!(matches!(error, d2r_map::environment::Error::Invalid(reason) if reason == "visual box without transform"));

    assembly["entities"][1]["transformChain"][0]["transform"] = serde_json::json!({});
    let error = PieceEnvironment::from_assembly(0, &assembly, 4, 109).unwrap_err();
    assert!(matches!(error, d2r_map::environment::Error::Json(_, _)));
}
