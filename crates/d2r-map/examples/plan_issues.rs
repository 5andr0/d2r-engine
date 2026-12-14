//! Assembly issues of a MapPlan, grouped: assembles the plan as engine
//! piece 0 through the same `assemble_piece` the window engine uses and prints every issue
//! reason with its count and distinct subjects.
//!
//! Usage: plan_issues --plan <json> [--out <issues.json>]
//! Env: D2R_WINDOW_FIXTURE_ROOT (repo with the from_window_sources inputs).
use d2r_map::generation::window_producer::{RetainedRingFiles, ProducerInputs};
use d2r_map::generation::world::{PieceRecord, WorldConfig, assemble_piece};
use d2r_map::placement::MapPlan;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let root = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()));
    let plan: MapPlan = serde_json::from_slice(&std::fs::read(arg("--plan").ok_or("--plan <json>")?)?)?;
    let compute = Arc::new(RetainedRingFiles::region5(&root)?);
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), compute)?;
    let layout = serde_json::to_value(plan.to_layout(&*inputs.layout)?)?;
    let mut rec = PieceRecord {
        index: 0,
        layout_seed: plan.seed,
        attempt: 0,
        rejected: Vec::new(),
        layout,
        layout_sha256: String::new(),
        assembly: None,
        layout_time: Duration::ZERO,
        assembly_time: Duration::ZERO,
    };
    let mut src = (inputs.source)()?;
    let mut reader = d2r_map::generation::assembly::DefinitionReader::new(&mut *src);
    assemble_piece(&mut rec, &inputs.assembly, &mut reader)?;
    let a = rec.assembly.as_ref().ok_or("not assembled")?;
    println!("{} placements, {} issues, {} missing presets", a.placements.len(), a.issue_count(), a.missing_presets.len());
    let mut by: BTreeMap<String, BTreeMap<String, u32>> = BTreeMap::new();
    let mut all = Vec::new();
    for i in a.issues() {
        let reason = i["reason"].as_str().unwrap_or("?").to_owned();
        let mut subj = i.clone();
        if let Some(o) = subj.as_object_mut() {
            o.remove("reason");
        }
        let s = subj.to_string();
        *by.entry(reason).or_default().entry(s.chars().take(200).collect()).or_default() += 1;
        all.push(i.clone());
    }
    for (reason, m) in &by {
        println!("{} x {reason} ({} distinct)", m.values().sum::<u32>(), m.len());
        for (s, n) in m.iter().take(12) {
            println!("    {n:>4}  {s}");
        }
    }
    if let Some(out) = arg("--out") {
        std::fs::write(out, serde_json::to_vec_pretty(&Value::Array(all))?)?;
    }
    Ok(())
}
