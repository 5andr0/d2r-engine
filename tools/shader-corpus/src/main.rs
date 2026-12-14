//! Standalone diagnostic, intentionally outside runtime profile admission.
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};

fn check(bytes: &[u8]) -> Value {
    let options = naga::front::spv::Options {
        adjust_coordinate_space: false,
        strict_capabilities: true,
        block_ctx_dump_prefix: None,
    };
    let module = match naga::front::spv::parse_u8_slice(bytes, &options) {
        Ok(m) => m,
        Err(e) => return json!({"status":"SPIRV_PARSE_UNSUPPORTED", "error":format!("{e:?}")}),
    };
    let info = match naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    {
        Ok(i) => i,
        Err(e) => return json!({"status":"NAGA_IR_UNSUPPORTED", "error":format!("{e:?}")}),
    };
    let wgsl = match naga::back::wgsl::write_string(
        &module,
        &info,
        naga::back::wgsl::WriterFlags::EXPLICIT_TYPES,
    ) {
        Ok(w) => w,
        Err(e) => return json!({"status":"WGSL_EMIT_UNSUPPORTED", "error":format!("{e:?}")}),
    };
    let reparsed = match naga::front::wgsl::parse_str(&wgsl) {
        Ok(m) => m,
        Err(e) => return json!({"status":"WGSL_REPARSE_FAILURE", "error":format!("{e:?}")}),
    };
    if let Err(e) = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&reparsed)
    {
        return json!({"status":"WGSL_REVALIDATION_FAILURE", "error":format!("{e:?}")});
    }
    json!({"status":"WGSL_CPU_VALID", "wgsl_sha256":d2r_shader::sha256(wgsl.as_bytes()),
           "wgsl_bytes":wgsl.len(), "entry_points":module.entry_points.len(),
           "globals":module.global_variables.len(), "validation":"all Naga flags/capabilities; no backend/device validation"})
}

fn run(request: &Value) -> Value {
    let hash = request["sha256"].as_str().unwrap_or("");
    if matches!(request["stage"].as_str(), Some("hs" | "ds" | "gs")) {
        return json!({"sha256":hash,"status":"STAGE_REQUIRES_FAMILY_LOWERING"});
    }
    let bytes = match std::fs::read(request["path"].as_str().unwrap_or("")) {
        Ok(b) => b,
        Err(e) => return json!({"sha256":hash,"status":"INPUT_IO_FAILURE","error":e.to_string()}),
    };
    let mut raw = check(&bytes);
    let integer = match d2r_shader::integer::legalize_integer_kinds(&bytes) {
        Ok((lowered, report)) => {
            let mut result = check(&lowered);
            result["rewrite_count"] = json!(report.rewrites.len());
            result["floating_instructions_changed"] = json!(report.floating_instructions_changed);
            result["lowered_sha256"] = json!(d2r_shader::sha256(&lowered));
            result
        }
        Err(e) => json!({"status":"INTEGER_LEGALIZATION_UNSUPPORTED", "error":e.to_string()}),
    };
    raw["sha256"] = json!(hash);
    raw["integer"] = integer;
    raw
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let stdin = io::stdin();
    let mut out = io::BufWriter::new(io::stdout().lock());
    for line in stdin.lock().lines() {
        let request: Value = serde_json::from_str(&line?)?;
        let result = std::panic::catch_unwind(|| run(&request))
            .unwrap_or_else(|_| json!({"sha256":request["sha256"],"status":"DIAGNOSTIC_PANIC"}));
        writeln!(out, "{}", serde_json::to_string(&result)?)?;
        out.flush()?;
    }
    Ok(())
}
