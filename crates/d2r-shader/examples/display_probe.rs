//! CPU source-display translation/inspection only. No device or resource creation.
use d2r_shader::{
    compiler::{CompilerModule, extract_compute_original, extract_original},
    display::{self, DisplayGraphics},
};
use std::{fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<_> = std::env::args().collect();
    if a.len() != 6 {
        return Err("Usage: display_probe FULLSCREEN_SOURCE_ROOT POSTPROCESS_SOURCE_ROOT LUT_SOURCE_ROOT ABSOLUTE_APPROVED_COMPILER FRESH_OUTPUT".into());
    }
    let out = PathBuf::from(&a[5]);
    if out.exists() {
        return Err("Preserve existing output".into());
    }
    // SAFETY: caller explicitly approves this source-built native module.
    let module = unsafe { CompilerModule::open(std::path::Path::new(&a[4])) }?;
    fs::create_dir_all(&out)?;
    let mut cases = Vec::new();
    for s in DisplayGraphics::ALL {
        let p = display::profile(s);
        display::validate_profile(&p)?;
        let root = PathBuf::from(if s == DisplayGraphics::Fullscreen0 {
            &a[1]
        } else {
            &a[2]
        });
        let dxbc = extract_original(&p, |name| Ok(fs::read(root.join(name))?))?;
        let (spv, bindings, messages) = module.translate(&p, &dxbc)?;
        let dir = out.join(&p.identity);
        fs::create_dir(&dir)?;
        fs::write(dir.join("translated.spv"), &spv)?;
        let options = d2r_shader::ConversionOptions {
            r32_uint_bindings: vec![],
            draw_base_instance: None,
            triangle_list_only: true,
        };
        let converted = match display::convert_graphics(&spv, &p, &options) {
            Ok((artifact, lowered)) => {
                fs::write(dir.join("lowered.spv"), lowered)?;
                fs::write(dir.join("shader.wgsl"), &artifact.wgsl)?;
                serde_json::json!({"ok":true,"artifact":artifact})
            }
            Err(e) => serde_json::json!({"ok":false,"error":e.to_string()}),
        };
        cases.push(serde_json::json!({"profile":p,"source_uri":format!("d2rvs://{}/{}.dxbc",p.identity,p.stage.name()),"bindings":bindings,"messages":messages,"translated_sha256":d2r_shader::sha256(&spv),"conversion":converted}));
    }
    let p = display::compute_profile();
    let root = PathBuf::from(&a[3]);
    let dxbc = extract_compute_original(&p, |name| Ok(fs::read(root.join(name))?))?;
    let (spv, bindings, messages) = module.translate_compute(&p, &dxbc)?;
    let dir = out.join(&p.identity);
    fs::create_dir(&dir)?;
    fs::write(dir.join("translated.spv"), &spv)?;
    let image_declarations = display::inspect_images(&spv)?;
    let options = d2r_shader::ConversionOptions {
        r32_uint_bindings: vec![],
        draw_base_instance: None,
        triangle_list_only: false,
    };
    let converted = match d2r_shader::convert_spirv(&spv, &options) {
        Ok((artifact, lowered)) => {
            fs::write(dir.join("lowered.spv"), lowered)?;
            fs::write(dir.join("shader.wgsl"), &artifact.wgsl)?;
            serde_json::json!({"ok":true,"artifact":artifact})
        }
        Err(e) => serde_json::json!({"ok":false,"error":e.to_string()}),
    };
    let receipt = serde_json::json!({"CPU_only":true,"GPU":false,"actual_Mac":false,"compiler":module.identity,"graphics":cases,"compute":{"profile":p,"source_uri":format!("d2rvs://{}/cs.dxbc",p.identity),"bindings":bindings,"messages":messages,"translated_sha256":d2r_shader::sha256(&spv),"original_translated_images":image_declarations,"conversion":converted,"qualification":"Actual SPIR-V format inspection BEFORE any format specialization; native accepted UAV is Rgba16Float3D. No graphics device or fabricated pixels."}});
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(&receipt)?,
    )?;
    println!(
        "Six original stages translated; compute image declarations preserved; see actual conversion results."
    );
    Ok(())
}
