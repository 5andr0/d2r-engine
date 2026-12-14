//! CPU-only descriptor declaration proof on an exact retained translation.
use std::{fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<_> = std::env::args().collect();
    if a.len() != 5 {
        return Err("Usage: compute_format_probe ORIGINAL_TRANSLATED_SPV TRANSLATION_RECEIPT EXPLICIT_VIEW_JSON FRESH_OUTPUT".into());
    }
    let bytes = fs::read(&a[1])?;
    let r: serde_json::Value = serde_json::from_slice(&fs::read(&a[2])?)?;
    let compiler: d2r_shader::compiler::CompilerIdentity =
        serde_json::from_value(r["compiler"].clone())?;
    let view: d2r_shader::display_storage::LutStorageView =
        serde_json::from_slice(&fs::read(&a[3])?)?;
    let out = PathBuf::from(&a[4]);
    if out.exists() {
        return Err("Preserve existing output".into());
    }
    let (specialized, report) = d2r_shader::display_storage::lower(&bytes, &view, &compiler)?;
    fs::create_dir_all(&out)?;
    fs::write(out.join("specialized.spv"), &specialized)?;
    let options = d2r_shader::ConversionOptions {
        r32_uint_bindings: vec![],
        draw_base_instance: None,
        triangle_list_only: false,
    };
    let conversion = match d2r_shader::convert_spirv(&specialized, &options) {
        Ok((artifact, lowered)) => {
            fs::write(out.join("lowered.spv"), lowered)?;
            fs::write(out.join("shader.wgsl"), &artifact.wgsl)?;
            serde_json::json!({"ok":true,"artifact":artifact})
        }
        Err(e) => serde_json::json!({"ok":false,"error":e.to_string()}),
    };
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"CPU_only":true,"GPU":false,"actual_Mac":false,"format_report":report,"conversion":conversion}),
        )?,
    )?;
    println!("Exact compute format declaration processed; see Naga validation result. No GPU.");
    Ok(())
}
