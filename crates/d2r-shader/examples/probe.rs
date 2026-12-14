use d2r_shader::{
    BufferBinding, ConversionOptions, convert_spirv, draw::DrawBaseInstanceBinding, sha256,
};
use std::{fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().collect();
    if args.len() != 3 {
        return Err("Usage: probe ORIGINAL_SPIRV FRESH_OUTPUT_DIR".into());
    }
    let input = fs::read(&args[1])?;
    let out = PathBuf::from(&args[2]);
    if out.exists() {
        return Err("Output already exists".into());
    }
    let binding = BufferBinding {
        group: 0,
        binding: 36,
        original_register: "vs:t4".into(),
        format: "R32_UINT".into(),
    };
    fs::create_dir_all(&out)?;
    let (partial, report) = d2r_shader::lower::lower_r32_uint_x_only(&input, &[binding.clone()])?;
    fs::write(out.join("typed-buffer-lowered.spv"), &partial)?;
    fs::write(
        out.join("typed-buffer-report.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    let opts = ConversionOptions {
        r32_uint_bindings: vec![binding],
        draw_base_instance: Some(DrawBaseInstanceBinding {
            group: 0,
            binding: 127,
        }),
        triangle_list_only: true,
    };
    let (partial, draw) =
        d2r_shader::draw::lower_base_instance(&partial, opts.draw_base_instance.as_ref())?;
    fs::write(out.join("draw-lowered.spv"), &partial)?;
    fs::write(
        out.join("draw-report.json"),
        serde_json::to_vec_pretty(&draw)?,
    )?;
    let (partial, int_report) = d2r_shader::integer::legalize_integer_kinds(&partial)?;
    fs::write(out.join("integer-legalized.spv"), &partial)?;
    fs::write(
        out.join("integer-report.json"),
        serde_json::to_vec_pretty(&int_report)?,
    )?;
    let (partial, point_report) =
        d2r_shader::topology::lower_point_size(&partial, opts.triangle_list_only)?;
    fs::write(out.join("point-size-lowered.spv"), &partial)?;
    fs::write(
        out.join("point-size-report.json"),
        serde_json::to_vec_pretty(&point_report)?,
    )?;
    let (artifact, lowered) = match convert_spirv(&input, &opts) {
        Ok(v) => v,
        Err(e) => {
            fs::write(
                out.join("failure.json"),
                serde_json::to_vec_pretty(
                    &serde_json::json!({"input_sha256":sha256(&input),"error":e.to_string(),"success":false}),
                )?,
            )?;
            eprintln!("input_sha256={} error={e}", sha256(&input));
            return Err(e.into());
        }
    };
    fs::write(out.join("lowered.spv"), lowered)?;
    fs::write(out.join("shader.wgsl"), &artifact.wgsl)?;
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(&artifact)?,
    )?;
    println!("CPU WGSL verified; GPU equivalence unproved");
    Ok(())
}
