//! clientgrass probe (ignored; needs `D2R_GAME_FILES` and `D2R_WINDOW_FIXTURE_ROOT` = the main checkout):
//! which tiles of the joined Rogue Encampment + Blood Moor plan lose a terrain stamp in our window
//! records, and why. For every plan window it stages the stamp block (`WindowEngine::stage`, the
//! producer's own records) and compares each of the window's own 16x16 tiles with the stamp
//! candidates of that tile (`StampSet::tile_hits`: biome match and kernel tile overlap, no window
//! query, no cap) in the selector's visit order:
//!
//! - `query`: a candidate the tile would take (within the first two) is missing because the stamp
//!   failed this window's query rectangle (`passes_query`, the window origin's 18x18 ring);
//! - `cap`: the tile already holds two earlier stamps (`MAX_PER_TILE`), the game's own rule.
//!
//! Stamps of the camp bonfire prefab (`firepit` in the entity or mask) are listed per tile.
//! Run: `cargo test -p d2r-map --test camp_stamp_drops -- --ignored --nocapture`;
//! `CAMP_SEEDS=a,b,...` narrows the seeds.

use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator, level_refs};
use d2r_map::generation::stamps::{GRID, tile_ranks};
use d2r_map::generation::stream_source::WindowKey;
use d2r_map::generation::window_packets::RingOutputs;
use d2r_map::generation::window_producer::{EngineConfig, PieceProvider, ProducerInputs, TerrainCompute, WindowEngine, variation_factory};
use d2r_map::generation::world::WorldConfig;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

struct HeaderOnly;
impl TerrainCompute for HeaderOnly {
    fn compute(&self, _packet: &[u8]) -> d2r_map::generation::window_producer::Result<RingOutputs> {
        let h = |size: u32| -> Arc<[u8]> {
            let mut b = b"D2TCGPU8".to_vec();
            b.extend(size.to_le_bytes());
            b.extend(size.to_le_bytes());
            b.into()
        };
        RingOutputs::resident(h(2304), h(2304), h(1152), h(1152), [[1; 32], [2; 32]])
            .map_err(|e| d2r_map::generation::window_producer::ProducerError::Failed(e.to_string()))
    }
    fn label(&self) -> String {
        "camp_stamp_drops header-only ring stub".into()
    }
}

#[test]
#[ignore = "needs D2R_GAME_FILES (installed game storage); run alone"]
fn camp_stamp_drops() -> Result<(), Box<dyn std::error::Error>> {
    d2r_assets::gamefiles::require();
    let root = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()));
    let seeds: Vec<u32> = std::env::var("CAMP_SEEDS")
        .ok()
        .map(|s| s.split(',').filter_map(|x| x.trim().parse().ok()).collect())
        .unwrap_or_else(|| {
            let mut v = vec![1_877_486_328, 1_303_089_237, 1_054_512_566, 3101, 4864, 151, 0x1234_5678];
            let mut x: u32 = 0x9e37_79b9;
            for _ in 0..33 {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                v.push(x);
            }
            v
        });
    let reverse = d2r_map::generation::stamp_order::reverse();
    let mut g = SeedGenerator::open(&root)?;
    let ids = level_refs("1+2").ok_or("plan ref")?;
    let mut summary = vec![];
    for &seed in &seeds {
        let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(HeaderOnly))?;
        let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
        let joined = match g.joined_plan(UserSeed::CommandLine(seed), 0, &ids, &opts) {
            Ok(j) => j,
            Err(e) => {
                eprintln!("seed {seed}: no plan: {e}");
                continue;
            }
        };
        let inputs = inputs.with_plan(joined.plan)?;
        let tiles = match &inputs.pieces {
            PieceProvider::Plan(pp) => pp.tiles,
            _ => unreachable!(),
        };
        d2r_map::generation::world::clear_plan_tiles();
        d2r_map::generation::world::set_plan_tiles(tiles)?;
        let engine = WindowEngine::new(inputs, EngineConfig { max_pieces: 4, max_neighbourhoods: 3 });
        let piece = engine.piece(0)?;
        let hood = engine.neighbourhood(0)?;
        let set = &hood.stamps;
        let hits = set.tile_hits(|t| piece.biomes.get(&t).map(|b| &**b));
        let fire = |i: u32| {
            let s = &set.stamps[i as usize];
            s.entity.to_lowercase().contains("firepit") || s.mask.to_lowercase().contains("firepit")
        };
        let fires: Vec<String> = (0..set.stamps.len() as u32)
            .filter(|&i| fire(i))
            .map(|i| {
                let s = &set.stamps[i as usize];
                let f = s.flat();
                format!("#{i} {} at HD ({:.1}, {:.1}) biome {}", s.entity, f[12] - set.origin_tile[0] as f32 * 10.0, f[14] - set.origin_tile[1] as f32 * 10.0, s.biome)
            })
            .collect();
        let (mut query, mut cap, mut fire_query, mut fire_cap) = (0usize, 0usize, vec![], vec![]);
        let mut per_window: BTreeMap<String, usize> = BTreeMap::new();
        for z in (0..tiles[1]).step_by(16) {
            for x in (0..tiles[0]).step_by(16) {
                let k = WindowKey::new(x, z)?;
                let staged = match engine.stage(k) {
                    Ok(Some(s)) => s,
                    Ok(None) => continue,
                    Err(e) => {
                        eprintln!("seed {seed} {k}: stage: {e}");
                        continue;
                    }
                };
                for tz in 0..16i64 {
                    for tx in 0..16i64 {
                        let t = [x + tx, z + tz];
                        let Some(list) = hits.get(&t) else { continue };
                        let ordered: Vec<u32> = if reverse { list.iter().rev().copied().collect() } else { list.clone() };
                        let want: Vec<u32> = ordered.iter().take(2).copied().collect();
                        let got = tile_ranks(&staged.stamp_block, (tz as usize) * GRID + tx as usize);
                        for &i in &ordered {
                            if got.contains(&i) {
                                continue;
                            }
                            let why = if want.contains(&i) { "query" } else if got.len() >= 2 { "cap" } else { "query" };
                            if why == "query" {
                                query += 1;
                                *per_window.entry(k.to_string()).or_default() += 1;
                            } else {
                                cap += 1;
                            }
                            if fire(i) {
                                let line = format!("tile ({}, {}) window {k} #{i} got {got:?} candidates {ordered:?}", t[0], t[1]);
                                if why == "query" { fire_query.push(line) } else { fire_cap.push(line) }
                            }
                        }
                    }
                }
            }
        }
        eprintln!(
            "seed {seed} tiles {tiles:?} stamps {}: dropped by the window query {query} (per window {per_window:?}), by the cap {cap}\n  bonfire stamps: {}\n  bonfire query drops ({}): {}\n  bonfire cap drops ({}): {}",
            set.stamps.len(),
            fires.join("; "),
            fire_query.len(),
            fire_query.join(" | "),
            fire_cap.len(),
            fire_cap.join(" | ")
        );
        summary.push(format!("{seed}: query {query} cap {cap} bonfire query {} cap {}", fire_query.len(), fire_cap.len()));
    }
    eprintln!("SUMMARY (visit order reverse={reverse}):\n{}", summary.join("\n"));
    Ok(())
}
