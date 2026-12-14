//! Camp windows on the window producer's path (coldplains, CPU).
//!
//! For a seed plan (`--level` one level or `a+b`, default the joined Rogue Encampment + Blood
//! Moor) it prints, per owner window, the assembled placements the window scene assigns to it
//! next to the count under the old rule (owner = window of `offsetWorld`), the placements whose
//! owner changed, and with `--produce x-z,...` the bank draws per source of those windows.
//! `--corridor` makes the same comparison for the pinned from_window_sources corridor (region-5 pieces).
//!
//! Terrain compute for `--produce`: retained region-5 outputs where they exist, else a copy of
//! window 224-16's outputs (as bank_profile; the ring bytes are COUNT ONLY, the bank draws
//! do not depend on them).
//!
//! Usage: camp_bank [--seed 3101] [--level rogue-encampment+blood-moor] [--corridor]
//!        [--produce 64-16,80-16] [--verbose]
//! Env: D2R_WINDOW_FIXTURE_ROOT, D2R_GAME_FILES.
use d2r_map::generation::assembled::AssembledPiece;
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator, level_refs};
use d2r_map::generation::stream_source::WindowKey;
use d2r_map::generation::window_packets::{RingOutputs, WindowScene, retained_ring_dir, prepare_window};
use d2r_map::generation::window_producer::{
    EngineConfig, RetainedRingFiles, ProducerError, ProducerInputs, TerrainCompute, WindowEngine, WindowOutcome, variation_factory,
};
use d2r_map::generation::world::WorldConfig;
use std::collections::BTreeMap;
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
        "camp_bank (region-5 retained outputs; copies of 224-16 elsewhere, COUNT ONLY)".into()
    }
}

/// Owner window (tiles) of an HD x/z position: `floor(v / 160) * 16`.
fn owner(x: f64, z: f64) -> (i64, i64) {
    ((x / 160.0).floor() as i64 * 16, (z / 160.0).floor() as i64 * 16)
}

