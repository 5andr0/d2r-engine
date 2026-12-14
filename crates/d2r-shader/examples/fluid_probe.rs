//! CPU original resource/whole-program translation; no device or wave substitute.
use d2r_shader::{
    compiler::{CompilerModule, extract_compute_original},
    fluid::{self, FluidStage},
};
use std::{fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().collect();
    if args.len() != 4 {
        return Err("Usage: fluid_probe EXTRACTED_ROOT APPROVED_COMPILER FRESH_OUTPUT".into());
    }
    let root = PathBuf::from(&args[1]);
    let out = PathBuf::from(&args[3]);
    if out.exists() {
        return Err("preserve existing output".into());
    }
    let compiler = unsafe { CompilerModule::open(std::path::Path::new(&args[2])) }?;
    fs::create_dir_all(&out)?;
    let mut stages = Vec::new();
    for s in FluidStage::ALL {
        let p = fluid::profile(s);
        let dxbc = extract_compute_original(&p, |path| Ok(fs::read(root.join(path))?))?;
        let (spv, bindings, messages) = compiler.translate_compute(&p, &dxbc)?;
        let dir = out.join(&p.identity);
        fs::create_dir(&dir)?;
        fs::write(dir.join("original.dxbc"), &dxbc)?;
        fs::write(dir.join("translated.spv"), &spv)?;
        let domain = fluid::FluidDomain::retained_component(s);
        let converted = match d2r_shader::fluid_storage::lower(&spv, s, &domain) {
            Ok((specialized, report)) => {
                fs::write(dir.join("storage-specialized.spv"), &specialized)?;
                fs::write(
                    dir.join("storage-report.json"),
                    serde_json::to_vec_pretty(&report)?,
                )?;
                match d2r_shader::fluid_registers::lower(&specialized, s) {
                    Ok((neutral, register_report)) => {
                        fs::write(dir.join("register-specialized.spv"), &neutral)?;
                        fs::write(
                            dir.join("register-report.json"),
                            serde_json::to_vec_pretty(&register_report)?,
                        )?;
                        match fluid::convert(&spv, &p, &domain) {
                            Ok((a, b)) => {
                                let id = d2r_shader::cache::CacheIdentity::original_fluid_wgsl(
                                    &p,
                                    &compiler.identity,
                                    &spv,
                                    &domain,
                                )?;
                                d2r_shader::cache::store(&out.join("cache"), &id, &a, &b)?;
                                let cached = d2r_shader::cache::load(&out.join("cache"), &id)?
                                    .ok_or("fluid cache missing")?;
                                if cached.1 != b || cached.0.wgsl != a.wgsl {
                                    return Err("fluid cache mismatch".into());
                                }
                                fs::write(dir.join("lowered.spv"), &b)?;
                                fs::write(dir.join("shader.wgsl"), &a.wgsl)?;
                                serde_json::json!({"CPU_conversion_supported":true,"runtime_admitted":false,"wgsl_validated":true,"cache_roundtrip":true,"identity":id,"review_status":"candidate-awaiting-independent-review; no numerical GPU or Metal proof","artifact":a,"storage_report":report,"register_report":register_report})
                            }
                            Err(e) => {
                                serde_json::json!({"CPU_conversion_supported":false,"wgsl_validated":false,"error":e.to_string(),"storage_report":report,"register_report":register_report})
                            }
                        }
                    }
                    Err(e) => {
                        serde_json::json!({"supported":false,"wgsl_validated":false,"error":e.to_string(),"storage_report":report})
                    }
                }
            }
            Err(e) => serde_json::json!({"supported":false,"error":e.to_string()}),
        };
        stages.push(serde_json::json!({"stage":s,"profile":p,"translatedSHA256":d2r_shader::sha256(&spv),"bindings":bindings,"messages":messages,"images":d2r_shader::display::inspect_images(&spv)?,"structured_views":fluid::structured_views(s),"dispatch_domain":domain,"conversion":converted}));
    }
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"CPU_only":true,"GPU":false,"actual_Mac":false,"compiler":compiler.identity,"stages":stages}),
        )?,
    )?;
    println!(
        "Original3fluid programs translated/inspected; see explicit supported statuses. No device."
    );
    Ok(())
}
