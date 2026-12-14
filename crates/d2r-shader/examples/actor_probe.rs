//! Exact original actor/hair CPU conversion probe. Partial support is reported.
use d2r_shader::{
    ConversionOptions,
    actor::{ActorShader, profile},
    compiler::{CompilerModule, extract_original},
};
use std::{collections::BTreeMap, fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<_> = std::env::args().collect();
    if a.len() != 4 && a.len() != 5 {
        return Err("Usage: actor_probe EXPLICIT_SOURCE_PATHS.json ABSOLUTE_REVIEWED_COMPILER_MODULE FRESH_OUTPUT [EXPLICIT_SOURCE_VIEWS.json]".into());
    }
    let views: BTreeMap<String, Vec<d2r_shader::typed_buffer::StorageView>> = if a.len() == 5 {
        serde_json::from_slice(&fs::read(&a[4])?)?
    } else {
        BTreeMap::new()
    };
    let paths: BTreeMap<String, PathBuf> = serde_json::from_slice(&fs::read(&a[1])?)?;
    let profiles: Vec<_> = ActorShader::ALL.into_iter().map(profile).collect();
    let originals = profiles
        .iter()
        .map(|p| {
            extract_original(p, |name| {
                let path = paths.get(name).ok_or_else(|| {
                    d2r_shader::ShaderError::Unsupported(format!(
                        "explicit source path absent:{name}"
                    ))
                })?;
                if !path.is_absolute() {
                    return Err(d2r_shader::ShaderError::Invalid(
                        "source path must be absolute".into(),
                    ));
                }
                Ok(fs::read(path)?)
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let out = PathBuf::from(&a[3]);
    if out.exists() {
        return Err("Output exists".into());
    }
    // SAFETY: caller explicitly approves this local source-built compiler module.
    let compiler = unsafe { CompilerModule::open(std::path::Path::new(&a[2])) }?;
    fs::create_dir_all(&out)?;
    let mut cases = Vec::new();
    let mut supported = 0;
    for (p, dxbc) in profiles.iter().zip(originals) {
        let dir = out.join(&p.identity);
        fs::create_dir(&dir)?;
        match compiler.translate(p,&dxbc){
            Err(error)=>cases.push(serde_json::json!({"profile":p,"translation_supported":false,"error":error.to_string()})),
            Ok((spirv,bindings,messages))=>{
                fs::write(dir.join("translated.spv"),&spirv)?;
                let options=ConversionOptions{r32_uint_bindings:vec![],draw_base_instance:None,triangle_list_only:true};
                let source_views=views.get(&p.identity).map(Vec::as_slice).unwrap_or(&[]);
                if !source_views.is_empty(){let(partial,report)=d2r_shader::typed_buffer::lower(&spirv,source_views)?;fs::write(dir.join("typed-buffer-lowered.spv"),partial)?;fs::write(dir.join("typed-buffer-report.json"),serde_json::to_vec_pretty(&report)?)?;}
                match d2r_shader::convert_spirv_with_buffer_views(&spirv,&options,source_views){
                    Ok((artifact,lowered))=>{fs::write(dir.join("lowered.spv"),lowered)?;fs::write(dir.join("shader.wgsl"),&artifact.wgsl)?;let mut identity=d2r_shader::cache::CacheIdentity::original_wgsl(p,&compiler.identity,&spirv,&options);identity.typed_buffer_views=source_views.to_vec();cases.push(serde_json::json!({"profile":p,"translation_supported":true,"WGSL_supported":true,"bindings":bindings,"messages":messages,"options":options,"cache_identity":identity,"artifact":artifact}));supported+=1;},
                    Err(error)=>cases.push(serde_json::json!({"profile":p,"translation_supported":true,"WGSL_supported":false,"translated_sha256":d2r_shader::sha256(&spirv),"bindings":bindings,"messages":messages,"error":error.to_string()}))
                }
            }
        }
    }
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"compiler":compiler.identity,"cases":cases,"supported_WGSL":supported,"cpu_only":true,"GPU":false,"actual_Mac":false,"partial_probe_not_complete_actor_render":true}),
        )?,
    )?;
    println!(
        "{supported}/7 original actor stages WGSL-valid; see precise unsupported receipts. No GPU/Mac claim."
    );
    Ok(())
}
