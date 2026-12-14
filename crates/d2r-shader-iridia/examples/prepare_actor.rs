//! Bounded retained Body104/Skin152 diagnostic. The product uses its own single
//! OriginalProfile catalogue and actual host permits, not this fixture driver.
use d2r_shader_iridia::{*,resource_contract::*,caller_projection::*,stage_link::{DrawContract,DRAW_REVISION}};
use iridia::{ResourceKind as R,BufferKind as B};
use serde_json::{Value,json};
use std::{fs,path::Path};
const VS:&str="62ab1cfbbd7ae1458782eb416bd82e55ffcf726ca783c6903b5d436620e9b49b";
fn repair(v:&mut Value){v["identity"]["payload_bytes_sha256"]=json!(sha256(v["payload"]["text"].as_str().unwrap().as_bytes()));v["identity"]["payload_sha256"]=json!(canonical_metadata_sha256(&v["payload"]).unwrap());for (field,key) in [("manifest","manifest_sha256"),("caller_contract","caller_contract_sha256"),("linked_interface","linked_interface_sha256"),("target_capabilities","target_capabilities_sha256")]{v["identity"][key]=json!(canonical_metadata_sha256(&v[field]).unwrap())}}
fn negative_artifacts(pair:&PreparedGraphics)->Result<Vec<(String,bool)>>{
 let original=serde_json::to_value(pair)?;let mut results=vec![];
 let unread=pair.fragment.resource_contract()?.resources.iter().position(|r|matches!(r.resource,ResourceContractKind::UnreadDeclaration{reason:UnreadReason::MatchedNull,..})).ok_or_else(||Error::Invalid("fixture unread entry".into()))?;
 for name in ["wrong-unread-reason","wrong-unread-digest","missing-projection-report","foreign-projection-profile","wrong-projection-original","projection-current-authority","unread-physical-binding","extra-unread-report-id","missing-unread-report-id"] {
  let mut v=original.clone();let p=&mut v["fragment"];
  match name {
   "wrong-unread-reason"=>{p["caller_contract"]["resources"]["resources"][unread]["resource"]["reason"]=json!("unobserved_source_branch");p["manifest"]["bindings"]["resources"][unread]["resource"]["reason"]=json!("unobserved_source_branch");},
   "wrong-unread-digest"=>{p["caller_contract"]["resources"]["resources"][unread]["resource"]["original_resource_sha256"]=json!("0".repeat(64));p["manifest"]["bindings"]["resources"][unread]["resource"]["original_resource_sha256"]=json!("0".repeat(64));},
   "missing-projection-report"=>p["manifest"]["caller_projection"]=Value::Null,
   "foreign-projection-profile"=>{p["manifest"]["caller_projection"]["evidence"]["profile"]=json!("another-profile");p["caller_contract"]["projection"]["profile"]=json!("another-profile");},
   "wrong-projection-original"=>{p["manifest"]["caller_projection"]["evidence"]["original_dxbc_sha256"]=json!("0".repeat(64));p["caller_contract"]["projection"]["original_dxbc_sha256"]=json!("0".repeat(64));},
   "projection-current-authority"=>p["manifest"]["caller_projection"]["grants_current_host_authority"]=json!(true),
   "unread-physical-binding"=>p["manifest"]["bindings"]["resources"][unread]["physical_binding_required"]=json!(true),
   "extra-unread-report-id"=>{let mut r=p["manifest"]["caller_projection"]["unread_resources"][0].clone();r["resource_id"]=json!(999999);p["manifest"]["caller_projection"]["unread_resources"].as_array_mut().unwrap().push(r);},
   "missing-unread-report-id"=>{p["manifest"]["caller_projection"]["unread_resources"].as_array_mut().unwrap().pop();},
   _=>unreachable!(),
  }
  repair(p);let bad:PreparedGraphics=serde_json::from_value(v)?;results.push((name.into(),bad.validate_artifact().is_err()));
 }
 Ok(results)
}
fn source(cases:&Value,hash:&str,stage:Stage)->Result<SourceShader>{
 let c=cases["cases"].as_array().ok_or_else(||Error::Invalid("cases".into()))?.iter().find(|c|c["sha256"]==hash).ok_or_else(||Error::Identity("source case absent".into()))?;
 let file=c["source"].as_str().ok_or_else(||Error::Invalid("source file".into()))?;
 let id=SourceIdentity{path:c["path"].as_str().ok_or_else(||Error::Invalid("source path".into()))?.into(),resource_sha256:c["resource_sha256"].as_str().ok_or_else(||Error::Invalid("resource hash".into()))?.into(),resource_bytes:fs::metadata(file)?.len(),offset:c["offset"].as_u64().ok_or_else(||Error::Invalid("source offset".into()))?,byte_count:c["bytes"].as_u64().ok_or_else(||Error::Invalid("source bytes".into()))?,dxbc_sha256:hash.into(),stage};
 extract_original(&id,|_|Ok(fs::read(file)?))
}
fn contract(source:&SourceShader,profile:&str,identity:&Value,extents:&Value)->Result<CallerContract>{
 let p=iridia_dxbc::lift(source.bytes()).map_err(|e|Error::Unsupported(e.to_string()))?;
 let row=extents["rows"].as_array().ok_or_else(||Error::Invalid("extent rows".into()))?.iter().find(|r|r["profile"]==profile&&r["original_dxbc_sha256"]==source.identity().dxbc_sha256).ok_or_else(||Error::Identity("exact actual-host CB row absent".into()))?;
 let group=if source.identity().stage==Stage::Vertex {0}else{1};let mut resources=vec![];
 for r in &p.interface.resources {
  let d=r.provenance.d3d.ok_or_else(||Error::Unsupported("unregistered resource".into()))?;
  let (class,base)=match d.class {iridia::D3dClass::ConstantBuffer=>(RegisterClass::ConstantBuffer,0),iridia::D3dClass::ShaderResource=>(RegisterClass::ShaderResource,32),iridia::D3dClass::Sampler=>(RegisterClass::Sampler,128),_=>return Err(Error::Unsupported("actor UAV".into()))};
  let view=||->Result<BufferView>{let v=identity["typed_buffer_views"].as_array().ok_or_else(||Error::Identity("actual typed views absent".into()))?.iter().find(|v|v["binding"].as_u64()==Some(u64::from(base+d.register))&&v["group"].as_u64()==Some(u64::from(group))).ok_or_else(||Error::Identity(format!("actual view absent t{}",d.register)))?;serde_json::from_value(json!({"source_first_element":v["source_first_element"],"source_num_elements":v["source_num_elements"],"source_stride_bytes":v["source_stride_bytes"],"source_resource_bytes":v["source_resource_bytes"]})).map_err(Error::from)};
  let resource=match &r.kind {
   R::ConstantBuffer{..}=>{let v=row["constant_buffers"].as_array().ok_or_else(||Error::Invalid("constant extents".into()))?.iter().find(|c|c["register"].as_u64()==Some(u64::from(d.register))).ok_or_else(||Error::Identity("exact CB extent absent".into()))?;ResourceContractKind::ConstantBuffer{bound_bytes:u32::try_from(v["actual_host_bound_bytes"].as_u64().ok_or_else(||Error::Invalid("bound extent".into()))?).map_err(|_|Error::Invalid("bound extent overflow".into()))?}},
   R::Sampler{comparison}=>ResourceContractKind::Sampler{comparison:*comparison},
   R::Texture{dim,arrayed,multisampled,sample}=>ResourceContractKind::Texture{dimension:serde_json::to_value(dim)?.as_str().unwrap().into(),arrayed:*arrayed,multisampled:*multisampled,sample:serde_json::to_value(sample)?.as_str().unwrap().into()},
   R::Buffer(B::Raw)=>ResourceContractKind::RawBuffer{view:view()?},
   R::Buffer(B::Structured{stride})=>ResourceContractKind::StructuredBuffer{stride_bytes:*stride,view:view()?},
   R::Buffer(B::Typed(v))=>{if v.scalar!=iridia::ScalarType::Float||v.width!=4{return Err(Error::Unsupported("actor typed format not retained float4".into()))}ResourceContractKind::TypedBuffer{format:"R32G32B32A32_FLOAT".into(),view:view()?}},
   _=>return Err(Error::Unsupported("unregistered actor resource".into())),
  };
  resources.push(ResourceContract{class,register:d.register,space:d.space,count:r.count,group,binding:base+d.register,resource});
 }
 Ok(CallerContract{revision:RESOURCE_REVISION.into(),resources})
}
fn main()->std::result::Result<(),Box<dyn std::error::Error>>{
 let a=std::env::args().skip(1).collect::<Vec<_>>();if a.len()!=5{return Err("prepare_actor <cases> <caller-evidence> <actual-CB-extents> <target> <fresh-out>".into())}
 let cases:Value=serde_json::from_slice(&fs::read(&a[0])?)?;let meta:Value=serde_json::from_slice(&fs::read(&a[1])?)?;let extents:Value=serde_json::from_slice(&fs::read(&a[2])?)?;let target:TargetContract=serde_json::from_slice(&fs::read(&a[3])?)?;
 let out=Path::new(&a[4]);if out.exists(){return Err("preserve prior output".into())}fs::create_dir_all(out)?;
 let vs=source(&cases,VS,Stage::Vertex)?;let mut rows=vec![];
 for (profile,pshash) in [("actor177-ActorBody104-v1","d63ba46f230de4f4e31f8e81a0325eec2f9b8a4e1c4239561db5ba9b95a57c4b"),("actor177-ActorSkin152-v1","e961dcf8b85b6536eb9375d3a71c77ee0b709c42f9ae541f7ff2cf6d8e4521d6")] {
  let identity=&meta["identities"].as_array().unwrap().iter().find(|r|r["profile"]==profile&&r["stage"]=="ps").ok_or("actor PS identity")?["identity"];
  let vertex_profile="actor177-ActorVertex4-v1";
  let vertex_identity=&meta["identities"].as_array().unwrap().iter().find(|r|r["stage"]=="vs"&&r["identity"]["original_dxbc_sha256"]==VS).ok_or("actor VS identity")?["identity"];
  let ps=source(&cases,pshash,Stage::Fragment)?;let vc=contract(&vs,vertex_profile,vertex_identity,&extents)?;let initial=contract(&ps,profile,identity,&extents)?;
  let mut fixtures=vec![serde_json::from_value::<NullImageFixture>(identity["null_srv_fixture"].clone())?];for f in identity["additional_null_srv_fixtures"].as_array().unwrap(){fixtures.push(serde_json::from_value(f.clone())?)}
  let cap=CallerCapability::seal(profile,fixtures,None)?;let pc=projected_caller_contract(&ps,&initial,&cap)?;
  let draw=DrawContract{revision:DRAW_REVISION.into(),topology:"triangle-list".into(),base_group:0,base_binding:127};
  let pair=prepare_graphics_pair(profile,&vs,&ps,&vc,&pc,&draw,&target,Some(&cap))?;
  pair.validate_for_profile(profile,vs.identity(),ps.identity())?;
  let replay=prepare_graphics_pair(profile,&vs,&ps,&vc,&pc,&draw,&target,Some(&cap))?;assert_eq!(pair,replay);
  let folder=out.join(profile);fs::create_dir(&folder)?;fs::write(folder.join("prepared-graphics.json"),serde_json::to_vec_pretty(&pair)?)?;fs::write(folder.join("vertex.wgsl"),pair.vertex.wgsl()?)?;fs::write(folder.join("fragment.wgsl"),pair.fragment.wgsl()?)?;
  fs::write(folder.join("original-caller-ps.json"),serde_json::to_vec_pretty(&initial)?)?;
  let mut bad=pair.clone();bad.profile.push('x');assert!(bad.validate_for_profile(profile,vs.identity(),ps.identity()).is_err());
  let mut bad_target=target.clone();bad_target.max_uniform_buffer_binding_size=16384;assert!(prepare_graphics_pair(profile,&vs,&ps,&vc,&pc,&draw,&bad_target,Some(&cap)).is_err());
  let mut controls=negative_artifacts(&pair)?;
  controls.push(("missing-sealed-projection".into(),prepare_graphics_pair(profile,&vs,&ps,&vc,&pc,&draw,&target,None).is_err()));
  let other=if profile.contains("Body"){ "actor177-ActorSkin152-v1" }else{ "actor177-ActorBody104-v1" };
  let other_id=&meta["identities"].as_array().unwrap().iter().find(|r|r["profile"]==other&&r["stage"]=="ps").unwrap()["identity"];
  let mut other_fixtures=vec![serde_json::from_value::<NullImageFixture>(other_id["null_srv_fixture"].clone())?];for f in other_id["additional_null_srv_fixtures"].as_array().unwrap(){other_fixtures.push(serde_json::from_value(f.clone())?)}
  let other_cap=CallerCapability::seal(other,other_fixtures,None)?;controls.push(("foreign-sealed-projection".into(),prepare_graphics_pair(profile,&vs,&ps,&vc,&pc,&draw,&target,Some(&other_cap)).is_err()));
  for name in ["wrong-unread-reason","wrong-unread-digest","still-read-texture","still-read-sampler"] {
   let mut bad=pc.clone();
   if name.starts_with("wrong-") {let r=bad.resources.iter_mut().find(|r|matches!(r.resource,ResourceContractKind::UnreadDeclaration{reason:UnreadReason::MatchedNull,..})).unwrap();if let ResourceContractKind::UnreadDeclaration{original_resource_sha256,reason}=&mut r.resource {if name=="wrong-unread-reason"{*reason=UnreadReason::UnobservedSourceBranch}else{*original_resource_sha256="0".repeat(64)}}}
   else {let index=bad.resources.iter().position(|r|if name=="still-read-texture"{matches!(r.resource,ResourceContractKind::Texture{..})}else{matches!(r.resource,ResourceContractKind::Sampler{..})}).unwrap();let id=pair.fragment.binding_layout()?.resources[index].source_resource_id;let sha=pair.fragment.manifest()["source_declarations"].as_array().unwrap().iter().find(|d|d["resource_id"].as_u64()==Some(u64::from(id))).unwrap()["sha256"].as_str().unwrap();bad.resources[index].resource=ResourceContractKind::UnreadDeclaration{original_resource_sha256:sha.into(),reason:UnreadReason::MatchedNull};}
   controls.push((name.into(),prepare_graphics_pair(profile,&vs,&ps,&vc,&bad,&draw,&target,Some(&cap)).is_err()));
  }
  assert!(controls.iter().all(|(_,passed)|*passed),"new source-unread negative failed: {controls:?}");fs::write(folder.join("new-unread-controls.json"),serde_json::to_vec_pretty(&controls)?)?;
  rows.push(json!({"profile":profile,"artifact_sha256":sha256(&fs::read(folder.join("prepared-graphics.json"))?),"vertex_source":vs.identity(),"fragment_source":ps.identity(),"vertex_wgsl_sha256":pair.vertex.wgsl_sha256()?,"fragment_wgsl_sha256":pair.fragment.wgsl_sha256()?,"caller_unread_count":pc.resources.iter().filter(|r|matches!(r.resource,ResourceContractKind::UnreadDeclaration{..})).count(),"deterministic_replay":true,"catalogue_mismatch_rejected":true,"actual_24576_palette_limit_rejected":true,"new_unread_negative_controls":controls,"gpu_verified":false}));
 }
 fs::write(out.join("RESULT.json"),serde_json::to_vec_pretty(&json!({"schema":"iridia50-actor-selected-cpu-v1","rows":rows,"native_compiler":false,"gpu":false,"actual_host_authority":false}))?)?;Ok(())
}
