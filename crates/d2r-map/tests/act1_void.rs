//! clientmap probe (ignored; needs `D2R_GAME_FILES` and `D2R_WINDOW_FIXTURE_ROOT` = the main checkout):
//! the stamp-less windows of the Act I outdoor plans the client opens by waypoint. For every plan
//! window it reports whether the producer stages it with the Act I zero-stamp gate off
//! (`D2R_ZERO_STAMP_ACT1=0`, the former refusal) and on (the default), how many of its own
//! 16x16 tiles are room tiles, and, for the windows the gate changes, the bank packet header
//! (terrain vertices, model draws) through a header-only ring stub (geometry only; the ring
//! textures are not computed, so nothing here is a render result).
//!
//! Run: `cargo test -p d2r-map --test act1_void -- --ignored --nocapture`.
//! `ACT1_VOID_SEEDS=1877486328,4864` and `ACT1_VOID_PLANS=1+2,3` narrow the cases.

use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator, level_refs};
use d2r_map::generation::stream_source::WindowKey;
use d2r_map::generation::window_packets::RingOutputs;
use d2r_map::generation::window_producer::{
    EngineConfig, PieceProvider, ProducerInputs, TerrainCompute, WindowEngine, WindowOutcome, variation_factory, window_has_room_tile,
};
use d2r_map::generation::world::WorldConfig;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Header-only ring outputs (the GPU-resident form): the producer's bank and foliage packets
/// need the ring sizes, not the texels.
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
        "act1_void header-only ring stub".into()
    }
}

fn header(bank: &[u8]) -> Option<(u32, u32)> {
    if bank.len() < 28 || &bank[..8] != b"BMMP2101" {
        return None;
    }
    let u = |i: usize| u32::from_le_bytes(bank[i..i + 4].try_into().unwrap());
    Some((u(16), u(24)))
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    Stamped,
    Zero,
    Outside,
    Refused,
}

fn stage(engine: &WindowEngine, k: WindowKey) -> Result<Stage, String> {
    match engine.stage(k) {
        Ok(Some(s)) => Ok(if d2r_map::generation::stamps::used_ranks(&s.stamp_block).is_empty() { Stage::Zero } else { Stage::Stamped }),
        Ok(None) => Ok(Stage::Outside),
        Err(e) if e.to_string().contains("no terrain stamps") => Ok(Stage::Refused),
        Err(e) => Err(e.to_string()),
    }
}