/// Per window: [placements the scene owns, placements owned under the old offsetWorld rule].
/// Also returns the number of placements whose owner changed (sum of the positive differences).
fn compare(label: &str, docs: &[&AssembledPiece], scene: &WindowScene, verbose: bool) -> (BTreeMap<(i64, i64), [usize; 2]>, usize) {
    let mut w: BTreeMap<(i64, i64), [usize; 2]> = BTreeMap::new();
    for d in docs {
        for p in &d.placements {
            let o = p.offset.f64s().unwrap();
            w.entry(owner(o[0], o[2])).or_default()[1] += 1;
        }
        for g in &d.room_ground {
            let o = &g["offsetWorld"];
            w.entry(owner(o[0].as_f64().unwrap(), o[2].as_f64().unwrap())).or_default()[1] += 1;
        }
    }
    // The old windows and their neighbours over the instance sizes (up to 7x5 rooms).
    let keys: Vec<(i64, i64)> = w.keys().copied().collect();
    let (x0, x1) = (keys.iter().map(|k| k.0).min().unwrap_or(0) - 64, keys.iter().map(|k| k.0).max().unwrap_or(0) + 64);
    let (z0, z1) = (keys.iter().map(|k| k.1).min().unwrap_or(0) - 64, keys.iter().map(|k| k.1).max().unwrap_or(0) + 64);
    for z in (z0..=z1).step_by(16) {
        for x in (x0..=x1).step_by(16) {
            let n = scene.owned([x as i32, z as i32]).count();
            if n > 0 {
                w.entry((x, z)).or_default()[0] = n;
            }
        }
    }
    let total: [usize; 2] = w.values().fold([0, 0], |a, v| [a[0] + v[0], a[1] + v[1]]);
    let changed: usize = w.values().map(|v| v[0].saturating_sub(v[1])).sum();
    println!("{label}: scene owns {} placements (old rule {}); {changed} placements change owner window", total[0], total[1]);
    if verbose || changed > 0 {
        for ((x, z), [new, old]) in &w {
            if verbose || new != old {
                println!("  {x}-{z}: {new} (old {old})");
            }
        }
    }
    (w, changed)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let verbose = args.iter().any(|a| a == "--verbose");
    let root = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()));
    d2r_assets::gamefiles::init_from_env()?;
    let seed: u32 = arg("--seed").unwrap_or("3101".into()).parse()?;
    let levels = level_refs(&arg("--level").unwrap_or("rogue-encampment+blood-moor".into())).ok_or("unknown level")?;
    let dir = retained_ring_dir(&root, [224, 16]);
    let read = |n: &str| -> Result<Arc<[u8]>, std::io::Error> { Ok(std::fs::read(dir.join(n))?.into()) };
    let compute = Arc::new(Stub { real: RetainedRingFiles::region5(&root)?, stub: [read("u4.d12")?, read("u5.d12")?, read("u6.d12")?, read("u7.d12")?] });
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), compute.clone())?;
    let catalog = inputs.window.catalog.clone();
    let window_inputs = inputs.window.clone();
    if args.iter().any(|a| a == "--corridor") {
        // The pinned from_window_sources corridor: neighbourhood scenes of pieces 0..5 (region-5 pieces).
        let engine = WindowEngine::new(ProducerInputs::from_window_sources(&root, WorldConfig::default(), compute.clone())?, EngineConfig::default());
        for c in 0..5 {
            let pieces: Vec<_> = (c - 1..=c + 1).map(|i| engine.piece(i)).collect::<Result<_, _>>()?;
            let docs: Vec<&AssembledPiece> = pieces.iter().map(|p| p.record.assembly.as_deref().unwrap()).collect();
            let scene = WindowScene::from_pieces(catalog.clone(), &docs)?;
            compare(&format!("corridor neighbourhood {c}"), &docs, &scene, false);
        }
    }
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let user = UserSeed::CommandLine(seed);
    let plan = if let [l] = levels[..] {
        g.level_plan(user, 0, l, &opts)?.plan
    } else {
        let j = g.joined_plan(user, 0, &levels, &opts)?;
        for l in &j.levels {
            println!("level {} {}: plan offset {:?} size {:?} pieces {:?}", l.level, l.name, l.offset_tiles, l.size_tiles, l.pieces);
        }
        j.plan
    };
    let inputs = inputs.with_plan(plan.clone())?;
    let engine = WindowEngine::new(inputs, EngineConfig::default());
    let p = engine.piece(0)?;
    let a = p.record.assembly.as_ref().ok_or("not assembled")?;
    let multi = a.placements.iter().filter(|p| p.placement.value.get("sizeTiles").is_some()).count();
    println!("plan seed {seed} {levels:?}: {} placements ({} preset, {multi} in presets of several rooms)", a.placements.len(),
        a.placements.iter().filter(|p| p.placement.is_preset()).count());
    let scene = WindowScene::from_pieces(catalog.clone(), &[&**a])?;
    compare("plan", &[&**a], &scene, verbose);
    if let Some(list) = arg("--produce") {
        for k in list.split(',') {
            let (x, z) = k.split_once('-').ok_or("key x-z")?;
            let key = WindowKey::new(x.parse()?, z.parse()?)?;
            match engine.produce(key) {
                Ok(WindowOutcome::Ready(w)) => {
                    let draws = w.window.provenance["bankDraws"].as_array().cloned().unwrap_or_default();
                    let mut src: BTreeMap<String, usize> = BTreeMap::new();
                    for d in &draws {
                        let s = d["source"].as_str().unwrap_or("?");
                        *src.entry(s.rsplit('/').next().unwrap_or(s).to_string()).or_default() += 1;
                    }
                    println!("window {key}: owned {} placements, bank {} B, {} draws {src:?}", scene.owned([key.x as i32, key.z as i32]).count(), w.window.bank.len(), draws.len());
                    // The bank stage's own counts: parts drawn and parts WITHHELD (stride other than
                    // the bank's, e.g. skinned; no material record; a missing or unsupported texture).
                    if let Some(st) = engine.stage(key)? {
                        let mut b = Vec::new();
                        st.packet.write_to(&mut b)?;
                        let ring = compute.compute(&b)?;
                        let d = prepare_window(&window_inputs, &scene, [key.x as i32, key.z as i32], &ring, "")?;
                        println!("  bank stage: {} draws, {} parts WITHHELD", d.bank_stats.draws, d.bank_stats.skipped);
                    }
                }
                Ok(WindowOutcome::ComputeUnavailable(c)) => println!("window {key}: compute unavailable ({}), scene error {:?}", c.reason, c.scene_error),
                Ok(WindowOutcome::Outside(_)) => println!("window {key}: outside the plan"),
                #[allow(unreachable_patterns)]
                Ok(_) => println!("window {key}: other outcome"),
                Err(e) => println!("window {key}: error {e}"),
            }
        }
    }
    Ok(())
}
