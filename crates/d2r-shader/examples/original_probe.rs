//! CPU-only original-resource to source-built compiler to validated WGSL test.
use d2r_shader::{
    BufferBinding, ConversionOptions,
    compiler::{CompilerModule, Stage, extract_original, selected_ice_profile},
    convert_spirv,
    draw::DrawBaseInstanceBinding,
};
use std::{fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().collect();
    if args.len() != 4 {
        return Err("Usage: original_probe ORIGINAL_EXTRACTED_ROOT ABSOLUTE_REVIEWED_COMPILER_MODULE FRESH_OUTPUT".into());
    }
    let root = PathBuf::from(&args[1]);
    let module = PathBuf::from(&args[2]);
    let out = PathBuf::from(&args[3]);
    if out.exists() {
        return Err("Output exists".into());
    }
    let profiles = [
        selected_ice_profile(Stage::Vertex),
        selected_ice_profile(Stage::Fragment),
    ];
    let originals = profiles
        .iter()
        .map(|p| extract_original(p, |name| Ok(fs::read(root.join(name))?)))
        .collect::<Result<Vec<_>, _>>()?;
    // SAFETY: explicit caller-approved local source-built library; not a game DLL.
    let compiler = unsafe { CompilerModule::open(&module) }?;
    fs::create_dir_all(&out)?;
    let mut receipts = Vec::new();
    let mut pairs = Vec::new();
    for (profile, dxbc) in profiles.iter().zip(originals) {
        let (spirv, bindings, messages) = compiler.translate(profile, &dxbc)?;
        let opts = ConversionOptions {
            r32_uint_bindings: if profile.stage == Stage::Vertex {
                vec![BufferBinding {
                    group: 0,
                    binding: 36,
                    original_register: "vs:t4".into(),
                    format: "R32_UINT".into(),
                }]
            } else {
                vec![]
            },
            draw_base_instance: if profile.stage == Stage::Vertex {
                Some(DrawBaseInstanceBinding {
                    group: 0,
                    binding: 127,
                })
            } else {
                None
            },
            triangle_list_only: true,
        };
        let identity = d2r_shader::cache::CacheIdentity::original_wgsl(
            profile,
            &compiler.identity,
            &spirv,
            &opts,
        );
        let cache = out.join("local-cache");
        let (artifact, lowered) = convert_spirv(&spirv, &opts)?;
        d2r_shader::cache::store(&cache, &identity, &artifact, &lowered)?;
        let (cached, cached_lowered) =
            d2r_shader::cache::load(&cache, &identity)?.ok_or("new cache entry missing")?;
        if cached.wgsl != artifact.wgsl || cached_lowered != lowered {
            return Err("cache round trip differs".into());
        }
        let stage = profile.stage.name();
        pairs.push((artifact.clone(), lowered.clone(), identity.clone()));
        fs::write(out.join(format!("{stage}.dxbc")), dxbc)?;
        fs::write(out.join(format!("{stage}-translated.spv")), spirv)?;
        fs::write(out.join(format!("{stage}-lowered.spv")), lowered)?;
        fs::write(out.join(format!("{stage}.wgsl")), &artifact.wgsl)?;
        receipts.push(serde_json::json!({"profile":profile,"compiler":compiler.identity,"declarations":bindings,"messages":messages,"conversion_options":opts,"cache_identity":identity,"cache_key":identity.key()?,"cache_roundtrip_exact":true,"artifact":artifact}));
    }
    let (pair, linked) = d2r_shader::link::link_original_pair(
        &pairs[0].0,
        &pairs[1].0,
        &pairs[0].1,
        &pairs[1].1,
        &pairs[0].2,
        &pairs[1].2,
        "triangle-list",
    )?;
    fs::write(out.join("linked-vs.spv"), linked)?;
    fs::write(out.join("linked-vs.wgsl"), &pair.vertex_wgsl)?;
    fs::write(out.join("linked-ps.wgsl"), &pair.fragment_wgsl)?;
    fs::write(
        out.join("linked-pair.json"),
        serde_json::to_vec_pretty(&pair)?,
    )?;
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"stages":receipts,"cpu_only":true,"GPU_equivalence":false,"actual_M4":false}),
        )?,
    )?;
    println!("Both original DXBC stages converted and WGSL validated; no GPU or Mac claim");
    Ok(())
}
