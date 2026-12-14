//! The Rogue Encampment's models reach the camp windows.
//!
//! The camp is one preset instance of 7x5 DRLG rooms (56x40 tiles). Its 2978 HD placements
//! share one `offsetWorld` (the instance origin). The window scene used to own every one of
//! them by that origin (seed 3101, joined camp + Blood Moor: window 32-0, a void window that is
//! never produced), so the camp windows held 0 Standard draws. The scene now owns each model of
//! a preset of several rooms (placement `sizeTiles`) by the room that holds it.
//!
//! GameFiles test (fails without `D2R_GAME_FILES`): seed 3101, joined plan, CPU only. The ring
//! outputs are a copy of window 224-16's (count only; the bank draws do not read them).
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
use d2r_map::generation::window_packets::{RingOutputs, WindowScene, retained_ring_dir, prepare_window};
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine};
use d2r_map::generation::world::WorldConfig;
use std::path::PathBuf;
use std::sync::Arc;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

#[test]
#[ignore = "reads the generated region-5 pipeline17 terrain outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn camp_models_reach_the_camp_windows() -> Result<(), Box<dyn std::error::Error>> {
    // The generated host artifact (offline from_window_sources scripts, wiki Technical/Endless map generator) is optional.
    let endless = root().join("artifacts/blood-moor-endless151/pipeline17/region-5/terrain");
    assert!(endless.is_dir(), "missing private input: host artifact blood-moor-endless/pipeline17 missing ({})", endless.display());
    d2r_assets::gamefiles::require();
    let root = root();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
    let (catalog, window_inputs) = (inputs.window.catalog.clone(), inputs.window.clone());
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: d2r_map::generation::window_producer::variation_factory(inputs.source.clone()) };
    let j = g.joined_plan(UserSeed::CommandLine(3101), 0, &[1, 2], &opts)?;
    assert_eq!(j.levels[0].offset_tiles, [40, 0]);
    // The camp instance carries its size in the layout tile and the preset provenance.
    let layout = j.plan.to_layout(g.tables())?;
    assert_eq!(layout.tiles[0].size_tiles, Some([56, 40]));
    assert!(layout.tiles[1..].iter().all(|t| t.size_tiles.is_none_or(|s| s[0] > 8 || s[1] > 8)));
    let engine = WindowEngine::new(inputs.with_plan(j.plan.clone())?, EngineConfig::default());
    let piece = engine.piece(0)?;
    let a = piece.record.assembly.as_ref().ok_or("not assembled")?;
    let camp: Vec<_> = a.placements.iter().filter(|p| p.placement.value["cell"] == serde_json::json!([5, 0]) && p.placement.is_preset()).collect();
    assert_eq!(camp.len(), 2978);
    assert!(camp.iter().all(|p| p.placement.value["sizeTiles"] == serde_json::json!([56, 40])));
    let scene = WindowScene::from_pieces(catalog, &[&**a])?;
    let owned = |x: i32, z: i32| scene.owned([x, z]).count();
    // Camp windows (plan tiles x 40..96, z 0..40): window 32-0 keeps the one model of the
    // instance's first room column whose room lies left of x 48; the rest move into the camp.
    assert_eq!(owned(32, 0), 1, "the instance origin window no longer owns the camp");
    let camp_windows = [[48, 0], [64, 0], [80, 0], [48, 16], [64, 16], [80, 16], [48, 32], [64, 32], [80, 32]];
    for [x, z] in camp_windows {
        assert!(owned(x, z) > 0, "camp window {x}-{z} owns no placement");
    }
    // The player window of the showcase: Standard draws in the bank packet.
    let dir = retained_ring_dir(&root, [224, 16]);
    let f = |n: &str| -> Result<Arc<[u8]>, std::io::Error> { Ok(std::fs::read(dir.join(n))?.into()) };
    let ring = RingOutputs::new(f("u4.d12")?, f("u5.d12")?, f("u6.d12")?, f("u7.d12")?)?;
    let d = prepare_window(&window_inputs, &scene, [64, 16], &ring, "")?;
    eprintln!("window 64-16: owned {} placements, {} bank draws, {} parts WITHHELD", owned(64, 16), d.bank_stats.draws, d.bank_stats.skipped);
    assert!(d.bank_stats.draws > 0, "window 64-16 has no Standard draws");
    Ok(())
}
