//! terrain_packet: biome stems of the Rogue Encampment and Blood Moor tiles (coldplains's
//! `PieceFloors::tile_biomes` through the window engine's plan piece), and how many ring windows
//! (18x18 tiles at a 16-tile step, `terrain_cache::RING_TILES`) of each level hold more than one stem (the two-biome case of the terrain base packet).
//!
//! Needs GameFiles (`D2R_GAME_FILES`, `D2R_CASCLIB`) and `D2R_WINDOW_FIXTURE_ROOT`; ignored by default. Run:
//! `cargo test -p d2r-map --profile iter --test terrain_camp_moor -- --ignored --nocapture`.
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator, level_ref};
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine};
use d2r_map::generation::world::WorldConfig;
use d2r_map::generation::terrain_cache::RING_TILES as RING;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

#[test]
#[ignore = "needs D2R_GAME_FILES (installed game storage); run alone"]
fn camp_and_moor_biome_stems() -> Result<(), Box<dyn std::error::Error>> {
    d2r_assets::gamefiles::require();
    let r = root();
    let mut seeds = SeedGenerator::open(&r)?;
    let seed_list: Vec<u32> = std::env::var("D2R_TERRAIN_SEEDS")
        .ok()
        .map(|s| s.split(',').filter_map(|x| x.trim().parse().ok()).collect())
        .unwrap_or_else(|| vec![3101, 151, 1, 0x1234_5678]);
    for seed in seed_list {
        for name in ["rogue-encampment", "blood-moor"] {
            let id = level_ref(name).unwrap();
            let plan = match seeds.level_plan(UserSeed::CommandLine(seed), 0, id, &PlanOptions { variation: None }) {
                Ok(p) => p.plan,
                Err(e) => {
                    eprintln!("seed {seed} {name}: no plan: {e}");
                    continue;
                }
            };
            let (origin, cells) = (plan.origin_tiles, plan.size_cells);
            let tiles = [cells[0] as i64 * 8, cells[1] as i64 * 8];
            let compute = Arc::new(RetainedRingFiles::region5(&r)?);
            let inputs = ProducerInputs::from_window_sources(&r, WorldConfig::default(), compute)?.with_plan(plan)?;
            let engine = WindowEngine::new(inputs, EngineConfig::default());
            let p = match engine.piece(0) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("seed {seed} {name}: piece 0 refused: {e}");
                    continue;
                }
            };
            let mut stems: BTreeMap<&str, usize> = BTreeMap::new();
            for b in p.biomes.values() {
                *stems.entry(&**b).or_default() += 1;
            }
            let roomless = (tiles[0] * tiles[1]) as usize - p.biomes.len();
            let (mut windows, mut mixed) = (0, Vec::new());
            for z in (0..tiles[1]).step_by(16) {
                for x in (0..tiles[0]).step_by(16) {
                    let mut s = BTreeSet::new();
                    for dz in 0..RING {
                        for dx in 0..RING {
                            if let Some(b) = p.biomes.get(&[x + dx, z + dz]) {
                                s.insert(&**b);
                            }
                        }
                    }
                    windows += 1;
                    if s.len() > 1 {
                        mixed.push(format!("[{x},{z}] {s:?}"));
                    }
                }
            }
            eprintln!(
                "seed {seed} {name} (level {id}): origin {origin:?} tiles {tiles:?}; stems {stems:?}; room-less tiles {roomless}; {windows} windows, {} mixed {mixed:?}",
                mixed.len()
            );
        }
    }
    Ok(())
}

/// The window producer asks for the base packet of the window's own biome: staged windows of
/// Den of Evil (act1_caves), the Crypt (act1_crypt) and Far Oasis (act2_outdoors) make that
/// biome's packet; Cold Plains makes none (act1_outdoors stays the start packet).
#[test]
#[ignore = "needs D2R_GAME_FILES (installed game storage); run alone"]
fn windows_request_their_own_biome() -> Result<(), Box<dyn std::error::Error>> {
    use d2r_map::generation::stream_source::WindowKey;
    d2r_assets::gamefiles::require();
    let r = root();
    let mut seeds = SeedGenerator::open(&r)?;
    for (name, want) in [("cold-plains", None), ("den-of-evil", Some("act1_caves")), ("crypt", Some("act1_crypt")), ("far-oasis", Some("act2_outdoors"))] {
        let id = level_ref(name).unwrap();
        let plan = seeds.level_plan(UserSeed::CommandLine(3101), 0, id, &PlanOptions { variation: None })?.plan;
        let tiles = [plan.size_cells[0] as i64 * 8, plan.size_cells[1] as i64 * 8];
        let compute = Arc::new(RetainedRingFiles::region5(&r)?);
        let inputs = ProducerInputs::from_window_sources(&r, WorldConfig::default(), compute)?.with_plan(plan)?;
        let engine = WindowEngine::new(inputs, EngineConfig::default());
        let (mut staged, mut refused) = (0, BTreeMap::<String, usize>::new());
        for z in (0..tiles[1]).step_by(16) {
            for x in (0..tiles[0]).step_by(16) {
                match engine.stage(WindowKey::new(x, z)?) {
                    Ok(Some(_)) => staged += 1,
                    Ok(None) => {}
                    Err(e) => *refused.entry(e.to_string().split(": ").skip(2).collect::<Vec<_>>().join(": ")).or_default() += 1,
                }
            }
        }
        let resident = engine.inputs().terrain_bases.resident();
        eprintln!("{name}: {staged} windows staged, refused {refused:?}; biome packets made {resident:?}");
        let made: Vec<&str> = resident.iter().map(|s| &**s).collect();
        assert_eq!(made, want.into_iter().collect::<Vec<_>>(), "{name}");
        assert!(staged > 0, "{name}: no window staged");
    }
    Ok(())
}
