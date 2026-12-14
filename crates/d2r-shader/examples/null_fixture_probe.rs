//! CPU-only explicit accepted-null fixture. Inputs are retained original translations.
use d2r_shader::{
    actor::{ActorShader, profile},
    cache::CacheIdentity,
    null_srv::NullSrvFixture,
};
use std::{collections::BTreeMap, fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<_> = std::env::args().collect();
    if a.len() != 5 {
        return Err("Usage: null_fixture_probe ORIGINAL_PROBE_DIRECTORY EXPLICIT_VIEWS.json EXPLICIT_NULL_FIXTURES.json FRESH_OUTPUT".into());
    }
    let base = PathBuf::from(&a[1]);
    let old: serde_json::Value = serde_json::from_slice(&fs::read(base.join("receipt.json"))?)?;
    let views: BTreeMap<String, Vec<d2r_shader::typed_buffer::StorageView>> =
        serde_json::from_slice(&fs::read(&a[2])?)?;
    let fixtures: BTreeMap<String, NullSrvFixture> = serde_json::from_slice(&fs::read(&a[3])?)?;
    let output = PathBuf::from(&a[4]);
    if output.exists() {
        return Err("Output exists".into());
    }
    fs::create_dir_all(&output)?;
    let mut results = Vec::new();
    for shader in [
        ActorShader::HairOpaque6,
        ActorShader::HairWeighted7,
        ActorShader::ActorSkin152,
        ActorShader::ActorBody104,
    ] {
        let p = profile(shader);
        let bytes = fs::read(base.join(&p.identity).join("translated.spv"))?;
        let fixture = fixtures
            .get(&p.identity)
            .ok_or("Explicit null contract absent")?;
        let source_views = views
            .get(&p.identity)
            .ok_or("Explicit source views absent")?;
        let options = d2r_shader::ConversionOptions {
            r32_uint_bindings: vec![],
            draw_base_instance: None,
            triangle_list_only: true,
        };
        let (artifact, lowered) = d2r_shader::convert_actor_with_null_fixture(
            &bytes,
            &p,
            &options,
            source_views,
            fixture,
        )?;
        let mut identity = CacheIdentity::original_wgsl(
            &p,
            &serde_json::from_value(old["compiler"].clone())?,
            &bytes,
            &options,
        );
        identity.typed_buffer_views = source_views.clone();
        identity.null_srv_fixture = Some(fixture.clone());
        let directory = output.join(&p.identity);
        fs::create_dir(&directory)?;
        fs::write(directory.join("lowered.spv"), &lowered)?;
        fs::write(directory.join("shader.wgsl"), &artifact.wgsl)?;
        d2r_shader::cache::store(&output.join("cache"), &identity, &artifact, &lowered)?;
        let replay =
            d2r_shader::cache::load(&output.join("cache"), &identity)?.ok_or("Cache missing")?;
        if replay.1 != lowered || replay.0.wgsl != artifact.wgsl {
            return Err("Cache replay mismatch".into());
        }
        results.push(serde_json::json!({"profile":p,"cache_identity":identity,"stage_key":identity.key()?,"artifact":artifact,"cache_roundtrip":true}));
    }
    fs::write(
        output.join("receipt.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"cpu_only":true,"GPU":false,"actual_Mac":false,"qualification":"Four explicit accepted-host null fixtures; not real game shadow maps or actor pass rendering.","cases":results}),
        )?,
    )?;
    println!(
        "4 explicit null-fixture material stages validated and cache-replayed. No GPU/Mac proof."
    );
    Ok(())
}
