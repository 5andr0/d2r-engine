//! One-case diagnostic. Product callers use the Rust API, not this process.
use d2r_shader_iridia::{SourceIdentity, Stage, diagnostic_wgsl, extract_original, inspect_source};
use serde_json::{Value, json};
use std::{fs, path::Path};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args=std::env::args().skip(1).collect::<Vec<_>>();
    if args.len()!=3 { return Err("usage: inspect <retained-cases.json> <exact-dxbc-sha256> <new-output-dir>".into()); }
    let cases:Value=serde_json::from_slice(&fs::read(&args[0])?)?;
    let c=cases["cases"].as_array().ok_or("cases array")?.iter()
        .find(|c|c["sha256"].as_str()==Some(args[1].as_str())).ok_or("original case hash")?;
    let stage=match c["stage"].as_str().ok_or("stage")? { "vs"=>Stage::Vertex,"ps"=>Stage::Fragment,"cs"=>Stage::Compute,"hs"=>Stage::Hull,"ds"=>Stage::Domain,_=>return Err("stage".into()) };
    let source_path=Path::new(c["source"].as_str().ok_or("source path")?);
    let id=SourceIdentity { path:c["path"].as_str().ok_or("path")?.into(),resource_sha256:c["resource_sha256"].as_str().ok_or("resource hash")?.into(),resource_bytes:fs::metadata(source_path)?.len(),offset:c["offset"].as_u64().ok_or("offset")?,byte_count:c["bytes"].as_u64().ok_or("bytes")?,dxbc_sha256:args[1].clone(),stage };
    let source=extract_original(&id, |_|Ok(fs::read(source_path)?))?;
    let out=Path::new(&args[2]); if out.exists() { return Err("output exists; preserve evidence".into()); }
    fs::create_dir_all(out)?;
    let inventory=inspect_source(&source)?;
    fs::write(out.join("source-inventory.json"),serde_json::to_vec_pretty(&inventory)?)?;
    match diagnostic_wgsl(&source) {
        Ok(w)=>{
            fs::write(out.join("diagnostic.wgsl"),w.text.as_bytes())?;
            fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"status":"DIAGNOSTIC_WGSL_CPU_VALID_NOT_RENDER_ADMITTED","sha256":w.sha256,"source":id,"sampling":w.sampling_report,"gpu":false,"native_compiler":false}))?)?;
            println!("DIAGNOSTIC_WGSL_CPU_VALID_NOT_RENDER_ADMITTED {}",w.sha256);
        }
        Err(e)=>{
            fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"status":"DIAGNOSTIC_REFUSED","error":e.to_string(),"source":id,"gpu":false,"native_compiler":false}))?)?;
            return Err(e.into());
        }
    }
    Ok(())
}
