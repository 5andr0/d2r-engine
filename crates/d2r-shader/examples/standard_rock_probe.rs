//! CPU original water profile audit, no scene/default/resource fabrication.
use d2r_shader::{
    compiler::{CompilerModule, Stage, extract_original},
    standard_rock as water,
};
use std::{fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<_> = std::env::args().collect();
    if a.len() != 5 && a.len() != 6 {
        return Err(
            "standard_rock_probe EXTRACTED APPROVED_COMPILER EXPLICIT_INPUTS_JSON FRESH_OUTPUT [--prepare]".into(),
        );
    }
    let root = PathBuf::from(&a[1]);
    let out = PathBuf::from(&a[4]);
    if out.exists() {
        return Err("preserve existing output".into());
    }
    let inputs: Vec<water::Inputs> = serde_json::from_slice(&fs::read(&a[3])?)?;
    let c = unsafe { CompilerModule::open(std::path::Path::new(&a[2])) }?;
    fs::create_dir_all(&out)?;
    let mut result = vec![];
    let prepare = a.len() == 6 && a[5] == "--prepare";
    let mut linked_inputs = vec![];
    for stage in [Stage::Vertex, Stage::Fragment] {
        let p = water::profile(stage);
        let dxbc = extract_original(&p, |path| Ok(fs::read(root.join(path))?))?;
        let (spv, bindings, messages) = c.translate(&p, &dxbc)?;
        fs::write(out.join(format!("{}-translated.spv", stage.name())), &spv)?;
        let o = d2r_shader::ConversionOptions {
            r32_uint_bindings: vec![],
            draw_base_instance: None,
            triangle_list_only: true,
        };
        let explicit = inputs
            .iter()
            .find(|v| v.stage == stage)
            .ok_or("explicit stage inputs absent")?;
        let (specialized, _) = water::specialize_null_images(&spv, &p, explicit)?;
        fs::write(
            out.join(format!("{}-null-specialized.spv", stage.name())),
            &specialized,
        )?;
        let typed = if explicit.views.is_empty() {
            specialized
        } else {
            d2r_shader::typed_buffer::lower(&specialized, &explicit.views)?.0
        };
        fs::write(
            out.join(format!("{}-typed-specialized.spv", stage.name())),
            &typed,
        )?;
        let signed = d2r_shader::integer::legalize_integer_kinds(&typed)?.0;
        fs::write(out.join(format!("{}-signed.spv", stage.name())), &signed)?;
        let (art, b) = water::convert(&spv, &p, explicit, &o)?;
        fs::write(
            out.join(format!("{}-artifact.json", stage.name())),
            serde_json::to_vec_pretty(&art)?,
        )?;
        let wg = naga::front::wgsl::parse_str(&art.wgsl)?;
        fs::write(
            out.join(format!("{}-wgsl-layout.json", stage.name())),
            serde_json::to_vec_pretty(&d2r_shader::reflection::reflect(&wg)?)?,
        )?;
        let identity = d2r_shader::cache::CacheIdentity::original_standard_rock_wgsl(
            &p,
            &c.identity,
            &spv,
            &o,
            explicit,
        )?;
        if !prepare {
            d2r_shader::cache::store(&out.join("cache"), &identity, &art, &b)?;
            let replay =
                d2r_shader::cache::load(&out.join("cache"), &identity)?.ok_or("missing cache")?;
            if replay.1 != b || replay.0.wgsl != art.wgsl {
                return Err("cache replay differs".into());
            }
        }
        fs::write(out.join(format!("{}.wgsl", stage.name())), &art.wgsl)?;
        fs::write(out.join(format!("{}-lowered.spv", stage.name())), &b)?;
        result.push(serde_json::json!({"profile":p,"translated_sha256":d2r_shader::sha256(&spv),"bindings":bindings,"messages":messages,"identity":identity,"stage_key":identity.key()?,"inputs":explicit,"conversion":{"artifact":art,"cache_replayed":!prepare}}));
        linked_inputs.push((art, b, identity));
    }
    if prepare {
        fs::write(
            out.join("prepare-receipt.json"),
            serde_json::to_vec_pretty(&result)?,
        )?;
        return Ok(());
    }
    let (v, vl, vi) = &linked_inputs[0];
    let (p, pl, pi) = &linked_inputs[1];
    let (pair, linked) =
        d2r_shader::link::link_original_pair(v, p, vl, pl, vi, pi, "triangle-list")?;
    if linked != *vl || !pair.copied.is_empty() || pair.consumed_varyings != 4 {
        return Err("unexpected Water pair change".into());
    }
    fs::write(out.join("linked-vs.spv"), &linked)?;
    fs::write(out.join("linked-vs.wgsl"), &pair.vertex_wgsl)?;
    fs::write(out.join("fragment.wgsl"), &pair.fragment_wgsl)?;
    fs::write(out.join("pair.json"), serde_json::to_vec_pretty(&pair)?)?;
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"CPU_only":true,"GPU":false,"actual_Mac":false,"runtime_admitted":false,"compiler":c.identity,"stages":result,"vertex_identity":vi,"fragment_identity":pi,"vertex_artifact":v,"fragment_artifact":p,"pair":pair,"qualification":"Complete original Standardrock programs; explicit NULL39 and SourceBank45 unit-record descriptor contract only. Required other arrays/images remain actual source inputs, never synthesized. Full source frame/material tail/sampler/loaded image/cohort/pass contracts remain required; no native numerical/Metal/fullscene proof."}),
        )?,
    )?;
    Ok(())
}
