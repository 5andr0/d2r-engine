//! Explicit offline CPU producer; no loader/device/GPU or guessed domain samples.
use d2r_shader::{ConversionOptions, compiler, terrain};
use std::{fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() != 4 {
        return Err("terrain_probe SOURCE_ROOT APPROVED_COMPILER_ABSOLUTE FRESH_OUTPUT".into());
    }
    let root = PathBuf::from(&args[1]);
    let module = PathBuf::from(&args[2]);
    let out = PathBuf::from(&args[3]);
    if out.exists() {
        return Err("output must be fresh".into());
    }
    fs::create_dir_all(&out)?;
    let sources = terrain::TerrainSources::load(|p| Ok(fs::read(root.join(p))?))?;
    fs::write(
        out.join("typed-source.json"),
        serde_json::to_vec_pretty(&terrain::inspect(&sources)?)?,
    )?;
    let (program, bytes) = terrain::compose(&sources)?;
    fs::write(out.join("composed-vertex.spv"), &bytes)?;
    fs::write(out.join("composed-vertex.wgsl"), &program.wgsl)?;
    fs::write(
        out.join("composed-program.json"),
        serde_json::to_vec_pretty(&program)?,
    )?;
    terrain::store_composed_vertex(&out.join("component-cache"), &sources, &program, &bytes)?;
    let (_cached, cached_bytes) =
        terrain::load_composed_vertex(&out.join("component-cache"), &sources)?
            .ok_or("component cache missing")?;
    if cached_bytes != bytes {
        return Err("component cache bytes differ".into());
    }
    // Actual original pixel program remains complete; record its next real gap.
    let compiler = unsafe { compiler::CompilerModule::open(&module)? };
    let (raw, bindings, messages) = terrain::translate_fragment(&sources, &compiler)?;
    fs::write(out.join("original-pixel-translated.spv"), &raw)?;
    fs::write(
        out.join("original-pixel-descriptors.json"),
        serde_json::to_vec_pretty(&bindings)?,
    )?;
    fs::write(out.join("compiler-messages.txt"), messages)?;
    let options = ConversionOptions {
        r32_uint_bindings: vec![],
        draw_base_instance: None,
        triangle_list_only: true,
    };
    let pixel = match d2r_shader::convert_spirv(&raw, &options) {
        Ok((p, b)) => {
            fs::write(out.join("pixel-lowered.spv"), b)?;
            fs::write(out.join("pixel.wgsl"), p.wgsl)?;
            serde_json::json!({"normal_conversion":"WGSL_VALIDATED","resource_admission":"UNSUPPORTED until exact input contracts/link review"})
        }
        Err(e) => serde_json::json!({"normal_conversion":"UNSUPPORTED","exact_gap":e.to_string()}),
    };
    let native_inputs = match (
        std::env::var_os("D2R_TERRAIN_PACKET"),
        std::env::var_os("D2R_TERRAIN_HOST"),
    ) {
        (None, None) => {
            serde_json::json!({"status":"UNSUPPORTED: explicit owned native08 packet/host witness not supplied"})
        }
        (Some(packet), Some(host)) => {
            let inputs = d2r_shader::terrain_pixel::NativeTerrainInputs::seal(
                std::sync::Arc::from(fs::read(packet)?),
                std::sync::Arc::from(fs::read(host)?),
                &sources,
            )?;
            let (b, report) = d2r_shader::terrain_pixel::lower_required_nulls(&raw, &inputs)?;
            fs::write(out.join("pixel-required-nulls.spv"), &b)?;
            fs::write(
                out.join("pixel-required-nulls-report.json"),
                serde_json::to_vec_pretty(&report)?,
            )?;
            match d2r_shader::convert_spirv(&b, &options) {
                Ok((a, b)) => {
                    fs::write(out.join("pixel-after-required-nulls.spv"), &b)?;
                    fs::write(out.join("pixel-after-required-nulls.wgsl"), &a.wgsl)?;
                    fs::write(
                        out.join("pixel-after-required-nulls-layout.json"),
                        serde_json::to_vec_pretty(&a.layout)?,
                    )?;
                    let varyings = d2r_shader::reflection::validate_vertex_fragment_pair(
                        &program.layout,
                        &a.layout,
                    )?;
                    serde_json::json!({"status":"WGSL_VALIDATED_COMPONENT_ONLY","matching_varyings":varyings,"other_resource_admission":false})
                }
                Err(e) => {
                    serde_json::json!({"status":"UNSUPPORTED","exact_next_gap":e.to_string()})
                }
            }
        }
        _ => return Err("both explicit native08 packet and host source required".into()),
    };
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"profile":terrain::PROFILE,"revision":terrain::REVISION,"compiler":compiler.identity,"composed_vertex_cpu_status":"WGSL_VALIDATED","original_pixel":pixel,"native08_required_operations":native_inputs,"full_pair_admitted":false,"native_domain_bits_or_cycle_proved":false,"native_numerical_parity":false,"GPU":false}),
        )?,
    )?;
    println!(
        "Complete original VS/HS/DS function composed/CPU validated; original PS inspected; native domain/raster/current resource admission remains separate."
    );
    Ok(())
}
