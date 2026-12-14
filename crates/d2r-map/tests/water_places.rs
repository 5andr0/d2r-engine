//! water_materials (B3): the WaterMaterial placements of the seed-3101 Rogue Encampment + Blood Moor
//! joined plan (the viewer's `--seed 3101 --level rogue-encampment+blood-moor`), listed by
//! `window_packets::water_materials::forward_places` over every plan window, and the original river
//! sections of each placed model. CPU only (region5 ring files, no GPU device).
//!
//! Needs GameFiles (`D2R_GAME_FILES`, `D2R_CASCLIB`) and `D2R_WINDOW_FIXTURE_ROOT`; ignored by default. Run:
//! `cargo test -p d2r-map --profile iter --test water_places -- --ignored --nocapture`.
use d2r_map::generation::model_import::ModelRoots;
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator, level_refs};
use d2r_map::generation::window_packets::water_materials as w;
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine, variation_factory};
use d2r_map::generation::world::WorldConfig;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

#[test]
#[ignore = "needs D2R_GAME_FILES (installed game storage); run alone"]
fn seed3101_camp_moor_water_places() -> Result<(), Box<dyn std::error::Error>> {
    d2r_assets::gamefiles::require();
    let r = root();
    let seed: u32 = std::env::var("D2R_WATER_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(3101);
    let level = std::env::var("D2R_WATER_LEVEL").unwrap_or_else(|_| "rogue-encampment+blood-moor".into());
    let compute = Arc::new(RetainedRingFiles::region5(&r)?);
    let inputs = ProducerInputs::from_window_sources(&r, WorldConfig::default(), compute)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let ids = level_refs(&level).ok_or("level names")?;
    let j = SeedGenerator::open(&r)?.joined_plan(UserSeed::CommandLine(seed), 0, &ids, &opts)?;
    for l in &j.levels {
        eprintln!("level {} '{}' offset tiles {:?} size tiles {:?}", l.level, l.name, l.offset_tiles, l.size_tiles);
    }
    let cells = j.plan.size_cells;
    let tiles = [cells[0] as i32 * 8, cells[1] as i32 * 8];
    let engine = WindowEngine::new(inputs.with_plan(j.plan)?, EngineConfig::default());
    let hood = engine.neighbourhood(0)?;
    let scene = hood.scene.as_ref().map_err(|e| e.clone())?;
    let keys: Vec<[i32; 2]> = (0..tiles[1]).step_by(16).flat_map(|z| (0..tiles[0]).step_by(16).map(move |x| [x, z])).collect();
    let places = w::forward_places(scene, keys.iter().copied(), w::WATER);
    let glass = w::forward_places(scene, keys.iter().copied(), w::GLASS);
    let mut by_model: BTreeMap<&str, usize> = BTreeMap::new();
    for p in &places {
        *by_model.entry(&p.model).or_default() += 1;
        eprintln!("water {} at [{:.1}, {:.2}, {:.1}] visible {:#x} window {:?} entity {}", p.model, p.world[3][0], p.world[3][1], p.world[3][2], p.visible, p.window, p.entity);
    }
    eprintln!("{} water placements {by_model:?}; {} glass placements", places.len(), glass.len());
    let models = ModelRoots::endless(&r);
    for m in by_model.keys() {
        let wm = w::read_water_model(m, &models.read(m)?)?;
        let n: usize = wm.meshes.iter().map(|x| x.sections.len()).sum();
        eprintln!("{m}: {n} sections, {} withheld {:?}", wm.withheld.len(), wm.withheld);
        assert!(n > 0, "{m}: no WaterMaterial section");
    }
    assert!(!places.is_empty(), "seed {seed} {level}: no WaterMaterial placement");
    Ok(())
}
