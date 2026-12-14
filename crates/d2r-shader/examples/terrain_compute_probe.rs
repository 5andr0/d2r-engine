//! CPU compile/export only; no App, device, dispatch or inferred native domains.
use d2r_shader::{terrain, terrain_compute};
use std::{fs, path::PathBuf, sync::Arc};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() != 5 {
        return Err("terrain_compute_probe SOURCE_ROOT EXACT_NATIVE08_PACKET EXACT_NATIVE08_HOST FRESH_OUTPUT".into());
    }
    let root = PathBuf::from(&args[1]);
    let out = PathBuf::from(&args[4]);
    if out.exists() {
        return Err("fresh output required".into());
    }
    let sources = terrain::TerrainSources::load(|p| Ok(fs::read(root.join(p))?))?;
    let inputs = terrain_compute::Inputs::seal(
        &sources,
        Arc::from(fs::read(&args[2])?),
        Arc::from(fs::read(&args[3])?),
    )?;
    let (artifact, bytes) = terrain_compute::compose(&sources)?;
    terrain_compute::validate(&sources, &artifact, &bytes)?;
    let (_, vertex) = terrain::compose(&sources)?;
    fs::create_dir(&out)?;
    fs::write(out.join("compute.spv"), &bytes)?;
    fs::write(out.join("compute.wgsl"), &artifact.wgsl)?;
    fs::write(
        out.join("compute-artifact.json"),
        serde_json::to_vec_pretty(&artifact)?,
    )?;
    fs::write(out.join("source-vertex.spv"), &vertex)?;
    for (name, data) in [
        ("whole-vb.bin", inputs.vertex_bytes()),
        ("whole-ib.bin", inputs.index_bytes()),
        ("full-banks.bin", inputs.bank_bytes()),
        ("diagnostic-domain-candidates.bin", inputs.domain_bytes()),
    ] {
        fs::write(out.join(name), data)?;
    }
    let mut cases = vec![];
    for case in 0..4 {
        inputs.validate_dispatch(case, [3, 1, 1], [1, 1, 1], 252)?;
        fs::write(
            out.join(format!("draw{case}.bin")),
            inputs.draw_bytes(case)?,
        )?;
        cases.push(
            (0..3)
                .map(|ordinal| inputs.candidate(case as u32, ordinal))
                .collect::<Result<Vec<_>, _>>()?,
        );
    }
    let receipt = serde_json::json!({"profile":artifact.profile,"revision":artifact.revision,"static_program_key":artifact.static_key,"compute_sha256":artifact.compute_spirv_sha256,"source_vertex_sha256":artifact.source_vertex_spirv_sha256,"abi":artifact.abi,"layout":artifact.layout,"entrypoint_used_resources":artifact.entrypoint_used_resources,"candidates_from_same_owned_domain_bytes":cases,"actual_input_hashes":{"VB":d2r_shader::sha256(inputs.vertex_bytes()),"IB":d2r_shader::sha256(inputs.index_bytes()),"fullbanks":d2r_shader::sha256(inputs.bank_bytes()),"domains":d2r_shader::sha256(inputs.domain_bytes())},"status":"CPU_WGSL_VALIDATED_DIAGNOSTIC_ONLY","all402_source_ops_and426_external_loads_preserved":true,"new_capture_output_words":63,"original_stages_relabelled":false,"GPU_executed":false,"native_domain_cycle_ready":false,"world_or_resourceReady":false});
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(&receipt)?,
    )?;
    println!(
        "Mechanical402-node diagnostic compute wrapper CPU validated/exported; no GPU or Terrain readiness claimed."
    );
    Ok(())
}
