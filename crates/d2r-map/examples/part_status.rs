//! The packet verdict of every model part of a seed-driven level, judged by
//! the producer's own admission rule (`window_packets::part_census`, the same function the
//! bank and foliage packet emitter calls) with the current switch states.
//!
//! Output: one line per (model, part, verdict) with the number of placements, filtered by
//! `--models` (substrings of the model path; empty = every model), and the whole table as JSON.
//!
//! Usage: part_status [--seed 3101] [--level rogue-encampment] [--models lantern,gourd,...] [--out file.json]
//! Env: D2R_WINDOW_FIXTURE_ROOT, D2R_GAME_FILES, D2R_CASCLIB; the packet switches (D2R_AT_IN_BANK,
//! D2R_FOLIAGE20, D2R_REST_BAKE, D2R_MISSING_MAP, D2R_PART_ADMISSION) as the viewer reads them.
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator, level_refs};
use d2r_map::generation::window_packets::{WindowScene, part_census};
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine, variation_factory};
use d2r_map::generation::world::WorldConfig;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let root = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()));
    d2r_assets::gamefiles::init_from_env()?;
    let seed: u32 = arg("--seed").unwrap_or("3101".into()).parse()?;
    let level = arg("--level").unwrap_or("rogue-encampment".into());
    let levels = level_refs(&level).ok_or("unknown level")?;
    let filter: Vec<String> = arg("--models").unwrap_or_default().split(',').filter(|s| !s.is_empty()).map(str::to_lowercase).collect();
    let compute = Arc::new(RetainedRingFiles::region5(&root)?);
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), compute)?;
    let catalog = inputs.window.catalog.clone();
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let user = UserSeed::CommandLine(seed);
    let plan = if let [l] = levels[..] { g.level_plan(user, 0, l, &opts)?.plan } else { g.joined_plan(user, 0, &levels, &opts)?.plan };
    let n = plan.pieces.len() as i64;
    let inputs = inputs.with_plan(plan)?;
    let engine = WindowEngine::new(inputs, EngineConfig::default());
    let mut pieces = Vec::new();
    for i in 0..n {
        pieces.push(engine.piece(i)?);
    }
    let asm: Vec<_> = pieces.iter().map(|p| p.record.assembly.as_ref().map(|a| &**a).ok_or("not assembled")).collect::<Result<_, _>>()?;
    let scene = WindowScene::from_pieces_lazy(catalog, &asm)?;
    // (model stem, part, techniques, stride, verdict) -> (placements, windows)
    let mut table: BTreeMap<(String, String, String, String, String), (u64, BTreeSet<String>)> = BTreeMap::new();
    let mut by_verdict: BTreeMap<String, u64> = BTreeMap::new();
    let mut windows = 0;
    for x in (-2048..=2048).step_by(16) {
        for z in (-2048..=2048).step_by(16) {
            if scene.owned([x, z]).next().is_none() {
                continue;
            }
            windows += 1;
            for s in part_census(&scene, [x, z])? {
                let kind = s.verdict.split(':').next().unwrap_or("").to_string();
                *by_verdict.entry(kind).or_default() += 1;
                let stem = s.model.rsplit('/').next().unwrap_or(&s.model).replace("_lod0.model", "").replace(".model", "");
                if !filter.is_empty() && !filter.iter().any(|f| s.model.to_lowercase().contains(f)) {
                    continue;
                }
                let e = table.entry((stem, s.part, format!("{:?}", s.techniques), format!("{:?} layer {}/{}", s.stride, s.layer.0, s.layer.1), s.verdict)).or_default();
                e.0 += 1;
                e.1.insert(format!("{x}-{z}"));
            }
        }
    }
    println!("part_status seed {seed} level {level} ({n} pieces, {windows} windows with placements); part draws by verdict: {by_verdict:?}");
    let mut json = Vec::new();
    for ((model, part, tech, stride, verdict), (count, wins)) in &table {
        let w: Vec<&String> = wins.iter().take(4).collect();
        println!("{model} | {part} | {tech} | stride {stride} | {verdict} | {count} placements | windows {w:?}");
        json.push(serde_json::json!({"model": model, "part": part, "techniques": tech, "stride": stride, "verdict": verdict, "placements": count, "windows": wins}));
    }
    if let Some(out) = arg("--out") {
        std::fs::write(&out, serde_json::to_string_pretty(&serde_json::json!({"seed": seed, "level": level, "byVerdict": by_verdict, "parts": json}))?)?;
        println!("written {out}");
    }
    Ok(())
}
