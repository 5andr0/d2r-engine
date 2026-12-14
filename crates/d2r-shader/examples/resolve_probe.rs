//! Original container→source-built compiler→exact Bevy resolve shader artifacts.
use d2r_shader::{
    cache::CacheIdentity,
    compiler::{CompilerModule, Stage, extract_original},
    resolve,
};
use std::{fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<_> = std::env::args().collect();
    if a.len() != 4 {
        return Err("Usage: resolve_probe ORIGINAL_EXTRACTED_ROOT ABSOLUTE_REVIEWED_COMPILER_MODULE FRESH_OUTPUT".into());
    }
    let root = PathBuf::from(&a[1]);
    let out = PathBuf::from(&a[3]);
    if out.exists() {
        return Err("Output exists".into());
    }
    let profiles = [
        resolve::profile(Stage::Vertex),
        resolve::profile(Stage::Fragment),
    ];
    let original = profiles
        .iter()
        .map(|p| extract_original(p, |name| Ok(fs::read(root.join(name))?)))
        .collect::<Result<Vec<_>, _>>()?;
    // SAFETY: caller explicitly approves this separately source-built module.
    let compiler = unsafe { CompilerModule::open(std::path::Path::new(&a[2])) }?;
    fs::create_dir_all(&out)?;
    let mut cases = Vec::new();
    let mut linked_inputs = Vec::new();
    for (p, dxbc) in profiles.iter().zip(original) {
        let (spv, bindings, messages) = compiler.translate(p, &dxbc)?;
        let options = d2r_shader::ConversionOptions {
            r32_uint_bindings: vec![],
            draw_base_instance: None,
            triangle_list_only: true,
        };
        let (artifact, lowered) = resolve::convert(&spv, p, &options)?;
        let identity = CacheIdentity::original_wgsl(p, &compiler.identity, &spv, &options);
        d2r_shader::cache::store(&out.join("cache"), &identity, &artifact, &lowered)?;
        let replay =
            d2r_shader::cache::load(&out.join("cache"), &identity)?.ok_or("Cache missing")?;
        if replay.1 != lowered || replay.0.wgsl != artifact.wgsl {
            return Err("Cache replay mismatch".into());
        }
        let stage = p.stage.name();
        fs::write(out.join(format!("{stage}-translated.spv")), &spv)?;
        fs::write(out.join(format!("{stage}-lowered.spv")), &lowered)?;
        fs::write(out.join(format!("{stage}.wgsl")), &artifact.wgsl)?;
        cases.push(serde_json::json!({"profile":p,"artifact":artifact,"cache_identity":identity,"stage_key":identity.key()?,"bindings":bindings,"messages":messages,"translated_sha256":d2r_shader::sha256(&spv),"compiler":compiler.identity,"cache_roundtrip":true}));
        linked_inputs.push((artifact, lowered, identity));
    }
    let (v, vl, vi) = &linked_inputs[0];
    let (p, pl, pi) = &linked_inputs[1];
    let (pair, linked) =
        d2r_shader::link::link_original_pair(v, p, vl, pl, vi, pi, "triangle-list")?;
    if linked != *vl || !pair.copied.is_empty() || pair.consumed_varyings != 1 {
        return Err("Expected unchanged exact resolve pair".into());
    }
    fs::write(out.join("linked-vs.spv"), &linked)?;
    fs::write(out.join("linked-vs.wgsl"), &pair.vertex_wgsl)?;
    fs::write(out.join("fragment.wgsl"), &pair.fragment_wgsl)?;
    fs::write(out.join("pair.json"), serde_json::to_vec_pretty(&pair)?)?;
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"CPU_only":true,"GPU":false,"actual_Mac":false,"cases":cases,"vertex_identity":vi,"fragment_identity":pi,"vertex_artifact":v,"fragment_artifact":p,"pair":pair,"qualification":"Exact original resolve programs and accepted authored pass inputs; no GPU/framegraph/Metal proof. t13 is an actual zero texture, not NULL."}),
        )?,
    )?;
    println!(
        "Original resolve pair {} WGSL-valid/cache-replayed; no GPU/Mac claim.",
        pair.key
    );
    Ok(())
}
