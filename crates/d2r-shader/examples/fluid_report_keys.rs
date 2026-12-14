//! CPU fingerprints of authored deterministic lowering metadata (no game output).
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::path::PathBuf::from(std::env::args().nth(1).ok_or("probe directory")?);
    let candidate_out = std::env::args().nth(2).map(std::path::PathBuf::from);
    if let Some(p) = &candidate_out {
        if p.exists() {
            return Err("preserve existing diagnostic".into());
        }
        std::fs::create_dir_all(p)?;
    }
    for s in d2r_shader::fluid::FluidStage::ALL {
        let dir = root.join(d2r_shader::fluid::profile(s).identity);
        let a: d2r_shader::fluid_storage::FluidStorageReport =
            serde_json::from_slice(&std::fs::read(dir.join("storage-report.json"))?)?;
        let b: d2r_shader::fluid_registers::FluidRegisterReport =
            serde_json::from_slice(&std::fs::read(dir.join("register-report.json"))?)?;
        println!(
            "{:?} {}",
            s,
            d2r_shader::sha256(&serde_json::to_vec(&(a, b))?)
        );
        if let Some(out) = &candidate_out {
            let bytes = std::fs::read(dir.join("register-specialized.spv"))?;
            let options = d2r_shader::ConversionOptions {
                r32_uint_bindings: vec![],
                draw_base_instance: None,
                triangle_list_only: false,
            };
            let (artifact, lowered) = d2r_shader::convert_spirv(&bytes, &options)?;
            let p = out.join(d2r_shader::fluid::profile(s).identity);
            std::fs::create_dir(&p)?;
            std::fs::write(p.join("candidate-lowered.spv"), &lowered)?;
            std::fs::write(p.join("candidate.wgsl"), &artifact.wgsl)?;
            println!("DIAGNOSTIC {:?} {}", s, d2r_shader::sha256(&lowered));
        }
    }
    Ok(())
}
