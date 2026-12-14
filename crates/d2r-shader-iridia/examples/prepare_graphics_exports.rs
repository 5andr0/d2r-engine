//! Bounded retained-fixture driver. Production retains its single catalogue.
use d2r_shader_iridia::{*,resource_contract::*,caller_projection::*,stage_link::{DrawContract,DRAW_REVISION}};
use serde_json::{Value,json};
use std::{fs,path::Path};
fn repair(v:&mut Value){v["identity"]["payload_bytes_sha256"]=json!(sha256(v["payload"]["text"].as_str().unwrap().as_bytes()));v["identity"]["payload_sha256"]=json!(canonical_metadata_sha256(&v["payload"]).unwrap());for (field,key) in [("manifest","manifest_sha256"),("caller_contract","caller_contract_sha256"),("linked_interface","linked_interface_sha256"),("target_capabilities","target_capabilities_sha256")]{v["identity"][key]=json!(canonical_metadata_sha256(&v[field]).unwrap())}}
fn typed_null_controls(pair:&PreparedGraphics)->Result<Vec<(&'static str,bool)>>{
 let original=serde_json::to_value(pair)?;let mut out=vec![];
 for name in ["missing-typed-null-report","wrong-typed-null-id","wrong-typed-note-rule","changed-ir-claim","lost-source-load-operation","missing-dead-guard-proof","changed-query-claim"]{
  let mut v=original.clone();let f=&mut v["fragment"];match name{
   "missing-typed-null-report"=>f["manifest"]["typed_null_note"]=Value::Null,
   "wrong-typed-null-id"=>f["manifest"]["typed_null_note"]["matched_null_typed_resource_ids"]=json!([999999]),
   "wrong-typed-note-rule"=>f["manifest"]["typed_null_note"]["resolved_notes"][0]["rule"]=json!("unknown-rule"),
   "changed-ir-claim"=>f["manifest"]["typed_null_note"]["shader_values_or_ir_changed"]=json!(true),
   "lost-source-load-operation"=>{let a=f["manifest"]["caller_projection"]["operations"].as_array_mut().unwrap();let index=a.iter().position(|o|o["source_register"]==8).unwrap();a.remove(index);},
   "missing-dead-guard-proof"=>f["manifest"]["caller_projection"]["dead_guard_emits"]=json!([]),
   "changed-query-claim"=>f["manifest"]["caller_projection"]["dead_guard_emits"][0]["query_expressions_unchanged"]=json!(false),
   _=>unreachable!(),
  }repair(f);let bad:PreparedGraphics=serde_json::from_value(v)?;out.push((name,bad.validate_artifact().is_err()));
 }
 Ok(out)
}
fn load_source(cases:&Value,hash:&str,stage:Stage)->Result<SourceShader>{
 let c=cases["cases"].as_array().ok_or_else(||Error::Invalid("cases".into()))?.iter().find(|c|c["sha256"]==hash).ok_or_else(||Error::Identity("original case absent".into()))?;let file=c["source"].as_str().ok_or_else(||Error::Invalid("resource file".into()))?;
 let id=SourceIdentity{path:c["path"].as_str().ok_or_else(||Error::Invalid("path".into()))?.into(),resource_sha256:c["resource_sha256"].as_str().ok_or_else(||Error::Invalid("resource hash".into()))?.into(),resource_bytes:fs::metadata(file)?.len(),offset:c["offset"].as_u64().ok_or_else(||Error::Invalid("offset".into()))?,byte_count:c["bytes"].as_u64().ok_or_else(||Error::Invalid("slice size".into()))?,dxbc_sha256:hash.into(),stage};extract_original(&id,|_|Ok(fs::read(file)?))
}
fn caller(row:&Value)->Result<CallerContract>{let b=fs::read(row["caller_contract_path"].as_str().ok_or_else(||Error::Invalid("caller path".into()))?)?;if row["caller_contract_sha256"]!=sha256(&b){return Err(Error::Identity("exported contract digest".into()))}Ok(serde_json::from_slice(&b)?)}
fn cap(meta:&Value,profile:&str,t4:&[u8])->std::result::Result<Option<CallerCapability>,Box<dyn std::error::Error>>{
 let row=meta["identities"].as_array().ok_or("identity rows")?.iter().find(|r|r["profile"]==profile&&r["stage"]=="ps").ok_or("exact retained caller profile")?;let id=&row["identity"];let mut fixtures=vec![];
 for k in ["standard_rock_unit_input","standard_rock_inputs","water_inputs","water_mixed_inputs","water_waves26_inputs"]{if let Some(a)=id[k]["null_images"].as_array().or_else(||id[k]["images"].as_array()){fixtures.extend(a.iter().cloned())}}
 if fixtures.is_empty(){if id["null_srv_fixture"].is_object(){fixtures.push(id["null_srv_fixture"].clone())}if let Some(a)=id["additional_null_srv_fixtures"].as_array(){fixtures.extend(a.iter().cloned())}}
 if fixtures.is_empty(){return Ok(None)}let fixtures=fixtures.into_iter().map(serde_json::from_value::<NullImageFixture>).collect::<std::result::Result<Vec<_>,_>>()?;
 Ok(Some(if profile=="original-water0-waves26-isolated-v1"{CallerCapability::seal_waves(fixtures,serde_json::from_value(id["water_waves26_inputs"]["buffers"].clone())?)?}else{CallerCapability::seal(profile,fixtures,(profile=="standard-rock0-sourcebank45-strict-owned-unit-v1").then_some(UnitConsumedBytes{t4}))?}))
}
fn main()->std::result::Result<(),Box<dyn std::error::Error>>{
 let a=std::env::args().skip(1).collect::<Vec<_>>();if a.len()!=6{return Err("prepare_graphics_exports <cases> <caller-evidence> <export-manifest> <target> <actual-unit-t4.bin> <fresh-out>".into())}
 let cases:Value=serde_json::from_slice(&fs::read(&a[0])?)?;let meta:Value=serde_json::from_slice(&fs::read(&a[1])?)?;let exports:Value=serde_json::from_slice(&fs::read(&a[2])?)?;let target:TargetContract=serde_json::from_slice(&fs::read(&a[3])?)?;let t4=fs::read(&a[4])?;
 let out=Path::new(&a[5]);if out.exists(){return Err("preserve output".into())}fs::create_dir_all(out)?;let rows=exports["rows"].as_array().ok_or("exports")?;let mut results=vec![];
 for p in rows.iter().filter(|r|r["stage"]=="ps"||r["stage"]=="Fragment"){
  let profile=p["profile"].as_str().ok_or("profile")?;let vertex_profile=if rows.iter().any(|r|r["profile"]==profile&&(r["stage"]=="vs"||r["stage"]=="Vertex")){profile}else if profile=="actor177-HairDepthVelocity0-v1"{"actor177-ActorDepthVertex4-v1"}else if profile.starts_with("actor177-"){"actor177-ActorVertex4-v1"}else if profile.starts_with("accepted177-display-"){"accepted177-display-fullscreen0-v1"}else{return Err("missing explicit retained pair relation".into())};
  let v=rows.iter().find(|r|r["profile"]==vertex_profile&&(r["stage"]=="vs"||r["stage"]=="Vertex")).ok_or("vertex export")?;
  let vs=load_source(&cases,v["original_dxbc_sha256"].as_str().ok_or("VS hash")?,Stage::Vertex)?;let ps=load_source(&cases,p["original_dxbc_sha256"].as_str().ok_or("PS hash")?,Stage::Fragment)?;
  let vc=caller(v)?;let initial=caller(p)?;let cap=cap(&meta,profile,&t4)?;let draw=DrawContract{revision:DRAW_REVISION.into(),topology:"triangle-list".into(),base_group:0,base_binding:127};
  let result=(||->Result<PreparedGraphics>{let pc=if let Some(c)=&cap{projected_caller_contract(&ps,&initial,c)?}else{initial.clone()};let pair=prepare_graphics_pair(profile,&vs,&ps,&vc,&pc,&draw,&target,cap.as_ref())?;pair.validate_for_profile(profile,vs.identity(),ps.identity())?;Ok(pair)})();
  let folder=out.join(profile);fs::create_dir(&folder)?;
  match result {Ok(pair)=>{fs::write(folder.join("prepared-graphics.json"),serde_json::to_vec_pretty(&pair)?)?;fs::write(folder.join("vertex.wgsl"),pair.vertex.wgsl()?)?;fs::write(folder.join("fragment.wgsl"),pair.fragment.wgsl()?)?;let controls=if profile=="original-water0-waves26-isolated-v1"{typed_null_controls(&pair)?}else{vec![]};assert!(controls.iter().all(|(_,passed)|*passed),"typed NULL metadata control failed: {controls:?}");results.push(json!({"profile":profile,"status":"LINKED_CALLER_CPU_VALID_NOT_HOST_GPU_ADMITTED","vertex_source":vs.identity(),"fragment_source":ps.identity(),"artifact_sha256":sha256(&fs::read(folder.join("prepared-graphics.json"))?),"vertex_wgsl_sha256":pair.vertex.wgsl_sha256()?,"fragment_wgsl_sha256":pair.fragment.wgsl_sha256()?,"typed_null_negative_controls":controls}));},Err(e)=>results.push(json!({"profile":profile,"status":"EXPLICIT_REFUSAL","error":e.to_string(),"vertex_source":vs.identity(),"fragment_source":ps.identity()}))}
 }
 let failures=results.iter().filter(|r|r["status"]=="EXPLICIT_REFUSAL").count();fs::write(out.join("RESULT.json"),serde_json::to_vec_pretty(&json!({"schema":"iridia50-exported-graphics-cpu-v1","rows":results,"failures":failures,"gpu":false,"current_host_authority":false}))?)?;if failures>0{return Err(format!("{failures} explicit caller preparation refusals; evidence preserved").into())}Ok(())
}
