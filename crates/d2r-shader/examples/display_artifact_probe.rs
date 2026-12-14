//! CPU typed original display products; no device or display-renderer proof.
use d2r_shader::{
    cache::CacheIdentity,
    display::{self, DisplayGraphics},
};
use std::{fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<_> = std::env::args().collect();
    if a.len() != 4 {
        return Err("Usage: display_artifact_probe ORIGINAL_TRANSLATION_PROBE EXPLICIT_LUT_STORAGE_VIEW FRESH_OUTPUT".into());
    }
    let base = PathBuf::from(&a[1]);
    let out = PathBuf::from(&a[3]);
    if out.exists() {
        return Err("Preserve existing output".into());
    }
    let original: serde_json::Value =
        serde_json::from_slice(&fs::read(base.join("receipt.json"))?)?;
    let compiler = serde_json::from_value(original["compiler"].clone())?;
    let view = serde_json::from_slice(&fs::read(&a[2])?)?;
    fs::create_dir_all(&out)?;
    let mut graphics = Vec::new();
    let mut pairs = Vec::new();
    let mut vertex = None;
    let options = d2r_shader::ConversionOptions {
        r32_uint_bindings: vec![],
        draw_base_instance: None,
        triangle_list_only: true,
    };
    for s in DisplayGraphics::ALL {
        let p = display::profile(s);
        let bytes = fs::read(base.join(&p.identity).join("translated.spv"))?;
        let (artifact, lowered) = match display::convert_graphics(&bytes, &p, &options) {
            Ok(v) => v,
            Err(e) => {
                graphics
                    .push(serde_json::json!({"profile":p,"supported":false,"error":e.to_string()}));
                continue;
            }
        };
        let id = CacheIdentity::original_wgsl(&p, &compiler, &bytes, &options);
        d2r_shader::cache::store(&out.join("cache"), &id, &artifact, &lowered)?;
        let loaded = d2r_shader::cache::load(&out.join("cache"), &id)?.ok_or("Cache absent")?;
        if loaded.1 != lowered || loaded.0.wgsl != artifact.wgsl {
            return Err("Display cache mismatch".into());
        }
        let dir = out.join(&p.identity);
        fs::create_dir(&dir)?;
        fs::write(dir.join("lowered.spv"), &lowered)?;
        fs::write(dir.join("shader.wgsl"), &artifact.wgsl)?;
        if s == DisplayGraphics::Fullscreen0 {
            vertex = Some((artifact.clone(), lowered.clone(), id.clone()))
        } else {
            let (v, vl, vi) = vertex.as_ref().ok_or("Fullscreen vertex absent")?;
            let (pair, linked) = d2r_shader::link::link_original_pair(
                v,
                &artifact,
                vl,
                &lowered,
                vi,
                &id,
                "triangle-list",
            )?;
            if linked != *vl || !pair.copied.is_empty() {
                return Err("Display linkage altered vertex program".into());
            }
            fs::write(dir.join("pair.json"), serde_json::to_vec_pretty(&pair)?)?;
            fs::write(dir.join("linked-fragment.wgsl"), &pair.fragment_wgsl)?;
            if let Some(report) = &pair.fragment_input_projection {
                let (input_projected, again) = d2r_shader::display_pair_input::lower(&lowered, vl)?;
                if again.fragment_output_sha256 != report.fragment_output_sha256 {
                    return Err("Pair interface replay mismatch".into());
                }
                fs::write(dir.join("linked-fragment.spv"), input_projected)?;
            }
            pairs.push(serde_json::json!({"fragment":p.identity,"pair":pair,"vertex_identity":vi,"fragment_identity":id}));
        }
        graphics.push(serde_json::json!({"profile":p,"supported":true,"identity":id,"artifact":artifact,"cache_roundtrip":true}));
    }
    let p = display::compute_profile();
    let bytes = fs::read(base.join(&p.identity).join("translated.spv"))?;
    let (artifact, lowered) = display::convert_compute(&bytes, &p, &compiler, &view)?;
    fs::write(
        out.join("uncached-compute.json"),
        serde_json::to_vec_pretty(&artifact)?,
    )?;
    let reparsed = naga::front::wgsl::parse_str(&artifact.wgsl)?;
    fs::write(
        out.join("reparsed-compute-layout.json"),
        serde_json::to_vec_pretty(&d2r_shader::reflection::reflect(&reparsed)?)?,
    )?;
    let id = CacheIdentity::original_compute_wgsl(&p, &compiler, &bytes, &view)?;
    d2r_shader::cache::store(&out.join("cache"), &id, &artifact, &lowered)?;
    let loaded = d2r_shader::cache::load(&out.join("cache"), &id)?.ok_or("Compute cache absent")?;
    if loaded.1 != lowered || loaded.0.wgsl != artifact.wgsl {
        return Err("Compute cache mismatch".into());
    }
    let dir = out.join(&p.identity);
    fs::create_dir(&dir)?;
    fs::write(dir.join("lowered.spv"), &lowered)?;
    fs::write(dir.join("shader.wgsl"), &artifact.wgsl)?;
    let all_stages_cpu_validated =
        graphics.len() == 5 && pairs.len() == 4 && graphics.iter().all(|v| v["supported"] == true);
    let receipt = serde_json::json!({"CPU_only":true,"GPU":false,"actual_Mac":false,"all_stages_cpu_validated":all_stages_cpu_validated,"graphics":graphics,"pairs":pairs,"compute":{"profile":p,"identity":id,"artifact":artifact,"cache_roundtrip":true,"host_dispatch":[9,9,9],"required_minimum_workgroup_invocations":512},"qualification":"Original compute+four graphics shader pairs CPU conversion/link/cache only; no device/display-renderer/numerical/portrait/Metal proof. Explicit original descriptor, fresh-default controls, source formats/samplers and accepted host bindings remain required."});
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(&receipt)?,
    )?;
    println!(
        "Original display typed artifacts/cache replay completed; inspect all_stages_cpu_validated. No GPU."
    );
    Ok(())
}
