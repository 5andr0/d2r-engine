//! Exact accepted scalp-depth CPU pair, not a rendered material or complete actor.
use d2r_shader::{
    actor::{ActorShader, profile},
    cache::CacheIdentity,
};
use std::{fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<_> = std::env::args().collect();
    if a.len() != 3 {
        return Err("Usage: depth_pair_probe ORIGINAL_PROBE_DIRECTORY FRESH_OUTPUT".into());
    }
    let base = PathBuf::from(&a[1]);
    let out = PathBuf::from(&a[2]);
    if out.exists() {
        return Err("Output exists".into());
    }
    let old: serde_json::Value = serde_json::from_slice(&fs::read(base.join("receipt.json"))?)?;
    let compiler = serde_json::from_value(old["compiler"].clone())?;
    let options = d2r_shader::ConversionOptions {
        r32_uint_bindings: vec![],
        draw_base_instance: None,
        triangle_list_only: true,
    };
    let vp = profile(ActorShader::ActorDepthVertex4);
    let pp = profile(ActorShader::HairDepthVelocity0);
    let vbytes = fs::read(base.join(&vp.identity).join("translated.spv"))?;
    let pbytes = fs::read(base.join(&pp.identity).join("translated.spv"))?;
    let (v, vl) = d2r_shader::convert_spirv(&vbytes, &options)?;
    let (p, pl) = d2r_shader::convert_spirv(&pbytes, &options)?;
    let vi = CacheIdentity::original_wgsl(&vp, &compiler, &vbytes, &options);
    let pi = CacheIdentity::original_wgsl(&pp, &compiler, &pbytes, &options);
    let (pair, linked) =
        d2r_shader::link::link_original_pair(&v, &p, &vl, &pl, &vi, &pi, "triangle-list")?;
    if !pair.copied.is_empty() || pair.consumed_varyings != 2 || linked != vl {
        return Err("Expected no-change exact depth pair".into());
    }
    fs::create_dir_all(&out)?;
    fs::write(out.join("linked-vs.spv"), &linked)?;
    fs::write(out.join("linked-vs.wgsl"), &pair.vertex_wgsl)?;
    fs::write(out.join("fragment.wgsl"), &pair.fragment_wgsl)?;
    fs::write(out.join("pair.json"), serde_json::to_vec_pretty(&pair)?)?;
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"vertex_identity":vi,"fragment_identity":pi,"pair":pair,"CPU_only":true,"GPU":false,"actual_Mac":false,"linked_vertex_bytes_unchanged":true}),
        )?,
    )?;
    println!(
        "Exact scalp-depth pair {}:2 varyings,0 qualifier/arithmetic changes;CPU only",
        pair.key
    );
    Ok(())
}
