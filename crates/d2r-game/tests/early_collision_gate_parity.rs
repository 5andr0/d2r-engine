//! gate1177 (pretrans, ranked list row 4): the early collision gate (`piece_gate` while piece 0 is not built:
//! its own annotated record, no assembly) is byte-equal to the gate read from the built piece, as before.
//! Seed 3101: Blood Moor alone (the zip profile `--level blood-moor --seed 3101`) and the Rogue Encampment +
//! Blood Moor joined plan, on the installed game files and the region-5 from_window_sources ring outputs. CPU only.
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine, variation_factory};
use d2r_map::generation::world::WorldConfig;
use d2r_map::placement::MapPlan;
use std::path::PathBuf;
use std::sync::Arc;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

type Plans = Vec<(&'static str, MapPlan)>;

fn plans(root: &std::path::Path) -> Result<Plans, Box<dyn std::error::Error>> {
    let inputs = ProducerInputs::from_window_sources(root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(root)?))?;
    let mut g = SeedGenerator::open(root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let moor = g.act1_level_plan(UserSeed::CommandLine(3101), 0, 2, &opts)?.plan;
    let joined = g.joined_plan(UserSeed::CommandLine(3101), 0, &[1, 2], &opts)?.plan;
    Ok(vec![("blood moor", moor), ("camp + blood moor", joined)])
}

fn engine(root: &std::path::Path, plan: &MapPlan) -> Result<WindowEngine, Box<dyn std::error::Error>> {
    let inputs = ProducerInputs::from_window_sources(root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(root)?))?;
    Ok(WindowEngine::new(inputs.with_plan(plan.clone())?, EngineConfig::default()))
}

#[test]
#[ignore = "reads the generated region-5 pipeline17 terrain outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn early_gate_equals_the_built_piece_gate_on_seed_3101() -> Result<(), Box<dyn std::error::Error>> {
    d2r_assets::gamefiles::require();
    let root = root();
    let plans = plans(&root)?;
    for (name, plan) in &plans {
        // Early: the gate first, on a fresh engine (piece 0 not built).
        let early_engine = engine(&root, plan)?;
        let early = early_engine.piece_gate(0)?.to_bmcol();
        // As before: piece 0 built first, then the gate reads its record.
        let built_engine = engine(&root, plan)?;
        built_engine.piece(0)?;
        let built = built_engine.piece_gate(0)?.to_bmcol();
        assert_eq!(early.len(), built.len(), "{name}: gate size");
        assert!(early == built, "{name}: early gate differs from the built piece gate");
        // The early engine's own piece build afterwards gives the same gate again.
        early_engine.piece(0)?;
        assert!(early_engine.piece_gate(0)?.to_bmcol() == built, "{name}: gate after the piece build differs");
        eprintln!("gate1177 {name}: early gate byte-equal ({} bytes)", early.len());
    }
    Ok(())
}
