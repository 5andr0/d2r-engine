//! parts 2c (CPU): writes the real foliage packet (packet 1, SourceFoliage) and the
//! provenance of the plan windows that own a given model, for the stride-20 Foliage consumer
//! (light1124 parse fixture). Run with `D2R_FOLIAGE20=1` to get the stride-20 draws appended.
//!
//! Terrain compute as camp_bank: retained region-5 outputs where they exist, else copies of
//! window 224-16's outputs (COUNT ONLY: the ring bytes in the packet header are not this
//! window's; the model draws do not depend on them).
//!
//! Usage: foliage20_dump [--seed 3101] [--level rogue-encampment] [--model tent01_canvas_a] --out DIR
//! Env: D2R_WINDOW_FIXTURE_ROOT, D2R_GAME_FILES, D2R_CASCLIB, D2R_FOLIAGE20.
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator, level_refs};
use d2r_map::generation::stream_source::WindowKey;
use d2r_map::generation::window_packets::{RingOutputs, WindowScene, retained_ring_dir, prepare_window};
use d2r_map::generation::window_producer::{
    EngineConfig, RetainedRingFiles, ProducerError, ProducerInputs, TerrainCompute, WindowEngine, WindowOutcome, variation_factory,
};
use d2r_map::generation::world::WorldConfig;
use std::path::PathBuf;
use std::sync::Arc;

struct Stub {
    real: RetainedRingFiles,
    stub: [Arc<[u8]>; 4],
}
impl TerrainCompute for Stub {
    fn compute(&self, packet: &[u8]) -> d2r_map::generation::window_producer::Result<RingOutputs> {
        match self.real.compute(packet) {
            Err(ProducerError::Unresolved(_)) => {
                let c = |b: &Arc<[u8]>| Arc::<[u8]>::from(b.to_vec());
                RingOutputs::new(c(&self.stub[0]), c(&self.stub[1]), c(&self.stub[2]), c(&self.stub[3])).map_err(|e| ProducerError::Failed(e.to_string()))
            }
            r => r,
        }
    }
    fn label(&self) -> String {
        "foliage20_dump (region-5 retained outputs; copies of 224-16 elsewhere, COUNT ONLY)".into()
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let root = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()));
    d2r_assets::gamefiles::init_from_env()?;
    let seed: u32 = arg("--seed").unwrap_or("3101".into()).parse()?;
    let levels = level_refs(&arg("--level").unwrap_or("rogue-encampment".into())).ok_or("unknown level")?;
    let model = arg("--model").unwrap_or("tent01_canvas_a".into());
    let out = PathBuf::from(arg("--out").ok_or("--out DIR")?);
    std::fs::create_dir_all(&out)?;
    let dir = retained_ring_dir(&root, [224, 16]);
    let read = |n: &str| -> Result<Arc<[u8]>, std::io::Error> { Ok(std::fs::read(dir.join(n))?.into()) };
    let compute = Arc::new(Stub { real: RetainedRingFiles::region5(&root)?, stub: [read("u4.d12")?, read("u5.d12")?, read("u6.d12")?, read("u7.d12")?] });
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), compute.clone())?;
    let window_inputs = inputs.window.clone();
    let catalog = inputs.window.catalog.clone();
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let user = UserSeed::CommandLine(seed);
    let plan = if let [l] = levels[..] { g.level_plan(user, 0, l, &opts)?.plan } else { g.joined_plan(user, 0, &levels, &opts)?.plan };
    let inputs = inputs.with_plan(plan)?;
    let engine = WindowEngine::new(inputs, EngineConfig::default());
    let p = engine.piece(0)?;
    let a = p.record.assembly.as_ref().ok_or("not assembled")?;
    let scene = WindowScene::from_pieces(catalog, &[&**a])?;
    let mut keys = Vec::new();
    for x in (-1024..=1024).step_by(16) {
        for z in (-1024..=1024).step_by(16) {
            if scene.owned([x, z]).any(|pl| pl.model.contains(&model)) {
                keys.push([x, z]);
            }
        }
    }
    println!("seed {seed} {levels:?}: windows owning {model}: {keys:?}");
    for k in keys {
        let key = WindowKey::new(k[0] as i64, k[1] as i64)?;
        match engine.produce(key)? {
            WindowOutcome::Ready(w) => {
                let name = format!("{}-{}", k[0], k[1]);
                std::fs::write(out.join(format!("foliage-{name}.bin")), &w.window.foliage[..])?;
                std::fs::write(out.join(format!("provenance-{name}.json")), serde_json::to_string_pretty(&w.window.provenance)?)?;
                println!(
                    "window {name}: foliage {} B, foliage20First {:?} -> {}",
                    w.window.foliage.len(),
                    w.window.provenance.get("foliage20First"),
                    out.join(format!("foliage-{name}.bin")).display()
                );
                // The stride-20 draws by part (the producer's own foliage stage, same scene).
                if let Some(st) = engine.stage(key)? {
                    let mut b = Vec::new();
                    st.packet.write_to(&mut b)?;
                    let ring = compute.compute(&b)?;
                    let d = prepare_window(&window_inputs, &scene, k, &ring, "")?;
                    let first = d.foliage_stats.foliage20_first.unwrap_or(d.foliage_stats.draws) as usize;
                    let mut parts = std::collections::BTreeMap::<String, usize>::new();
                    for r in &d.foliage_stats.receipts[first..] {
                        *parts.entry(r.part.clone()).or_default() += 1;
                    }
                    println!("  foliage stage: {} draws, stride-20 from {first}: {parts:?}", d.foliage_stats.draws);
                }
            }
            _ => println!("window {k:?}: not ready"),
        }
    }
    Ok(())
}
