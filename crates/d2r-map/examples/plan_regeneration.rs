//! Regeneration cost of the plan side (coldplains, root task memory): how long the CPU takes to
//! rebuild a joined plan and its per-tile ring inputs (biome, floor words, stamp block) from
//! (seed, levels), and whether the result is deterministic. CPU only; nothing is written to the game data.
//!
//! Usage: plan_regeneration --seed N --level a+b[+...] [--reps K]
//! Env: D2R_WINDOW_FIXTURE_ROOT (repo with the from_window_sources inputs), D2R_GAME_FILES / D2R_CASCLIB (game storage).
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator, level_refs};
use d2r_map::generation::stream_source::WindowKey;
use d2r_map::generation::terrain_cache::RING_TILES;
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine};
use d2r_map::generation::world::WorldConfig;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}
fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let root = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()));
    d2r_assets::gamefiles::init_from_env()?;
    let seed: u32 = arg("--seed").ok_or("--seed")?.parse()?;
    let levels = level_refs(&arg("--level").ok_or("--level")?).ok_or("unknown level")?;
    let reps: usize = arg("--reps").map(|s| s.parse()).transpose()?.unwrap_or(5);
    let user = UserSeed::CommandLine(seed);

    let t = Instant::now();
    let mut g = SeedGenerator::open(&root)?;
    println!("generator open (tables, DS1 cache): {:.1} ms", ms(t));
    let t = Instant::now();
    let j = g.joined_plan(user, 0, &levels, &PlanOptions::default())?;
    println!("joined plan {levels:?} seed {seed}, first: {:.1} ms", ms(t));
    let first = serde_json::to_vec(&j)?;
    let mut warm = Vec::new();
    let mut same = true;
    for _ in 0..reps {
        let t = Instant::now();
        let k = g.joined_plan(user, 0, &levels, &PlanOptions::default())?;
        warm.push(ms(t));
        same &= serde_json::to_vec(&k)? == first;
    }
    println!("joined plan warm: median {:.1} ms of {reps}; byte-equal to the first: {same}; JSON {} bytes", median(warm), first.len());
    for &l in &levels {
        let mut v = Vec::new();
        for _ in 0..reps {
            let t = Instant::now();
            let _ = g.level_plan(user, 0, l, &PlanOptions::default())?;
            v.push(ms(t));
        }
        println!("  level {l} alone, warm: median {:.2} ms", median(v));
    }
    let plan = j.plan.clone();
    let cells = plan.size_cells;
    println!(
        "plan: {} pieces, {} out rooms, {} substitutions, {} cells ({}x{})",
        plan.pieces.len(),
        plan.wild.rooms.len(),
        plan.wild.substitutions.len(),
        cells[0] * cells[1],
        cells[0],
        cells[1]
    );

    let compute = Arc::new(RetainedRingFiles::region5(&root)?);
    let t = Instant::now();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), compute)?;
    println!("producer inputs: {:.1} ms", ms(t));
    let inputs = inputs.with_plan(plan.clone())?;
    let engine = WindowEngine::new(inputs, EngineConfig::default());
    let t = Instant::now();
    let piece = engine.piece(0)?;
    println!(
        "piece 0 (whole plan): {:.1} ms = assembly {:.1} ms + floors {:.1} ms + rest; {} floor records, {} unresolved, {} biome tiles",
        ms(t),
        piece.record.assembly_time.as_secs_f64() * 1e3,
        piece.floors_time.as_secs_f64() * 1e3,
        piece.floor_records,
        piece.floor_unresolved,
        piece.biomes.len()
    );
    // Stamps alone (the ring's stamp blocks), the same call as the neighbourhood build.
    if let Some(doc) = piece.record.assembly.as_deref() {
        let t = Instant::now();
        let s = d2r_map::generation::stamps::StampSet::from_pieces(&[doc], d2r_map::generation::world::ORIGIN_TILE, engine.inputs().anchor, 0)?;
        println!("stamp set of the plan alone: {:.1} ms ({} stamps)", ms(t), s.stamps.len());
    }
    let t = Instant::now();
    let hood = engine.neighbourhood(0)?;
    println!("neighbourhood 0 (scene + stamps of the plan): {:.1} ms (build {:.1} ms)", ms(t), hood.build_time.as_secs_f64() * 1e3);

    let tiles = [cells[0] as i64 * 8, cells[1] as i64 * 8];
    let (mut n, mut void, mut fl, mut st, mut pk, mut tot, mut stamp_bytes, mut pkt_bytes, mut no_biome, mut ring_cells) =
        (0, 0, Vec::new(), Vec::new(), Vec::new(), Vec::new(), 0u64, 0u64, 0usize, 0usize);
    for z in (0..tiles[1]).step_by(16) {
        for x in (0..tiles[0]).step_by(16) {
            let key = WindowKey::new(x, z)?;
            let t = Instant::now();
            match engine.stage(key) {
                Ok(Some(s)) => {
                    tot.push(ms(t));
                    fl.push(s.timing.floors.as_secs_f64() * 1e3);
                    st.push(s.timing.stamps.as_secs_f64() * 1e3);
                    pk.push(s.timing.packet.as_secs_f64() * 1e3);
                    stamp_bytes += s.stamp_block.len() as u64;
                    pkt_bytes += s.packet.byte_len();
                    n += 1;
                }
                Ok(None) => {}
                Err(_) => void += 1,
            }
            // Ring cells of this window (RING_TILES square from the key) without a room biome.
            for tz in z..z + RING_TILES {
                for tx in x..x + RING_TILES {
                    ring_cells += 1;
                    if !piece.biomes.contains_key(&[tx, tz]) {
                        no_biome += 1;
                    }
                }
            }
        }
    }
    let p95 = |mut v: Vec<f64>| {
        v.sort_by(|a, b| a.total_cmp(b));
        v[((v.len() as f64 * 0.95).ceil() as usize).saturating_sub(1)]
    };
    println!(
        "windows staged (cached piece): {n}, void {void}; per window median / p95 ms: floors {:.2}/{:.2}, stamps {:.2}/{:.2}, packet {:.2}/{:.2}, total {:.2}/{:.2}",
        median(fl.clone()),
        p95(fl),
        median(st.clone()),
        p95(st),
        median(pk.clone()),
        p95(pk),
        median(tot.clone()),
        p95(tot)
    );
    println!(
        "per window bytes: stamp block {:.0} KB, ring packet incl. the shared base biome arrays {:.0} KB (means)",
        stamp_bytes as f64 / n.max(1) as f64 / 1e3,
        pkt_bytes as f64 / n.max(1) as f64 / 1e3
    );
    println!("ring cells of all windows without a room biome (outside rooms): {no_biome} of {ring_cells}");
    Ok(())
}
