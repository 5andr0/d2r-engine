//! One bounded child-process diagnostic for the corpus runner.
//! Input is one retained case object, not an admitted product caller contract.
use d2r_shader_iridia::{SourceIdentity,Stage,diagnostic_wgsl,extract_original,inspect_source};
use serde_json::{Value,json};
use std::{fs,path::Path,panic::{catch_unwind,AssertUnwindSafe}};
fn main()->Result<(),Box<dyn std::error::Error>> {
    let a=std::env::args().skip(1).collect::<Vec<_>>();
    if a.len()!=2 {return Err("usage: corpus_case <retained-case.json> <new-output-dir>".into())}
    let c:Value=serde_json::from_slice(&fs::read(&a[0])?)?;
    let text=|k:&str|c[k].as_str().map(str::to_owned).ok_or_else(||format!("missing {k}"));
    let n=|k:&str|c[k].as_u64().ok_or_else(||format!("missing {k}"));
    let stage=match text("stage")?.as_str(){"vs"=>Stage::Vertex,"ps"=>Stage::Fragment,"cs"=>Stage::Compute,"hs"=>Stage::Hull,"ds"=>Stage::Domain,_=>return Err("unknown stage".into())};
    let source_path=text("source")?;
    let id=SourceIdentity{path:text("path")?,resource_sha256:text("resource_sha256")?,resource_bytes:fs::metadata(&source_path)?.len(),offset:n("offset")?,byte_count:n("bytes")?,dxbc_sha256:text("sha256")?,stage};
    let source=extract_original(&id, |_|Ok(fs::read(source_path)?))?;
    let out=Path::new(&a[1]);if out.exists(){return Err("output exists; preserve results".into())}fs::create_dir_all(out)?;
    let started=std::time::Instant::now();
    let inventory=inspect_source(&source)?;
    fs::write(out.join("source-inventory.json"),serde_json::to_vec(&inventory)?)?;
    let result=match catch_unwind(AssertUnwindSafe(||diagnostic_wgsl(&source))) {
        Ok(Ok(w))=>json!({"status":"WGSL_CPU_VALID_DIAGNOSTIC_NOT_ADMITTED","wgsl_sha256":w.sha256,"wgsl_bytes":w.text.len(),"notes":w.inventory.notes,"sampling":w.sampling_report}),
        Ok(Err(e))=>json!({"status":"CONVERSION_REFUSED","error":e.to_string(),"notes":inventory.notes}),
        Err(_)=>json!({"status":"UPSTREAM_PANIC_CAUGHT","notes":inventory.notes}),
    };
    let row=json!({"schema":"iridia50-core-corpus-case-v1","source":id,"result":result,"elapsed_ms":started.elapsed().as_millis(),"adapter_revision":d2r_shader_iridia::ADAPTER_REVISION,"gpu":false,"native_compiler":false,"metadata_only":true});
    fs::write(out.join("result.json"),serde_json::to_vec(&row)?)?;
    println!("{}",row["result"]["status"]);Ok(())
}
