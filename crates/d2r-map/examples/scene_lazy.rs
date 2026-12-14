//! CPU equality test of the lazy window scene. For a seed-driven plan,
//! builds the scene twice from the same assembly (lazy first, then eager) and compares
//! `terrain(key)` bit for bit for every window that owns a placement and every window within
//! three windows of one, visiting the lazy scene in reverse order. Prints the build times,
//! the per-window lazy cost and the lazy counters. CPU only; nothing is written.
//!
//! Usage: scene_lazy --seed N --level a+b[+...] [--eager-first]
//! `--eager-first` builds the eager scene before the lazy one (cold catalogue for the eager
//! build instead of the lazy windows).
//! Env: D2R_WINDOW_FIXTURE_ROOT (repo with the from_window_sources inputs), D2R_GAME_FILES / D2R_CASCLIB (game storage).
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator, level_refs};
use d2r_map::generation::window_packets::{WindowScene, WindowTerrain};
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine};
use d2r_map::generation::world::WorldConfig;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

fn bits(t: &WindowTerrain) -> (Vec<u32>, &[u32]) {
    (t.vertices.iter().flatten().map(|v| v.to_bits()).collect(), &t.indices)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let root = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()));
    if std::env::var("D2R_SCENE_EAGER").is_ok() {
        return Err("unset D2R_SCENE_EAGER for this comparison".into());
    }
    d2r_assets::gamefiles::init_from_env()?;
    let seed: u32 = arg("--seed").ok_or("--seed")?.parse()?;
    let levels = level_refs(&arg("--level").ok_or("--level")?).ok_or("unknown level")?;
    let mut g = SeedGenerator::open(&root)?;
    let plan = g.joined_plan(UserSeed::CommandLine(seed), 0, &levels, &PlanOptions::default())?.plan;
    let compute = Arc::new(RetainedRingFiles::region5(&root)?);
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), compute)?.with_plan(plan)?;
    let engine = WindowEngine::new(inputs, EngineConfig::default());
    let piece = engine.piece(0)?;
    let doc = piece.record.assembly.as_deref().ok_or("piece 0 not assembled")?;
    let catalog = engine.inputs().window.catalog.clone();

    let eager_first = args.iter().any(|a| a == "--eager-first");
    let mut early = None;
    if eager_first {
        let t = Instant::now();
        early = Some((WindowScene::from_pieces(catalog.clone(), &[doc])?, ms(t)));
    }
    let t = Instant::now();
    let lazy = WindowScene::from_pieces_lazy(catalog.clone(), &[doc])?;
    let lazy_build = ms(t);
    let mut keys = BTreeSet::new();
    for o in lazy.owner_windows() {
        for dx in -3..=3 {
            for dz in -3..=3 {
                keys.insert([(o[0] + dx * 16) as i32, (o[1] + dz * 16) as i32]);
            }
        }
    }
    let keys: Vec<[i32; 2]> = keys.into_iter().collect();
    let mut lazy_terrain = Vec::with_capacity(keys.len());
    let mut per_window = Vec::with_capacity(keys.len());
    let t = Instant::now();
    for k in keys.iter().rev() {
        let w = Instant::now();
        lazy_terrain.push(lazy.try_terrain(*k)?);
        per_window.push(ms(w));
    }
    let lazy_all = ms(t);
    lazy_terrain.reverse();
    let counts = lazy.terrain_counts();

    let (eager, eager_build) = match early {
        Some(e) => e,
        None => {
            let t = Instant::now();
            (WindowScene::from_pieces(catalog, &[doc])?, ms(t))
        }
    };
    let (lazy_cat, eager_cat) = if eager_first { ("warm", "cold") } else { ("cold", "warm") };
    let (mut equal, mut differ, mut nonempty, mut tris) = (0usize, Vec::new(), 0usize, 0usize);
    let mut digest = Sha256::new();
    for (k, l) in keys.iter().zip(&lazy_terrain) {
        let e = eager.terrain(*k);
        let (v, i) = bits(&e);
        digest.update(k[0].to_le_bytes());
        digest.update(k[1].to_le_bytes());
        v.iter().chain(i).for_each(|w| digest.update(w.to_le_bytes()));
        if bits(&e) == bits(l) {
            equal += 1;
        } else {
            differ.push(*k);
        }
        nonempty += !e.indices.is_empty() as usize;
        tris += e.indices.len() / 3;
    }
    let digest: String = digest.finalize().iter().map(|b| format!("{b:02x}")).collect();
    println!("terrain digest (eager, every compared window): {digest} (D2R_TERRAIN_INDEX={})", std::env::var("D2R_TERRAIN_INDEX").unwrap_or_default());
    per_window.sort_by(f64::total_cmp);
    let pct = |q: f64| per_window[((per_window.len() - 1) as f64 * q) as usize];
    println!(
        "SCENE_LAZY seed {seed} levels {levels:?}: {} placements, {} owner windows, {} windows compared ({nonempty} with terrain, {tris} triangles): {equal} equal, {} differ {:?}",
        lazy.placements(),
        lazy.owner_windows().len(),
        keys.len(),
        differ.len(),
        &differ[..differ.len().min(8)]
    );
    println!(
        "lazy build {lazy_build:.1} ms; lazy terrain of all windows {lazy_all:.1} ms ({lazy_cat} catalogue), per window median {:.2} / p95 {:.2} / max {:.1} ms; eager build {eager_build:.1} ms ({eager_cat} catalogue)",
        pct(0.5),
        pct(0.95),
        pct(1.0)
    );
    println!(
        "lazy counters: {} placements made, {} surfaces, max reach {:.1} units, {} wide (beyond the margin), {} windows served",
        counts.0, counts.1, counts.2, counts.3, counts.4
    );
    if !differ.is_empty() || counts.3 != 0 {
        return Err("lazy and eager terrain differ or a surface exceeds the margin".into());
    }
    Ok(())
}
