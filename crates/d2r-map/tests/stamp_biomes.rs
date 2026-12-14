//! Each tile's own biome in the terrain stamp records
//! (`StampSet::window_records_biomes` with `PieceFloors::tile_biomes`).
//!
//! * `region5_per_tile_biomes_equal_the_fixture`: the from_window_sources region-5 windows stay
//!   byte-identical when every tile takes its room's biome instead of the fixed
//!   `act1_outdoors` (Act I outdoors). Reads the extracted data; skips when absent.
//! * `levels_take_their_own_biome_stamps` (GameFiles, ignored): seed 3101 plans of Act I
//!   outdoors, caves, crypt and Act II levels; every stamp written lies on a tile of its own
//!   `biomeName`, and the cave, crypt and Act II levels now have stamped windows.
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator, level_ref};
use d2r_map::generation::stamps::*;
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine};
use d2r_map::generation::world::WorldConfig;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

fn read(p: PathBuf) -> Value {
    serde_json::from_slice(&std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).unwrap()
}

/// Every stamp entry of `block` lies on a tile whose biome is the stamp's `biomeName`.
fn check_biomes(set: &StampSet, key: [i64; 2], block: &[u8], biomes: &HashMap<[i64; 2], Arc<str>>, label: &str) {
    for k in 0..GRID * GRID {
        let tile = [key[0] + (k % GRID) as i64, key[1] + (k / GRID) as i64];
        for r in tile_ranks(block, k) {
            let s = &set.stamps[r as usize];
            assert_eq!(Some(s.biome.as_str()), biomes.get(&tile).map(|b| &**b), "{label}: window {key:?} tile {tile:?} stamp {}", s.entity);
        }
    }
}

#[test]
#[ignore = "reads the retained region-5 world capture outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn region5_per_tile_biomes_equal_the_fixture() -> std::result::Result<(), Box<dyn std::error::Error>> {
    // The from_window_sources stamp windows were made with the forward visit order.
    d2r_map::generation::stamp_order::pin_forward();
    let r = root();
    let region = r.join("artifacts/blood-moor-endless151/pipeline17/region-5");
    d2r_assets::gamefiles::require();
    assert!(region.join("terrain/stamp-windows.json").exists(), "missing private input: pipeline17 region-5 absent");
    let compute = Arc::new(RetainedRingFiles::region5(&r)?);
    let inputs = ProducerInputs::from_window_sources(&r, WorldConfig::default(), compute)?;
    let anchor = inputs.anchor;
    let engine = WindowEngine::new(inputs, EngineConfig { max_pieces: 5, max_neighbourhoods: 1 });
    let pieces: Vec<_> = (0..5i64).map(|i| engine.piece(i)).collect::<std::result::Result<_, _>>()?;
    let mut biomes: HashMap<[i64; 2], Arc<str>> = HashMap::new();
    for p in &pieces {
        biomes.extend(p.biomes.iter().map(|(t, b)| (*t, b.clone())));
    }
    let kinds: BTreeMap<&str, usize> = biomes.values().fold(BTreeMap::new(), |mut m, b| {
        *m.entry(&**b).or_default() += 1;
        m
    });
    let docs: Vec<_> = pieces.iter().map(|p| p.record.assembly.as_deref().expect("assembled")).collect();
    let set = StampSet::from_pieces(&docs, ORIGIN_TILE, anchor, 0)?;
    let receipt = read(region.join("terrain/stamp-windows.json"));
    let (mut n, mut equal, mut roomless) = (0, 0, BTreeMap::new());
    for w in receipt["windows"].as_array().unwrap() {
        let key = [w["offset"][0].as_i64().unwrap(), w["offset"][1].as_i64().unwrap()];
        let got = set.window_records_biomes(key, &biomes);
        let want = std::fs::read(region.join(w["file"].as_str().unwrap()))?;
        assert_eq!(set.window_records(key), want, "window {key:?}: the fixture path is unchanged");
        // Room tiles: byte-identical. A tile no room covers has no biome object and takes no
        // stamp; the fixture gives it `act1_outdoors` (AUTHORED host rule).
        for k in 0..GRID * GRID {
            let tile = [key[0] + (k % GRID) as i64, key[1] + (k / GRID) as i64];
            let rec = k * TILE_RECORD_BYTES..(k + 1) * TILE_RECORD_BYTES;
            if got[rec.clone()] == want[rec.clone()] {
                continue;
            }
            assert!(!biomes.contains_key(&tile), "window {key:?}: room tile {tile:?} ({:?}) differs from the fixture", biomes.get(&tile));
            assert_eq!(tile_counts(&got)[k], 0, "window {key:?}: room-less tile {tile:?} takes a stamp");
            *roomless.entry([tile[0].div_euclid(8), tile[1].div_euclid(8)]).or_insert(0usize) += 1;
        }
        equal += (got == want) as usize;
        check_biomes(&set, key, &got, &biomes, "region-5");
        n += 1;
    }
    let tiles: usize = roomless.values().sum();
    eprintln!(
        "region-5: {n} windows, {equal} byte-identical; every room tile identical ({kinds:?}); {tiles} room-less tile records lose the fixture stamps, cells {:?}; {} stamps",
        roomless.keys().collect::<Vec<_>>(),
        set.stamps.len()
    );
    // Every difference lies in the empty corner cells of the corridor pieces.
    assert!(roomless.keys().all(|c| c[1] == 0 || c[1] >= 6), "{roomless:?}");
    Ok(())
}

