//! 908 per-piece map VFX placements vs the 887 region path over from_window_sources region-5
//! `assembly.json` (`map_vfx::decode_assembly` / `WindowVfx::build`), plus the anchor
//! convention for negative pieces. Reads data from the main repo; skips if absent.
use d2r_map::generation::assembly::*;
use d2r_map::generation::layout::LayoutTables;
use d2r_map::generation::piece_vfx::*;
use d2r_map::generation::world::{AssemblyShared, WorldConfig, assemble_piece, select_piece};
use d2r_map::map_vfx::{self, WindowKey, WindowVfx};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}
fn read(p: PathBuf) -> Value {
    serde_json::from_slice(&std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).unwrap()
}
fn anchor() -> [f64; 3] {
    anchor_from_proof_json(&std::fs::read(root().join("artifacts/developer-update43/bank45/shore27/anchor-proof.json")).unwrap())
        .unwrap()
}
fn presets() -> PresetFiles {
    PresetFiles::from_lvlprest_txt(&String::from_utf8(d2r_assets::gamefiles::require().read_io("data/global/excel/lvlprest.txt").unwrap()).unwrap()).unwrap()
}
fn catalog() -> InstalledCatalog {
    InstalledCatalog::from_paths(d2r_assets::gamefiles::require().paths().map(str::to_owned))
}
/// The 80 region-5 windows: x 0..320, z 0..64 tiles, step 16.
fn region_windows() -> Vec<WindowKey> {
    (0..320).step_by(16).flat_map(|x| (0..64).step_by(16).map(move |z| (x, z))).collect()
}

#[test]
#[ignore = "reads the retained region-5 world capture outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn pieces_equal_region5_path() {
    let r = root();
    let e = r.join("artifacts/blood-moor-endless151");
    let region = e.join("pipeline17/region-5/assembly.json");
    assert!(region.exists(), "missing private input: {} absent", region.display());
    let anchor = anchor();
    let t = Instant::now();
    let bytes = std::fs::read(&region).unwrap();
    let reg: Value = serde_json::from_slice(&bytes).unwrap();
    let want_all = map_vfx::decode_assembly(&reg, anchor).unwrap();
    let windows = region_windows();
    let want = WindowVfx::build(&bytes, anchor, &windows).unwrap();
    eprintln!("region path: {} placements, {} in 80 windows ({:?})", want_all.len(), want.total(), t.elapsed());
    assert_eq!(want.assembly_sha256, "102bbf4e0b26354a60cbac08eb2800404e4d417b2d687fd8cc3648eb8a78f05e");
    assert_eq!(want_all.len(), 234);
    assert_eq!(want.total(), 234, "every region placement is owned by one of the 80 windows");
    drop(reg);

    let (catalog, presets) = (catalog(), presets());
    let inputs = AssemblyInputs { catalog: &catalog, presets: &presets };
    let mut roots = Roots::from_window_sources(&r).unwrap();
    let mut reader = DefinitionReader::new(&mut roots);
    let mut pieces = Vec::new();
    for i in 0..5i64 {
        let chunk = read(e.join(format!("pipeline17/source-world/pieces/chunk-{i}.json")));
        let a = assemble(&join_piece(&chunk["layout"], i), [1024, 1024], &inputs, &mut reader).unwrap();
        let t = Instant::now();
        let p = PieceVfx::from_assembly(i, &a, anchor).unwrap();
        let dt = t.elapsed();
        assert!(p.spill_windows().is_empty(), "piece {i} spills into {:?}", p.spill_windows());
        let presets = p.placements.iter().filter(|x| x.preset).count();
        eprintln!(
            "piece {i}: {} placements ({presets} preset), {} windows, decode {dt:?}, rows sha {}",
            p.placements.len(),
            p.windows().len(),
            &p.vfx_rows_sha256[..16]
        );
        pieces.push(Arc::new(p));
    }
    let refs: Vec<&PieceVfx> = pieces.iter().map(|p| p.as_ref()).collect();

    // All 234 in region order, bit-equal (window, identity, file, matrix).
    let got_all = merged_placements(&refs);
    assert_eq!(got_all.len(), want_all.len());
    for (k, (g, w)) in got_all.iter().zip(&want_all).enumerate() {
        assert_eq!(g, w, "placement {k}");
    }

    // Per window, all 80: index and the per-window neighbour merge.
    let t = Instant::now();
    let got = build_window_vfx(&refs, &windows);
    eprintln!("build_window_vfx over 80 windows: {:?}", t.elapsed());
    assert_eq!(got.windows, want.windows);
    let mut per_window_us = Vec::new();
    for w in &windows {
        let near: Vec<&PieceVfx> =
            window_pieces(*w).iter().filter_map(|i| pieces.iter().find(|p| p.piece == *i)).map(|p| p.as_ref()).collect();
        let t = Instant::now();
        let rows = window_placements(*w, &near);
        per_window_us.push(t.elapsed().as_secs_f64() * 1e6);
        assert_eq!(rows.as_slice(), want.placements(*w), "window {}", map_vfx::window_name(*w));
    }
    per_window_us.sort_by(f64::total_cmp);
    eprintln!("window_placements: median {:.1} us, max {:.1} us", per_window_us[40], per_window_us[79]);
    let nonempty: Vec<(String, usize)> = window_counts(&got).into_iter().filter(|(_, n)| *n > 0).collect();
    eprintln!("non-empty windows ({}): {nonempty:?}", nonempty.len());
    // The 887 traversal windows (25 placements).
    let traversal: Vec<usize> = ["224-16", "224-32", "240-16", "240-32", "256-16", "256-32", "272-16", "272-32"]
        .iter()
        .map(|w| got.placements(map_vfx::parse_window(w).unwrap()).len())
        .collect();
    assert_eq!(traversal, [3, 6, 2, 5, 0, 0, 5, 4]);

    // Thread-shared immutable pieces give the same windows.
    let handles: Vec<_> = windows
        .chunks(20)
        .map(|ws| {
            let (ws, ps) = (ws.to_vec(), pieces.clone());
            std::thread::spawn(move || {
                let refs: Vec<&PieceVfx> = ps.iter().map(|p| p.as_ref()).collect();
                ws.iter().map(|w| (*w, window_placements(*w, &refs))).collect::<Vec<_>>()
            })
        })
        .collect();
    for h in handles {
        for (w, rows) in h.join().unwrap() {
            assert_eq!(rows.as_slice(), want.placements(w));
        }
    }
    eprintln!("all 234 placements and all 80 windows equal the region path");
}

