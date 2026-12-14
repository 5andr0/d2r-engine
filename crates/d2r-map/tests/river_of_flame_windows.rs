//! rof probe (ignored; needs `D2R_GAME_FILES` and the main checkout as `D2R_ROOT`): produce
//! River of Flame windows the way `map-viewer --start-map river-of-flame` does and report each
//! window's packet geometry header (terrain vertex / index counts, model draws) and whether the
//! generated world admits it.
//! Run: `cargo test -p d2r-map --test river_of_flame_windows -- --ignored --nocapture`.
//! `ROF_WINDOWS=112-160,96-160` picks the windows (default: the failing ones of hold s1a).

use d2r_map::generation::stream_source::{GeneratedWorld, WindowKey};
use d2r_map::generation::window_packets::{RingOutputs, retained_ring_dir};
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, ProducerError, ProducerInputs, TerrainCompute, WindowEngine, WindowOutcome};
use d2r_map::generation::world::WorldConfig;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;

/// Retained region-5 ring outputs where they exist, else a copy of window 224-16's (TIMING ONLY
/// stub of `bank_profile`; this probe reads packet geometry, not ring bytes).
struct Stub {
    real: RetainedRingFiles,
    stub: [Arc<[u8]>; 4],
}
impl TerrainCompute for Stub {
    fn compute(&self, packet: &[u8]) -> d2r_map::generation::window_producer::Result<RingOutputs> {
        match self.real.compute(packet) {
            Err(ProducerError::Unresolved(_)) => {
                let c = |b: &Arc<[u8]>| {
                    let mut a = d2r_map::generation::buffers::take_arc(b.len());
                    Arc::get_mut(&mut a).expect("unique").copy_from_slice(b);
                    a
                };
                RingOutputs::new(c(&self.stub[0]), c(&self.stub[1]), c(&self.stub[2]), c(&self.stub[3])).map_err(|e| ProducerError::Failed(e.to_string()))
            }
            r => r,
        }
    }
    fn label(&self) -> String {
        "rof probe stub".into()
    }
}

/// (terrain vertices, terrain indices, model draws, [(draw vertices, draw indices)] with a zero count)
fn header(bank: &[u8]) -> Option<(u32, u32, u32)> {
    if bank.len() < 28 || &bank[..8] != b"BMMP2101" {
        return None;
    }
    let u = |i: usize| u32::from_le_bytes(bank[i..i + 4].try_into().unwrap());
    Some((u(16), u(20), u(24)))
}

#[test]
#[ignore]
fn river_of_flame_window_packets() {
    let root = PathBuf::from(std::env::var("D2R_ROOT").expect("D2R_ROOT"));
    d2r_assets::gamefiles::require();
    let dir = retained_ring_dir(&root, [224, 16]);
    let read = |n: &str| -> Arc<[u8]> { std::fs::read(dir.join(n)).expect("ring stub").into() };
    let compute = Arc::new(Stub { real: RetainedRingFiles::region5(&root).expect("region5"), stub: [read("u4.d12"), read("u5.d12"), read("u6.d12"), read("u7.d12")] });
    let mut inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), compute).expect("inputs");
    use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator, level_ref};
    let id = level_ref("river-of-flame").unwrap();
    let mut g = SeedGenerator::open(&root).expect("open");
    let opts = PlanOptions { variation: d2r_map::generation::window_producer::variation_factory(inputs.source.clone()) };
    let p = g.act1_level_plan(d2r_map::generation::seed_pairing::UserSeed::CommandLine(3101), 0, id, &opts).expect("plan");
    inputs = inputs.with_plan(p.plan).expect("with_plan");
    let tiles = match &inputs.pieces {
        d2r_map::generation::window_producer::PieceProvider::Plan(pp) => pp.tiles,
        _ => panic!("no plan"),
    };
    d2r_map::generation::world::set_plan_tiles(tiles).expect("tiles");
    let engine = WindowEngine::new(inputs, EngineConfig { max_pieces: 8, max_neighbourhoods: 3 });
    let world = GeneratedWorld::with_pin_budget(&json!({"test": "rof windows"}), 16 << 30).expect("world");
    let list = std::env::var("ROF_WINDOWS").unwrap_or_else(|_| "80-160,96-160,112-160,112-176,64-192".into());
    println!("plan tiles {tiles:?}");
    for w in list.split(',') {
        let (x, z) = w.split_once('-').unwrap();
        let key = WindowKey::new(x.parse().unwrap(), z.parse().unwrap()).unwrap();
        match engine.produce(key) {
            Ok(WindowOutcome::Ready(r)) => {
                let h = header(&r.window.bank);
                let f = header(&r.window.foliage);
                let added = world.add_window(r.window);
                println!("{key}: bank header (terrain nv, ni, draws) {h:?}, foliage {f:?}, add {:?}", added.map(|_| "ok").map_err(|e| e.to_string()));
            }
            Ok(other) => println!("{key}: not ready ({})", match other {
                WindowOutcome::Outside(_) => "outside".to_string(),
                WindowOutcome::ComputeUnavailable(c) => format!("compute unavailable: {}", c.reason),
                _ => "other".to_string(),
            }),
            Err(e) => println!("{key}: error {e}"),
        }
    }
}