#[test]
#[ignore = "needs D2R_GAME_FILES (installed game storage); run alone"]
fn levels_take_their_own_biome_stamps() -> std::result::Result<(), Box<dyn std::error::Error>> {
    d2r_assets::gamefiles::require();
    let r = root();
    let mut seeds = SeedGenerator::open(&r)?;
    for (name, stamped_only_by_biome) in
        [("cold-plains", false), ("den-of-evil", true), ("crypt", true), ("far-oasis", true), ("lut-gholein", true)]
    {
        let id = level_ref(name).unwrap();
        let plan = seeds.level_plan(UserSeed::CommandLine(3101), 0, id, &PlanOptions { variation: None })?.plan;
        let tiles = [plan.size_cells[0] as i64 * 8, plan.size_cells[1] as i64 * 8];
        let compute = Arc::new(RetainedRingFiles::region5(&r)?);
        let inputs = ProducerInputs::from_window_sources(&r, WorldConfig::default(), compute)?.with_plan(plan)?;
        let engine = WindowEngine::new(inputs, EngineConfig::default());
        let p = engine.piece(0)?;
        let hood = engine.neighbourhood(0)?;
        let set = &hood.stamps;
        let (mut fixture, mut own, mut differ, mut windows) = (0, 0, 0, 0);
        let mut roomless = std::collections::BTreeSet::new();
        for z in (0..tiles[1]).step_by(16) {
            for x in (0..tiles[0]).step_by(16) {
                let key = [x, z];
                let fix = set.window_records(key);
                let per = set.window_records_biomes(key, &p.biomes);
                check_biomes(set, key, &per, &p.biomes, name);
                for k in 0..GRID * GRID {
                    let rec = k * TILE_RECORD_BYTES..(k + 1) * TILE_RECORD_BYTES;
                    let tile = [key[0] + (k % GRID) as i64, key[1] + (k / GRID) as i64];
                    if fix[rec.clone()] != per[rec] {
                        let b = p.biomes.get(&tile).map(|b| &**b);
                        assert_ne!(b, Some(FIXTURE_BIOME), "{name}: act1_outdoors tile {tile:?} differs from the fixture");
                        if b.is_none() {
                            roomless.insert([tile[0].div_euclid(8), tile[1].div_euclid(8)]);
                        }
                    }
                }
                fixture += !used_ranks(&fix).is_empty() as usize;
                own += !used_ranks(&per).is_empty() as usize;
                differ += (fix != per) as usize;
                windows += 1;
            }
        }
        let mut stamp_biomes: BTreeMap<&str, usize> = BTreeMap::new();
        for s in &set.stamps {
            *stamp_biomes.entry(s.biome.as_str()).or_default() += 1;
        }
        let mut tile_biomes: BTreeMap<&str, usize> = BTreeMap::new();
        for b in p.biomes.values() {
            *tile_biomes.entry(&**b).or_default() += 1;
        }
        let empty: Vec<&str> = set.stamps.iter().filter(|s| s.biome.is_empty()).map(|s| s.entity.as_str()).collect();
        eprintln!(
            "{name}: {windows} windows, stamped {fixture} (fixture) -> {own} (per-tile), {differ} differ (room-less cells {roomless:?}); stamps {stamp_biomes:?}; tiles {tile_biomes:?}; empty biomeName {empty:?}"
        );
        if stamped_only_by_biome {
            assert_eq!(fixture, 0, "{name}: the act1_outdoors fixture stamps nothing here");
            assert!(own > 0, "{name}: per-tile biomes stamp at least one window");
        }
    }
    Ok(())
}
