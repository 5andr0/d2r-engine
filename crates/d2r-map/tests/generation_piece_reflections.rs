//! 908 per-piece reflective planes vs the 893 region path over from_window_sources
//! region-5 `assembly.json` (CPU test on original data; skips if absent).
use d2r_map::generation::assembly::*;
use d2r_map::generation::piece_reflections::*;
use d2r_map::reflective_planes::{self as rp, PlaneCensus, PlacedPlanes};
use serde_json::Value;
use std::path::PathBuf;
use std::time::Instant;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}
fn read(p: PathBuf) -> Value {
    serde_json::from_slice(&std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).unwrap()
}
/// Everything but the record label (region-wide index vs piece-local index).
fn same(a: &PlacedPlanes, b: &PlacedPlanes) -> bool {
    a.model == b.model && a.translation == b.translation && a.scale == b.scale && a.planes == b.planes
}
fn same_collected(a: &rp::Collected, b: &rp::Collected) -> bool {
    a.records == b.records && a.entities.len() == b.entities.len() && a.overflow == b.overflow && a.merged == b.merged
}

#[test]
#[ignore = "reads the retained region-5 world capture outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn pieces_match_region5_reflective_planes() {
    let r = root();
    let e = r.join("artifacts/blood-moor-endless151");
    let region = e.join("pipeline17/region-5/assembly.json");
    assert!(region.exists(), "missing private input: region-5 inputs absent");
    // Region path (893 census exactly as the 878/906 hosts build it).
    let roots = PlaneModels::host_roots(&r);
    let t = Instant::now();
    let bytes = std::fs::read(&region).unwrap();
    let census = PlaneCensus::classify(&bytes, |m| {
        for d in &roots {
            if let Ok(b) = std::fs::read(d.join(m)) {
                return Ok(rp::model_planes(&b)?);
            }
        }
        Err(rp::Error::Model { path: m.into(), message: "absent".into() })
    })
    .unwrap();
    eprintln!("region census: {} plane models, {} placed, {:?}", census.plane_models.len(), census.placed.len(), t.elapsed());

    // Per-piece path from the Rust assembly product.
    let catalog = InstalledCatalog::from_paths(d2r_assets::gamefiles::require().paths().map(str::to_owned));
    let presets = PresetFiles::from_lvlprest_txt(
        &String::from_utf8(d2r_assets::gamefiles::require().read_io("data/global/excel/lvlprest.txt").unwrap()).unwrap(),
    )
    .unwrap();
    let mut src = Roots::from_window_sources(&r).unwrap();
    let inputs = AssemblyInputs { catalog: &catalog, presets: &presets };
    let mut reader = DefinitionReader::new(&mut src);
    let models = PlaneModels::from_roots(roots.clone());
    let mut pieces = vec![];
    let mut layout0 = None;
    for i in 0..5i64 {
        let chunk = read(e.join(format!("pipeline17/source-world/pieces/chunk-{i}.json")));
        let a = assemble(&join_piece(&chunk["layout"], i), [1024, 1024], &inputs, &mut reader).unwrap();
        let t = Instant::now();
        let p = PiecePlanes::from_assembly(i, &a, &models).unwrap();
        let dt = t.elapsed();
        p.check_reach().unwrap();
        eprintln!("piece {i}: {} plane placements, x {:?}, {:?} (models cached {})", p.placed.len(), p.x_range, dt, models.len());
        if i == 0 {
            layout0 = Some(chunk["layout"].clone());
        }
        pieces.push(p);
    }
    // Model planes are shared, not copied, across pieces.
    let a0 = &pieces[0].placed[0];
    let shared = pieces.iter().flat_map(|p| &p.placed).filter(|q| q.model == a0.model).all(|q| std::sync::Arc::ptr_eq(&q.planes, &a0.planes));
    assert!(shared, "model planes Arc-shared");
    assert_eq!(models.len(), census.models, "distinct models decoded");

    // All planes: recombined region order equals the census placements.
    let world = world_placed(pieces.iter().rev());
    assert_eq!(world.len(), census.placed.len(), "placed count");
    for (k, (g, w)) in world.iter().zip(&census.placed).enumerate() {
        assert!(same(g, w), "placed[{k}]: {g:?} vs {w:?}");
    }
    let all_w = rp::collect(census.placed.iter(), |_| true).unwrap();
    let all_g = rp::collect(world.iter(), |_| true).unwrap();
    assert!(same_collected(&all_g, &all_w), "whole-region collection {all_g:?} vs {all_w:?}");
    eprintln!("all planes equal: {} placed; whole-region records {}, merged {}", world.len(), all_w.records.len(), all_w.merged);

    // Per window: all 80 region windows, pieces p-1..=p+1 that exist in region-5.
    let t = Instant::now();
    let mut nonempty = 0;
    let mut windows = 0;
    for x in (0..320).step_by(16) {
        for z in (0..64).step_by(16) {
            let need = needed_pieces(x, z).unwrap();
            let sel = pieces.iter().filter(|p| need.contains(&p.index));
            let got = window_placed(sel.clone(), x, z).unwrap();
            let want = census.in_bounds(window_bounds(x, z));
            assert_eq!(got.len(), want.len(), "window {x}-{z} count");
            for (g, w) in got.iter().zip(&want) {
                assert!(same(g, w), "window {x}-{z}: {g:?} vs {w:?}");
            }
            let cg = collect_window(sel, x, z).unwrap();
            let cw = rp::collect(want.iter().copied(), |_| true).unwrap();
            assert!(same_collected(&cg, &cw), "window {x}-{z} collection");
            nonempty += usize::from(!got.is_empty());
            windows += 1;
        }
    }
    eprintln!("windows equal: {windows} ({nonempty} with planes), {:?} total", t.elapsed());

    // Unbounded keys: piece -1 = chunk-0 layout joined at -1 is piece 0 shifted by -640 HD.
    let a = assemble(&join_piece(layout0.as_ref().unwrap(), -1), [1024, 1024], &inputs, &mut reader).unwrap();
    let m = PiecePlanes::from_assembly(-1, &a, &models).unwrap();
    m.check_reach().unwrap();
    assert_eq!(m.placed.len(), pieces[0].placed.len());
    for (g, w) in m.placed.iter().zip(&pieces[0].placed) {
        let mut t = w.translation;
        t[0] -= 640.;
        assert_eq!((g.class, g.row, &g.model, g.translation, g.scale), (w.class, w.row, &w.model, t, w.scale));
    }
    let (w0, wm) = (window_placed([&pieces[0]], 16, 16).unwrap(), window_placed([&m], 16 - 64, 16).unwrap());
    assert_eq!(w0.len(), wm.len());
    assert!(window_placed([&m], -64, 16).unwrap().len() > 0 || m.placed.is_empty());
    assert!(needed_pieces(-1, 16).unwrap() == (-2..=0) && needed_pieces(0, 64).is_err());
    eprintln!("negative piece -1: {} placements, window -48-16 {} planes", m.placed.len(), wm.len());
}
