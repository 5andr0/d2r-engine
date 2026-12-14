//! light1124: lists the assembled placements near a world x,z of a seed plan (night plant item, CPU).
//! Usage: night_plant [--seed 3101] [--level rogue-encampment+blood-moor] [--at 843,211] [--radius 12]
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
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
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
    // light1124: scene places (world matrices) within --radius of --at x,z (world units, as the viewer's --start).
    let at: Vec<f64> = arg("--at").unwrap_or("843,211".into()).split(',').map(|v| v.parse().unwrap()).collect();
    let r: f64 = arg("--radius").unwrap_or("40".into()).parse()?;
    let scene = WindowScene::from_pieces(catalog.clone(), &[&**a])?;
    let mut rows = vec![];
    for wz in (-32..=880i32).step_by(16) {
        for wx in (-32..=1000i32).step_by(16) {
            for p in scene.owned([wx, wz]) {
                let t = [p.world[3][0], p.world[3][1], p.world[3][2]];
                let d = ((t[0] - at[0]).powi(2) + (t[2] - at[1]).powi(2)).sqrt();
                if d <= r {
                    let m = &p.world;
                    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
                    let rows3: Vec<String> = (0..3).map(|i| format!("[{:.3},{:.3},{:.3}]", m[i][0], m[i][1], m[i][2])).collect();
                    rows.push((d, format!("{d:7.2} w{wx}-{wz} t [{:.2}, {:.2}, {:.2}] det {det:.3} m {} {} entity {} shadowMask {:?} visible {}", t[0], t[1], t[2], rows3.join(""), p.model, p.entity, p.shadow_mask, p.visible)));
                }
            }
        }
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    println!("{} places within {r} of {at:?}", rows.len());
    for (_, l) in rows {
        println!("{l}");
    }
    Ok(())
}