/// Anchor convention for negative pieces: the same layout joined at index i < 0 differs
/// from index 0 only by the x translation 640*i (offsetWorld) and the window key 64*i;
/// the anchor is added once to preset rows regardless of the sign. Also decodes real
/// Rust-upstream negative pieces (-2, -1) from the producer path.
#[test]
#[ignore = "reads the retained region-5 world capture outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn negative_pieces_anchor_convention() {
    let r = root();
    let e = r.join("artifacts/blood-moor-endless151");
    assert!(e.join("pipeline17/source-world/pieces/chunk-0.json").exists(), "missing private input: pipeline17 pieces absent");
    let anchor = anchor();
    let shared = AssemblyShared { catalog: catalog(), presets: presets() };
    let inputs = AssemblyInputs { catalog: &shared.catalog, presets: &shared.presets };
    let mut roots = Roots::from_window_sources(&r).unwrap();
    let mut reader = DefinitionReader::new(&mut roots);
    let chunk = read(e.join("pipeline17/source-world/pieces/chunk-0.json"));
    let base = PieceVfx::from_assembly(0, &assemble(&join_piece(&chunk["layout"], 0), [1024, 1024], &inputs, &mut reader).unwrap(), anchor)
        .unwrap();
    assert!(base.placements.iter().any(|p| p.preset), "piece 0 has preset VFX rows");
    for i in [-1i64, -3] {
        let moved =
            PieceVfx::from_assembly(i, &assemble(&join_piece(&chunk["layout"], i), [1024, 1024], &inputs, &mut reader).unwrap(), anchor)
                .unwrap();
        assert_eq!(moved.placements.len(), base.placements.len());
        assert!(moved.spill_windows().is_empty(), "piece {i} spill");
        let mut max_dx = 0f64;
        for (m, b) in moved.placements.iter().zip(&base.placements) {
            assert_eq!(m.preset, b.preset);
            assert_eq!(m.vfx.window, (b.vfx.window.0 + 64 * i as i32, b.vfx.window.1), "piece {i} window");
            assert_eq!((&m.vfx.entity, m.vfx.id, &m.vfx.filename), (&b.vfx.entity, b.vfx.id, &b.vfx.filename));
            assert_eq!(m.vfx.world[..3], b.vfx.world[..3], "linear part");
            assert_eq!(m.vfx.world[3][1..], b.vfx.world[3][1..], "y/z translation");
            let dx = (m.vfx.world[3][0] - (b.vfx.world[3][0] + 640.0 * i as f64)).abs();
            max_dx = max_dx.max(dx);
            assert!(m.vfx.window.0 < 0, "negative piece owns negative windows");
        }
        assert!(max_dx < 1e-9, "piece {i} x translation error {max_dx}");
        eprintln!("piece 0 layout joined at {i}: {} placements translated by {} HD, max |dx| {max_dx:e}", moved.placements.len(), 640 * i);
    }

    // Real negative pieces from the Rust upstream producer path.
    let tables = LayoutTables::load(&mut Roots::layout(&r).unwrap()).unwrap();
    let cfg = WorldConfig::default();
    for i in [-2i64, -1] {
        let mut rec = select_piece(&tables, &cfg, i).unwrap();
        assemble_piece(&mut rec, &shared, &mut reader).unwrap();
        let t = Instant::now();
        let p = PieceVfx::from_record(&rec, anchor).unwrap();
        let dt = t.elapsed();
        let lo = (i * 64) as i32;
        assert!(p.windows().iter().all(|w| (lo..lo + 64).contains(&w.0) && (0..64).contains(&w.1)), "piece {i} windows {:?}", p.windows());
        let idx = build_window_vfx(&[&p], &p.windows().into_iter().collect::<Vec<_>>());
        assert_eq!(idx.total(), p.placements.len());
        eprintln!(
            "producer piece {i} (seed {}, attempt {}): {} placements in windows {:?}, assembly {:?}, decode {dt:?}",
            rec.layout_seed,
            rec.attempt,
            p.placements.len(),
            window_counts(&idx),
            rec.assembly_time
        );
    }
}
