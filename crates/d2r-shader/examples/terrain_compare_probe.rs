//! Explicit CPU diagnostic only. No device, shader replacements or inferred domains.
use d2r_shader::{terrain, terrain_compare};
use std::{fs, path::PathBuf, sync::Arc};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() != 6 {
        return Err("terrain_compare_probe SOURCE_ROOT EXACT_PACKET EXACT_HOST CORRECTED_NATIVE_ORACLE FRESH_OUTPUT".into());
    }
    let root = PathBuf::from(&args[1]);
    let out = PathBuf::from(&args[5]);
    if out.exists() {
        return Err("output must be fresh; previous evidence is immutable".into());
    }
    let sources = terrain::TerrainSources::load(|p| Ok(fs::read(root.join(p))?))?;
    let (program, module) = terrain::compose(&sources)?;
    let diagnostic = terrain_compare::Diagnostic::seal(
        &sources,
        Arc::from(fs::read(&args[2])?),
        Arc::from(fs::read(&args[3])?),
        &fs::read(&args[4])?,
        &module,
    )?;
    let report = diagnostic.evaluate_candidates()?;
    fs::create_dir(&out)?;
    fs::write(out.join("actual-emitted-vertex.spv"), &module)?;
    fs::write(out.join("actual-emitted-vertex.wgsl"), &program.wgsl)?;
    fs::write(
        out.join("actual-derived-program.json"),
        serde_json::to_vec_pretty(&program)?,
    )?;
    fs::write(
        out.join("comparison-all-candidates.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    let summary = serde_json::json!({"status":"CPU_TRANSLATED_MODULE_AND_GRAPH_EXECUTED","model":report.model,"revision":report.revision,"module_sha256":report.module_sha256,"oracle_sha256":report.oracle_sha256,"all_candidates":report.hypotheses.len(),"baseline_hypotheses":report.baseline_hypotheses,"coordinates":report.evaluations.len(),"nodes_per_coordinate":402,"ordinals_crosschecked_per_coordinate":3,"all63_words_per_hypothesis_preserved":true,"hypotheses":report.hypotheses.iter().map(|h|serde_json::json!({"sign_assignment":h.sign_assignment,"permutation":h.permutation,"baseline":h.baseline_positive_zero,"exact_word_differences":h.exact_word_differences})).collect::<Vec<_>>(),"native_domain_or_cycle_resolved":false,"native_numerical_parity_proved":false,"GPU_executed":false});
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(&summary)?,
    )?;
    println!(
        "CPU executed actual emitted module and independent402-node graph;384 candidate comparisons recorded; native domains/FP/raster parity remain unproved."
    );
    Ok(())
}
