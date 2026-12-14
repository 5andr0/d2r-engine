//! Selected actual compute caller exports, without catalogue or device authority.
use d2r_shader_iridia::{*,resource_contract::*};
use serde_json::{Value,json};
use std::{fs,path::{Path,PathBuf},sync::Arc};
fn repair(v:&mut Value){v["identity"]["payload_bytes_sha256"]=json!(sha256(v["payload"]["text"].as_str().unwrap().as_bytes()));v["identity"]["payload_sha256"]=json!(canonical_metadata_sha256(&v["payload"]).unwrap());for (field,key) in [("manifest","manifest_sha256"),("caller_contract","caller_contract_sha256"),("linked_interface","linked_interface_sha256"),("target_capabilities","target_capabilities_sha256")]{v["identity"][key]=json!(canonical_metadata_sha256(&v[field]).unwrap())}}
fn artifact_controls(shader:&PreparedShader)->Result<Vec<(&'static str,bool)>>{
 let original=serde_json::to_value(shader)?;let mut rows=vec![];
 for name in ["rehashed-compute-memory-report","rehashed-compute-target-limit","rehashed-storage-access-report"]{
  let mut v=original.clone();match name {
   "rehashed-compute-memory-report"=>{let n=v["manifest"]["compute_contract"]["workgroup_memory_bytes"].as_u64().unwrap();v["manifest"]["compute_contract"]["workgroup_memory_bytes"]=json!(n+16);},
   "rehashed-compute-target-limit"=>{let n=v["manifest"]["compute_contract"]["invocations"].as_u64().unwrap();v["target_capabilities"]["compute"]["max_invocations_per_workgroup"]=json!(n-1);},
   "rehashed-storage-access-report"=>v["manifest"]["storage_buffer_transport"]=json!([{"forged":true}]),_=>unreachable!(),
  }repair(&mut v);let bad:PreparedShader=serde_json::from_value(v)?;rows.push((name,bad.validate_artifact().is_err()));
 }
 Ok(rows)
}
fn main()->std::result::Result<(),Box<dyn std::error::Error>>{
 let a=std::env::args().skip(1).collect::<Vec<_>>();if a.len()!=4{return Err("prepare_compute <cases.json> <export-manifest.json> <target.json> <fresh-output>".into())}
 let cases:Value=serde_json::from_slice(&fs::read(&a[0])?)?;let manifest:Value=serde_json::from_slice(&fs::read(&a[1])?)?;let target:TargetContract=serde_json::from_slice(&fs::read(&a[2])?)?;
 let out=Path::new(&a[3]);if out.exists(){return Err("preserve prior output".into())}fs::create_dir_all(out)?;let mut results=vec![];
 for row in manifest["rows"].as_array().ok_or("export rows")? {
  let profile=row["profile"].as_str().ok_or("profile")?;let hash=row["original_dxbc_sha256"].as_str().ok_or("program hash")?;
  let source_case=cases["cases"].as_array().ok_or("cases")?.iter().find(|c|c["sha256"]==hash).ok_or("source program case")?;
  if source_case["stage"]!="cs"{return Err("compute stage mismatch".into())}
  let path=source_case["source"].as_str().ok_or("original resource file")?;
  let id=SourceIdentity{path:source_case["path"].as_str().ok_or("path")?.into(),resource_sha256:source_case["resource_sha256"].as_str().ok_or("resource SHA")?.into(),resource_bytes:fs::metadata(path)?.len(),offset:source_case["offset"].as_u64().ok_or("offset")?,byte_count:source_case["bytes"].as_u64().ok_or("bytes")?,dxbc_sha256:hash.into(),stage:Stage::Compute};
  let source=extract_original(&id,|_|Ok(fs::read(path)?))?;
  let contract_path=PathBuf::from(row["caller_contract_path"].as_str().ok_or("caller contract path")?);let contract_path=if contract_path.is_absolute(){contract_path}else{Path::new(&a[1]).parent().ok_or("manifest parent")?.join(contract_path)};
  let bytes=fs::read(&contract_path)?;if row["caller_contract_sha256"]!=sha256(&bytes){return Err("explicit caller contract checksum".into())}let caller:CallerContract=serde_json::from_slice(&bytes)?;
  let shader=prepare_compute(profile,&source,&caller,&target)?;shader.validate_artifact()?;let replay=prepare_compute(profile,&source,&caller,&target)?;assert_eq!(shader,replay);
  let folder=out.join(profile);fs::create_dir(&folder)?;fs::write(folder.join("prepared-compute.json"),serde_json::to_vec_pretty(&shader)?)?;fs::write(folder.join("compute.wgsl"),shader.wgsl()?)?;
  let serialized:PreparedShader=serde_json::from_slice(&fs::read(folder.join("prepared-compute.json"))?)?;serialized.validate_artifact()?;
  let mut shared=SharedPreparedCache::new(4,32*1024*1024)?;let x=shared.intern(shader.clone())?;let y=shared.intern(shader.clone())?;assert!(Arc::ptr_eq(&x,&y));let cache=folder.join("cache");store_cache(&cache,&shader)?;assert_eq!(load_cache(&cache,shader.identity())?,shader);
  let mut controls=vec![];let mut bad=target.clone();bad.compute=None;controls.push(("missing-explicit-compute-limits",prepare_compute(profile,&source,&caller,&bad).is_err()));
  let inv=shader.manifest()["compute_contract"]["invocations"].as_u64().ok_or("actual invocation count")?;let mut bad=target.clone();bad.compute.as_mut().ok_or("compute target")?.max_invocations_per_workgroup=u32::try_from(inv-1)?;controls.push(("below-actual-invocation-limit",prepare_compute(profile,&source,&caller,&bad).is_err()));
  let mut bad=caller.clone();bad.resources.pop();controls.push(("missing-resource-contract",prepare_compute(profile,&source,&bad,&target).is_err()));
  if let Some(index)=caller.resources.iter().position(|r|matches!(r.resource,ResourceContractKind::StorageImage{..})){let mut bad=caller.clone();if let ResourceContractKind::StorageImage{format,..}=&mut bad.resources[index].resource{*format="UnsupportedActualUavView".into()}controls.push(("unknown-storage-image-format",prepare_compute(profile,&source,&bad,&target).is_err()));}
  if let Some(index)=caller.resources.iter().position(|r|matches!(r.resource,ResourceContractKind::StorageBuffer{..})){let mut bad=caller.clone();if let ResourceContractKind::StorageBuffer{stride_bytes,..}=&mut bad.resources[index].resource{*stride_bytes+=4}controls.push(("source-structured-stride-mismatch",prepare_compute(profile,&source,&bad,&target).is_err()));}
  controls.extend(artifact_controls(&shader)?);assert!(controls.iter().all(|(_,passed)|*passed),"compute control failed: {controls:?}");
  results.push(json!({"profile":profile,"source":id,"artifact_sha256":sha256(&fs::read(folder.join("prepared-compute.json"))?),"wgsl_sha256":shader.wgsl_sha256()?,"compute_contract":shader.manifest()["compute_contract"],"storage_buffer_transport":shader.manifest()["storage_buffer_transport"],"source_notes":shader.manifest()["original_notes"],"resolved_notes":shader.manifest()["bindings"]["resolved_notes"],"resolved_device_notes":shader.manifest()["resolved_device_notes"],"negative_controls":controls,"deterministic_replay":true,"arc_shared":true,"cache_replay":true,"gpu":false}));
 }
 fs::write(out.join("RESULT.json"),serde_json::to_vec_pretty(&json!({"schema":"iridia50-selected-compute-cpu-v1","rows":results,"host_or_device_authority":false,"gpu":false,"native_compiler":false}))?)?;Ok(())
}
