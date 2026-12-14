//! The map
//! caster gate (`CasterGate::add_generated`, props and foliage casters of slice 0) over every window
//! of the Act I waypoint plans. Each window's `bankDraws` and `foliageDraws` are gated twice: as the
//! producer writes them (with the original `Meshes` position `mesh`) and with `mesh` removed (the
//! former by-name lookup). Models that repeat a mesh name refuse the by-name lookup ("unique original
//! mesh name"); with the position every draw must gate. Geometry only, through a header-only ring stub.
//!
//! Run: `cargo test -p d2r-render --features map-viewer --test caster_gate -- --ignored --nocapture`.
//! `CASTER_GATE_SEEDS=...` and `CASTER_GATE_PLANS=27,3` narrow the cases.

#![cfg(feature = "map-shadow")]

use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator, level_refs};
use d2r_map::generation::stream_source::WindowKey;
use d2r_map::generation::window_packets::RingOutputs;
use d2r_map::generation::window_producer::{EngineConfig, PieceProvider, ProducerInputs, TerrainCompute, WindowEngine, WindowOutcome, variation_factory};
use d2r_map::generation::world::WorldConfig;
use d2r_render::map_shadows::CasterGate;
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
        "caster_gate header-only ring stub".into()
    }
}

fn without_mesh(draws: &serde_json::Value) -> serde_json::Value {
    let mut d = draws.clone();
    for x in d.as_array_mut().into_iter().flatten() {
        if let Some(o) = x.as_object_mut() {
            o.remove("mesh");
        }
    }
    d
}

#[test]
#[ignore = "needs D2R_GAME_FILES (installed game storage); run alone"]
fn act1_caster_gate_resolves_repeated_mesh_names() -> Result<(), Box<dyn std::error::Error>> {
    d2r_assets::gamefiles::require();
    let root = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT")?);
    let seeds: Vec<u32> = std::env::var("CASTER_GATE_SEEDS")
        .ok()
        .map(|s| s.split(',').filter_map(|x| x.trim().parse().ok()).collect())
        .unwrap_or_else(|| vec![1_877_486_328]);
    let plans: Vec<String> = std::env::var("CASTER_GATE_PLANS")
        .ok()
        .map(|s| s.split(',').map(|x| x.trim().to_owned()).collect())
        .unwrap_or_else(|| ["27", "1+2", "3", "4", "5", "6"].map(String::from).to_vec());
    let mut g = SeedGenerator::open(&root)?;
    // [windows, gated draws, by-name refusals (window lists), positioned refusals]
    let mut totals: BTreeMap<String, [usize; 4]> = BTreeMap::new();
    let mut failures = Vec::new();
    let mut repeated: BTreeMap<String, usize> = BTreeMap::new();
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
            let gate = CasterGate::default();
            let mut c = [0usize; 4];
            let (mut by_name, mut positioned) = (vec![], vec![]);
            for z in (0..tiles[1]).step_by(16) {
                for x in (0..tiles[0]).step_by(16) {
                    let k = WindowKey::new(x, z)?;
                    let w = match engine.produce(k) {
                        Ok(WindowOutcome::Ready(r)) => r.window,
                        Ok(_) => continue,
                        Err(e) => {
                            eprintln!("seed {seed} plan {plan_ref} {k}: produce: {e}");
                            continue;
                        }
                    };
                    c[0] += 1;
                    for field in ["bankDraws", "foliageDraws"] {
                        let draws = &w.provenance[field];
                        if !draws.is_array() {
                            failures.push(format!("seed {seed} plan {plan_ref} {k}: no {field}"));
                            continue;
                        }
                        let label = format!("{k}/{field}");
                        match gate.add_generated(&root, &format!("{label}/old"), &without_mesh(draws)) {
                            Err(e) if e.to_string().contains("unique original mesh name") => {
                                c[2] += 1;
                                by_name.push(label.clone());
                                // Name the models: gate the refused draws one by one.
                                for d in without_mesh(draws).as_array().into_iter().flatten() {
                                    if gate.add_generated(&root, "single", &serde_json::json!([d])).is_err_and(|e| e.to_string().contains("unique original mesh name")) {
                                        *repeated.entry(format!("{} / {}", d["source"].as_str().unwrap_or("?"), d["part"].as_str().unwrap_or("?"))).or_default() += 1;
                                    }
                                }
                            }
                            Err(e) => eprintln!("seed {seed} plan {plan_ref} {label}: by name: {e}"),
                            Ok(_) => {}
                        }
                        match gate.add_generated(&root, &label, draws) {
                            Ok(n) => c[1] += n,
                            Err(e) => {
                                c[3] += 1;
                                positioned.push(format!("{label}: {e}"));
                            }
                        }
                    }
                }
            }
            eprintln!(
                "seed {seed} plan {plan_ref}: {} windows, {} draws gated; by-name refusals {} [{}]; positioned refusals {} [{}]",
                c[0],
                c[1],
                c[2],
                by_name.join(" "),
                c[3],
                positioned.join(" | ")
            );
            failures.extend(positioned.into_iter().map(|p| format!("seed {seed} plan {plan_ref} {p}")));
            let t = totals.entry(plan_ref.clone()).or_default();
            for i in 0..4 {
                t[i] += c[i];
            }
        }
    }
    eprintln!("TOTALS [windows, gated draws, by-name refusals, positioned refusals]: {totals:?}");
    eprintln!("REPEATED MESH NAMES (model / part: refused draws by name): {repeated:?}");
    for f in &failures {
        eprintln!("FAIL {f}");
    }
    assert!(failures.is_empty(), "{} failures", failures.len());
    Ok(())
}