#[test]
#[ignore = "needs D2R_GAME_FILES (installed game storage); run alone"]
fn act1_outdoor_void_windows() -> Result<(), Box<dyn std::error::Error>> {
    d2r_assets::gamefiles::require();
    let root = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()));
    let seeds: Vec<u32> = std::env::var("ACT1_VOID_SEEDS")
        .ok()
        .map(|s| s.split(',').filter_map(|x| x.trim().parse().ok()).collect())
        .unwrap_or_else(|| vec![1_877_486_328, 4864, 3101, 151, 0x1234_5678]);
    let plans: Vec<String> = std::env::var("ACT1_VOID_PLANS")
        .ok()
        .map(|s| s.split(',').map(|x| x.trim().to_owned()).collect())
        .unwrap_or_else(|| ["1+2", "1", "3", "4", "5", "6", "27"].map(String::from).to_vec());
    let mut g = SeedGenerator::open(&root)?;
    let mut totals: BTreeMap<String, [usize; 6]> = BTreeMap::new();
    let mut failures = Vec::new();
    for &seed in &seeds {
        for plan_ref in &plans {
            let ids = level_refs(plan_ref).ok_or("plan ref")?;
            let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(HeaderOnly))?;
            let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
            let plan = if ids.len() > 1 {
                g.joined_plan(UserSeed::CommandLine(seed), 0, &ids, &opts).map(|j| j.plan)
            } else {
                g.level_plan(UserSeed::CommandLine(seed), 0, ids[0], &opts).map(|p| p.plan)
            };
            let plan = match plan {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("seed {seed} plan {plan_ref}: no plan: {e}");
                    continue;
                }
            };
            let inputs = inputs.with_plan(plan)?;
            let tiles = match &inputs.pieces {
                PieceProvider::Plan(pp) => pp.tiles,
                _ => unreachable!(),
            };
            d2r_map::generation::world::clear_plan_tiles();
            d2r_map::generation::world::set_plan_tiles(tiles)?;
            let engine = WindowEngine::new(inputs, EngineConfig { max_pieces: 4, max_neighbourhoods: 3 });
            let piece = engine.piece(0)?;
            // [windows, refused before, refused after, built after (zero), outside after, zero built without terrain vertex]
            let mut c = [0usize; 6];
            let (mut changed, mut still) = (vec![], vec![]);
            for z in (0..tiles[1]).step_by(16) {
                for x in (0..tiles[0]).step_by(16) {
                    let k = WindowKey::new(x, z)?;
                    let rooms = (z..z + 16).flat_map(|tz| (x..x + 16).map(move |tx| [tx, tz])).filter(|t| piece.biomes.contains_key(t)).count();
                    assert_eq!(rooms > 0, window_has_room_tile(k, &piece.biomes));
                    unsafe { std::env::set_var("D2R_ZERO_STAMP_ACT1", "0") };
                    let before = stage(&engine, k)?;
                    unsafe { std::env::remove_var("D2R_ZERO_STAMP_ACT1") };
                    let after = stage(&engine, k)?;
                    c[0] += 1;
                    c[1] += (before == Stage::Refused) as usize;
                    c[2] += (after == Stage::Refused) as usize;
                    if before == Stage::Stamped && after != Stage::Stamped {
                        failures.push(format!("seed {seed} plan {plan_ref} {k}: stamped window changed to {after:?}"));
                    }
                    if before == Stage::Refused {
                        match after {
                            Stage::Zero => {
                                c[3] += 1;
                                let head = match engine.produce(k) {
                                    Ok(WindowOutcome::Ready(r)) => header(&r.window.bank),
                                    Ok(WindowOutcome::Outside(_)) => None,
                                    Ok(_) => None,
                                    Err(e) => {
                                        failures.push(format!("seed {seed} plan {plan_ref} {k}: produce: {e}"));
                                        None
                                    }
                                };
                                if head.is_none_or(|h| h.0 == 0) {
                                    c[5] += 1;
                                }
                                changed.push(format!("{k}(rooms {rooms}, terrain nv/draws {head:?})"));
                            }
                            Stage::Outside => {
                                c[4] += 1;
                                if rooms > 0 {
                                    failures.push(format!("seed {seed} plan {plan_ref} {k}: {rooms} room tiles reported Outside"));
                                }
                                changed.push(format!("{k}(outside, rooms 0)"));
                            }
                            s => {
                                still.push(format!("{k}({s:?}, rooms {rooms})"));
                            }
                        }
                    }
                }
            }
            eprintln!(
                "seed {seed} plan {plan_ref} tiles {tiles:?}: {} windows; refused before {}, after {}; built at stamp count 0 {}, outside {} ({} built without terrain vertex)\n  changed: {}\n  still refused: {}",
                c[0], c[1], c[2], c[3], c[4], c[5], changed.join(" "), still.join(" ")
            );
            let t = totals.entry(plan_ref.clone()).or_default();
            for i in 0..6 {
                t[i] += c[i];
            }
        }
    }
    eprintln!("TOTALS [windows, refused before, refused after, zero-stamp built, outside, built without terrain vertex]: {totals:?}");
    for f in &failures {
        eprintln!("FAIL {f}");
    }
    assert!(failures.is_empty(), "{} failures", failures.len());
    assert!(totals.values().all(|t| t[2] == 0), "Act I windows still refused");
    Ok(())
}
