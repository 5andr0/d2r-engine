//! Whole original Water pair, strict historical Waves26 NULL domain. CPU only.
use d2r_shader::{
    cache::CacheIdentity,
    compiler::{CompilerModule, Stage, extract_original},
    water_waves as water,
};
use std::{fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().collect();
    if args.len() != 5 {
        return Err(
            "water_waves26_probe EXTRACTED APPROVED_COMPILER EXPLICIT_INPUTS FRESH_OUTPUT".into(),
        );
    }
    let root = PathBuf::from(&args[1]);
    let out = PathBuf::from(&args[4]);
    if out.exists() {
        return Err("preserve output".into());
    }
    let inputs: Vec<water::Inputs> = serde_json::from_slice(&fs::read(&args[3])?)?;
    let compiler = unsafe { CompilerModule::open(std::path::Path::new(&args[2])) }?;
    fs::create_dir_all(&out)?;
    let mut cases = vec![];
    let mut linked = vec![];
    for stage in [Stage::Vertex, Stage::Fragment] {
        let p = water::profile(stage);
        let original = extract_original(&p, |name| Ok(fs::read(root.join(name))?))?;
        let (spv, bindings, messages) = compiler.translate(&p, &original)?;
        fs::write(out.join(format!("{}-translated.spv", stage.name())), &spv)?;
        let input = inputs
            .iter()
            .find(|i| i.stage == stage)
            .ok_or("explicit stage capability absent")?;
        let options = d2r_shader::ConversionOptions {
            r32_uint_bindings: vec![],
            draw_base_instance: None,
            triangle_list_only: true,
        };
        let images = water::specialize_images(&spv, &p, input)?.0;
        fs::write(out.join(format!("{}-images.spv", stage.name())), &images)?;
        let all = water::specialize(&spv, &p, input)?.0;
        fs::write(out.join(format!("{}-nulls.spv", stage.name())), &all)?;
        let signed = d2r_shader::integer::legalize_integer_kinds(&all)?.0;
        fs::write(out.join(format!("{}-signed.spv", stage.name())), &signed)?;
        let (artifact, bytes) = water::convert(&spv, &p, input, &options)?;
        let identity = CacheIdentity::original_water_waves_wgsl(
            &p,
            &compiler.identity,
            &spv,
            &options,
            input,
        )?;
        d2r_shader::cache::store(&out.join("cache"), &identity, &artifact, &bytes)?;
        let replay =
            d2r_shader::cache::load(&out.join("cache"), &identity)?.ok_or("missing cache")?;
        if replay.1 != bytes || replay.0.wgsl != artifact.wgsl {
            return Err("cache replay differs".into());
        }
        fs::write(out.join(format!("{}-lowered.spv", stage.name())), &bytes)?;
        fs::write(out.join(format!("{}.wgsl", stage.name())), &artifact.wgsl)?;
        cases.push(serde_json::json!({"profile":p,"input":input,"translated_sha256":d2r_shader::sha256(&spv),"bindings":bindings,"messages":messages,"conversion":{"artifact":artifact,"cache_replayed":true},"identity":identity,"stage_key":identity.key()?}));
        linked.push((artifact, bytes, identity));
    }
    let (v, vl, vi) = &linked[0];
    let (p, pl, pi) = &linked[1];
    let (pair, spv) = d2r_shader::link::link_original_pair(v, p, vl, pl, vi, pi, "triangle-list")?;
    if spv != *vl || !pair.copied.is_empty() || pair.consumed_varyings != 5 {
        return Err("unexpected pair change".into());
    }
    fs::write(out.join("linked-vs.spv"), &spv)?;
    fs::write(out.join("linked-vs.wgsl"), &pair.vertex_wgsl)?;
    fs::write(out.join("fragment.wgsl"), &pair.fragment_wgsl)?;
    fs::write(out.join("pair.json"), serde_json::to_vec_pretty(&pair)?)?;
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"CPU_only":true,"GPU":false,"actual_Mac":false,"runtime_admitted":false,"compiler":compiler.identity,"cases":cases,"vertex_identity":vi,"fragment_identity":pi,"vertex_artifact":v,"fragment_artifact":p,"pair":pair,"qualification":"Strict historical Waves26 isolated NULL-buffer/image domain. No physical zero resources, current opaque scene, gameplay reflection, native numerical, Metal or full-map proof. SourceWater45 separate."}),
        )?,
    )?;
    Ok(())
}
