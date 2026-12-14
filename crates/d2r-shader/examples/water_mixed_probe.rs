//! Normal CPU source-built conversion for the NEW controlled mixed160 fixture.
//! Does not create a device, transform/upload light records, or admit a scene.
use d2r_shader::{
    compiler::{CompilerModule, Stage},
    water_mixed::{self, HostInput, SourceWitness},
};
use std::{fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().collect();
    if args.len() != 6 {
        return Err("water_mixed_probe EXTRACTED APPROVED_COMPILER BANK45_ROOT EXPLICIT_CONTROLLED_CONFIG FRESH_OUTPUT".into());
    }
    let source = PathBuf::from(&args[1]);
    let host = PathBuf::from(&args[3]);
    let config = PathBuf::from(&args[4]);
    let out = PathBuf::from(&args[5]);
    if out.exists() {
        return Err("preserve existing output".into());
    }
    let paths = [
        "native/src/source_water45.h",
        "native/src/source_light_grid26.h",
        "native/src/particle_capture_loop.h",
        "native/src/main.cpp",
        "layout28/water.bin",
        "waypoint26/lights.bin",
        "unit-world.bin",
    ];
    let w = SourceWitness::seal(
        |role| {
            let at = HostInput::ALL
                .iter()
                .position(|r| *r == role)
                .ok_or_else(|| d2r_shader::ShaderError::Invalid("host role".into()))?;
            Ok(fs::read(if role == HostInput::ControlledConfig {
                config.clone()
            } else {
                host.join(paths[at])
            })?)
        },
        |p| Ok(fs::read(source.join(p))?),
    )?;
    let compiler = unsafe { CompilerModule::open(std::path::Path::new(&args[2])) }?;
    fs::create_dir_all(&out)?;
    let mut results = vec![];
    let mut products = vec![];
    for stage in [Stage::Vertex, Stage::Fragment] {
        let p = water_mixed::profile(stage);
        let (raw, bindings, messages) = compiler.translate(&p, w.code(stage))?;
        // Preserve actual normal compiler output before checking predicted pins.
        fs::write(out.join(format!("{}-translated.spv", stage.name())), &raw)?;
        fs::write(
            out.join(format!("{}-translation.json", stage.name())),
            serde_json::to_vec_pretty(
                &serde_json::json!({"profile":p,"actual_sha256":d2r_shader::sha256(&raw),"bindings":bindings,"messages":messages}),
            )?,
        )?;
        let o = d2r_shader::ConversionOptions {
            r32_uint_bindings: vec![],
            draw_base_instance: None,
            triangle_list_only: true,
        };
        let (specialized, reports) = water_mixed::specialize_null_images(&raw, &p, &w)?;
        fs::write(
            out.join(format!("{}-null-specialized.spv", stage.name())),
            &specialized,
        )?;
        fs::write(
            out.join(format!("{}-null-reports.json", stage.name())),
            serde_json::to_vec_pretty(&reports)?,
        )?;
        let domain = w.domain(stage);
        let typed = if domain.views.is_empty() {
            specialized
        } else {
            d2r_shader::typed_buffer::lower(&specialized, &domain.views)?.0
        };
        fs::write(
            out.join(format!("{}-typed-specialized.spv", stage.name())),
            &typed,
        )?;
        let signed = d2r_shader::integer::legalize_integer_kinds(&typed)?.0;
        fs::write(out.join(format!("{}-signed.spv", stage.name())), &signed)?;
        let (a, b) = water_mixed::convert(&raw, &p, &w, &o)?;
        let i = d2r_shader::cache::CacheIdentity::original_water_mixed_wgsl(
            &p,
            &compiler.identity,
            &raw,
            &o,
            &w,
        )?;
        water_mixed::validate_cached_for_witness(&i, &a, &b, &w)?;
        d2r_shader::cache::store(&out.join("cache"), &i, &a, &b)?;
        let (replay, replay_b) =
            d2r_shader::cache::load(&out.join("cache"), &i)?.ok_or("missing replay")?;
        water_mixed::validate_cached_for_witness(&i, &replay, &replay_b, &w)?;
        if replay.wgsl != a.wgsl || replay_b != b {
            return Err("cache replay differs".into());
        }
        fs::write(out.join(format!("{}.wgsl", stage.name())), &a.wgsl)?;
        fs::write(
            out.join(format!("{}-artifact.json", stage.name())),
            serde_json::to_vec_pretty(&a)?,
        )?;
        fs::write(out.join(format!("{}-lowered.spv", stage.name())), &b)?;
        results.push(serde_json::json!({"profile":p,"domain":domain,"identity":i,"key":i.key()?,"artifact":a,"cache_replayed":true}));
        products.push((a, b, i));
    }
    let (v, vb, vi) = &products[0];
    let (p, pb, pi) = &products[1];
    let (pair, b) = d2r_shader::link::link_original_pair(v, p, vb, pb, vi, pi, "triangle-list")?;
    if b != *vb || pair.consumed_varyings != 5 || !pair.copied.is_empty() {
        return Err("unexpected mixed Water link delta".into());
    }
    fs::write(out.join("linked-vs.spv"), &b)?;
    fs::write(out.join("pair.json"), serde_json::to_vec_pretty(&pair)?)?;
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"schema":"ControlledMixedWater35CpuProducts-v1","CPU_only":true,"GPU":false,"actual_Mac":false,"runtime_admitted":false,"compiler":compiler.identity,"stages":results,"pair":pair,"controlled_frame":w.controlled_frame(),"qualification":"Full exact original shader pair under a NEW source-backed static mixed160/typed-NULL host fixture. Captured banks/world records are not current frame uploads. Actual view-space lights, original full setters/material tail, same-frame current opaque/depth/fluid and Bevy allocation/cohort/last-use remain required; no native numerical/Metal/fullscene proof."}),
        )?,
    )?;
    Ok(())
}
