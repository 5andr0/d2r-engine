//! Exact selected component preparation and cache replay, with no GPU device.
use d2r_shader_iridia::{*,resource_contract::CallerContract,stage_link::{DrawContract,DRAW_REVISION}};
use serde_json::{Value,json};
use std::{fs,path::Path,sync::Arc};
fn repair_shader(v:&mut Value) {
    v["identity"]["payload_bytes_sha256"]=json!(sha256(v["payload"]["text"].as_str().unwrap().as_bytes()));v["identity"]["payload_sha256"]=json!(canonical_metadata_sha256(&v["payload"]).unwrap());
    v["identity"]["manifest_sha256"]=json!(canonical_metadata_sha256(&v["manifest"]).unwrap());
    v["identity"]["caller_contract_sha256"]=json!(canonical_metadata_sha256(&v["caller_contract"]).unwrap());
    v["identity"]["linked_interface_sha256"]=json!(canonical_metadata_sha256(&v["linked_interface"]).unwrap());
    v["identity"]["target_capabilities_sha256"]=json!(canonical_metadata_sha256(&v["target_capabilities"]).unwrap());
}
fn semantic_mutations(pair:&PreparedPair,out:&Path)->std::result::Result<Vec<(&'static str,bool)>,Box<dyn std::error::Error>> {
    let original=serde_json::to_value(pair)?;let mut controls=Vec::new();
    for name in ["manifest-binding","valid-wgsl-wrong-binding","manifest-stage","manifest-entry","target-backend","link-interpolation","cb-extent","paired-targets","missing-link-semantic","false-host-authority"] {
        let mut v=original.clone();
        match name {
            "manifest-binding"=>v["vertex"]["manifest"]["bindings"]["resources"][0]["binding"]=json!(999),
            "valid-wgsl-wrong-binding"=>{let w=v["vertex"]["payload"]["text"].as_str().unwrap().replace("@binding(10)","@binding(999)");assert_ne!(w,v["vertex"]["payload"]["text"].as_str().unwrap());validate_stock_wgsl(&w)?;v["vertex"]["payload"]["text"]=json!(w);},
            "manifest-stage"=>v["vertex"]["manifest"]["stage"]=json!("fragment"),
            "manifest-entry"=>v["vertex"]["manifest"]["entry_point"]=json!("not_the_actual_entry"),
            "target-backend"=>v["vertex"]["target_capabilities"]["backend"]=json!("unknown-backend"),
            "link-interpolation"=>v["linkage"]["consumed"][0]["interpolation"]=json!("wrong interpolation"),
            "cb-extent"=>{
                v["vertex"]["caller_contract"]["resources"]["resources"][0]["resource"]["bound_bytes"]=json!(288);
                v["vertex"]["manifest"]["bindings"]["resources"][0]["resource"]["bound_bytes"]=json!(288);
            },
            "paired-targets"=>v["fragment"]["target_capabilities"]["backend"]=json!("metal"),
            "missing-link-semantic"=>{v["linkage"]["consumed"].as_array_mut().unwrap().remove(0);},
            "false-host-authority"=>v["vertex"]["manifest"]["bindings"]["host_resource_presence_proved"]=json!(true),
            _=>unreachable!(),
        }
        v["vertex"]["linked_interface"]=v["linkage"].clone();v["fragment"]["linked_interface"]=v["linkage"].clone();
        repair_shader(&mut v["vertex"]);repair_shader(&mut v["fragment"]);
        let bad:PreparedPair=serde_json::from_value(v.clone())?;let result=bad.validate_artifact();
        fs::write(out.join(format!("rehashed-{name}.json")),serde_json::to_vec(&json!({"checksums_repaired":true,"result":result.as_ref().err().map(ToString::to_string),"artifact":v}))?)?;
        controls.push((name,result.is_err()));
    }
    // A fully rehashed but semantically wrong envelope must also fail the known
    // expected identity on disk, without being replaced by a new publication.
    let cache=out.join("rehashed-cache");let path=store_cache(&cache,&pair.vertex)?;
    let mut envelope:Value=serde_json::from_slice(&fs::read(&path)?)?;
    envelope["payload"]["manifest"]["bindings"]["resources"][0]["binding"]=json!(999);
    repair_shader(&mut envelope["payload"]);
    envelope["payload_sha256"]=json!(canonical_metadata_sha256(&envelope["payload"])?);
    fs::write(&path,serde_json::to_vec(&envelope)?)?;
    controls.push(("rehashed-disk-envelope",load_cache(&cache,pair.vertex.identity()).is_err()));
    Ok(controls)
}
fn source(cases:&Value,hash:&str,stage:Stage)->Result<SourceShader> {
    let c=cases["cases"].as_array().ok_or_else(||Error::Invalid("cases".into()))?.iter().find(|c|c["sha256"].as_str()==Some(hash)).ok_or_else(||Error::Identity("case absent".into()))?;
    let text=|k:&str|c[k].as_str().map(str::to_owned).ok_or_else(||Error::Invalid(k.into()));
    let n=|k:&str|c[k].as_u64().ok_or_else(||Error::Invalid(k.into()));
    let file=text("source")?;
    let id=SourceIdentity{path:text("path")?,resource_sha256:text("resource_sha256")?,resource_bytes:fs::metadata(&file)?.len(),offset:n("offset")?,byte_count:n("bytes")?,dxbc_sha256:hash.into(),stage};
    extract_original(&id, |_|Ok(fs::read(file)?))
}
fn main()->std::result::Result<(),Box<dyn std::error::Error>> {
    let a=std::env::args().skip(1).collect::<Vec<_>>();
    if a.len()!=5{return Err("usage: prepare_ice <cases.json> <caller-vs.json> <caller-ps.json> <target.json> <new-output-dir>".into())}
    let cases:Value=serde_json::from_slice(&fs::read(&a[0])?)?;
    let vs=source(&cases,"2babfc57080b5033e58490aef43f90eb1952207599a55b2353b864f07b237cc0",Stage::Vertex)?;
    let ps=source(&cases,"cb1a5b1b09ec5059f94b74173781dfff6b1092ccae8a872c09026c40696037bd",Stage::Fragment)?;
    let vc:CallerContract=serde_json::from_slice(&fs::read(&a[1])?)?;let pc:CallerContract=serde_json::from_slice(&fs::read(&a[2])?)?;let target:TargetContract=serde_json::from_slice(&fs::read(&a[3])?)?;
    let draw=DrawContract{revision:DRAW_REVISION.into(),topology:"triangle-list".into(),base_group:0,base_binding:127};
    let out=Path::new(&a[4]);if out.exists(){return Err("output exists; preserve previous evidence".into())}fs::create_dir_all(out)?;
    let started=std::time::Instant::now();
    let pair=prepare_ice_pair(&vs,&ps,&vc,&pc,&draw,&target)?;
    fs::write(out.join("prepared-pair.json"),serde_json::to_vec_pretty(&pair)?)?;
    fs::write(out.join("vertex.wgsl"),pair.vertex.wgsl()?)?;fs::write(out.join("fragment.wgsl"),pair.fragment.wgsl()?)?;
    let decoded:PreparedPair=serde_json::from_slice(&fs::read(out.join("prepared-pair.json"))?)?;decoded.validate_artifact()?;
    let cache=out.join("cache");let mut shared=SharedPreparedCache::new(16,32*1024*1024)?;
    for shader in [&pair.vertex,&pair.fragment] { store_cache(&cache,shader)?;assert_eq!(&load_cache(&cache,shader.identity())?,shader);let x=shared.intern(shader.clone())?;let y=shared.intern(shader.clone())?;assert!(Arc::ptr_eq(&x,&y)); }
    let mut controls=Vec::new();
    let mut bad=vc.clone();bad.resources.pop();controls.push(("missing-contract-resource",prepare_ice_pair(&vs,&ps,&bad,&pc,&draw,&target).is_err()));
    let mut bad=vc.clone();bad.revision="unknown".into();controls.push(("unknown-contract-revision",prepare_ice_pair(&vs,&ps,&bad,&pc,&draw,&target).is_err()));
    let mut bad=draw.clone();bad.base_binding=126;controls.push(("wrong-base-instance-binding",prepare_ice_pair(&vs,&ps,&vc,&pc,&bad,&target).is_err()));
    let mut bad=target.clone();bad.max_uniform_buffer_binding_size=16;controls.push(("target-cb-too-small",prepare_ice_pair(&vs,&ps,&vc,&pc,&draw,&bad).is_err()));
    let mut bad=pair.clone();bad.profile="unknown".into();controls.push(("unknown-profile",bad.validate_artifact().is_err()));
    let mut bad=pair.clone();bad.linkage.padding_allowed=true;controls.push(("padding-linkage-corruption",bad.validate_artifact().is_err()));
    if !controls.iter().all(|(_,ok)|*ok){return Err("negative control failed".into())}
    let semantic_controls=semantic_mutations(&pair,out)?;
    if !semantic_controls.iter().all(|(_,ok)|*ok){return Err("repaired-checksum semantic control failed".into())}
    let replay=prepare_ice_pair(&vs,&ps,&vc,&pc,&draw,&target)?;assert_eq!(pair,replay);
    let receipt=json!({"status":"SELECTED_ICE_PAIR_PREPARED_CPU_NO_GPU","native_compiler_loaded":false,"gpu_created":false,"stock_naga_validated":true,"deterministic_prepare_replay":true,"immutable_cache_replay":true,"shared_arc_identity":true,"vertex_wgsl_sha256":pair.vertex.wgsl_sha256()?,"fragment_wgsl_sha256":pair.fragment.wgsl_sha256()?,"pair_sha256":sha256(&fs::read(out.join("prepared-pair.json"))?),"vertex_key":pair.vertex.identity().key()?,"fragment_key":pair.fragment.identity().key()?,"negative_controls":controls,"rehashed_semantic_negative_controls":semantic_controls,"seconds":started.elapsed().as_secs_f64(),"limits":"Source caller/view semantics prepared. Actual resources/device, raw output equivalence, Metal and full skill not established."});
    fs::write(out.join("RESULT.json"),serde_json::to_vec_pretty(&receipt)?)?;println!("{receipt}");Ok(())
}
