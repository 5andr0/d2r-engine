//! CPU-only exact accepted body/hair shader artifacts for Bevy extensions.
use d2r_shader::{
    actor::{ActorShader, profile},
    cache::CacheIdentity,
    null_srv::NullSrvFixture,
};
use std::{collections::BTreeMap, fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<_> = std::env::args().collect();
    if a.len() != 6 {
        return Err("Usage: material_pair_probe ORIGINAL_PROBE_DIRECTORY EXPLICIT_VIEWS.json EXPLICIT_PRIMARY_NULL.json EXPLICIT_ADDITIONAL_NULL.json FRESH_OUTPUT".into());
    }
    let base = PathBuf::from(&a[1]);
    let out = PathBuf::from(&a[5]);
    if out.exists() {
        return Err("Output exists".into());
    }
    let old: serde_json::Value = serde_json::from_slice(&fs::read(base.join("receipt.json"))?)?;
    let compiler = serde_json::from_value(old["compiler"].clone())?;
    let views: BTreeMap<String, Vec<d2r_shader::typed_buffer::StorageView>> =
        serde_json::from_slice(&fs::read(&a[2])?)?;
    let primary: BTreeMap<String, NullSrvFixture> = serde_json::from_slice(&fs::read(&a[3])?)?;
    let additional: BTreeMap<String, Vec<NullSrvFixture>> =
        serde_json::from_slice(&fs::read(&a[4])?)?;
    let vp = profile(ActorShader::ActorVertex4);
    let vb = fs::read(base.join(&vp.identity).join("translated.spv"))?;
    let options = d2r_shader::ConversionOptions {
        r32_uint_bindings: vec![],
        draw_base_instance: None,
        triangle_list_only: true,
    };
    let (v, vl) = d2r_shader::convert_spirv(&vb, &options)?;
    let vi = CacheIdentity::original_wgsl(&vp, &compiler, &vb, &options);
    fs::create_dir_all(&out)?;
    let mut cases = Vec::new();
    for s in [
        ActorShader::HairOpaque6,
        ActorShader::HairWeighted7,
        ActorShader::ActorSkin152,
        ActorShader::ActorBody104,
    ] {
        let p = profile(s);
        let bytes = fs::read(base.join(&p.identity).join("translated.spv"))?;
        let source_views = views.get(&p.identity).ok_or("Explicit views absent")?;
        let first = primary
            .get(&p.identity)
            .ok_or("Explicit primary null fixture absent")?;
        let extra = additional
            .get(&p.identity)
            .ok_or("Explicit additional null fixture set absent")?;
        let (artifact, lowered) = d2r_shader::convert_actor_with_material_null_fixtures(
            &bytes,
            &p,
            &options,
            source_views,
            first,
            extra,
        )?;
        let mut identity = CacheIdentity::original_wgsl(&p, &compiler, &bytes, &options);
        identity.typed_buffer_views = source_views.clone();
        identity.null_srv_fixture = Some(first.clone());
        identity.additional_null_srv_fixtures = extra.clone();
        d2r_shader::cache::store(&out.join("cache"), &identity, &artifact, &lowered)?;
        let replay =
            d2r_shader::cache::load(&out.join("cache"), &identity)?.ok_or("Cache missing")?;
        if replay.1 != lowered || replay.0.wgsl != artifact.wgsl {
            return Err("Cache mismatch".into());
        }
        let (pair, linked) = d2r_shader::link::link_original_pair(
            &v,
            &artifact,
            &vl,
            &lowered,
            &vi,
            &identity,
            "triangle-list",
        )?;
        if !pair.copied.is_empty() || pair.consumed_varyings != 4 || linked != vl {
            return Err("Expected unchanged material pair VS".into());
        }
        let dir = out.join(&p.identity);
        fs::create_dir(&dir)?;
        fs::write(dir.join("lowered.spv"), &lowered)?;
        fs::write(dir.join("shader.wgsl"), &artifact.wgsl)?;
        fs::write(dir.join("linked-vs.spv"), &linked)?;
        fs::write(dir.join("linked-vs.wgsl"), &pair.vertex_wgsl)?;
        fs::write(dir.join("pair.json"), serde_json::to_vec_pretty(&pair)?)?;
        cases.push(serde_json::json!({"profile":p,"vertex_identity":vi,"vertex_artifact":v,"fragment_identity":identity,"fragment_stage_key":identity.key()?,"fragment_artifact":artifact,"pair":pair,"cache_roundtrip":true}));
    }
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"CPU_only":true,"GPU":false,"actual_Mac":false,"qualification":"Exact accepted-host explicit NULL fixtures; runtime resource inputs, Bevy material integration and original framegraph remain renderer gates.","cases":cases}),
        )?,
    )?;
    println!("Four exact body/hair material pairs WGSL-valid/cache-replayed; no GPU/Mac claim.");
    Ok(())
}
