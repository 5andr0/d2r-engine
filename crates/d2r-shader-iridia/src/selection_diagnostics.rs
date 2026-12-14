//! Private CPU-only actual-source diagnosis. Does not bypass the admission API.
use crate::*;
use crate as d2r_shader_iridia;
use std::path::PathBuf;
use iridia_naga as ir;
fn bad(e:impl ToString)->Error{Error::Invalid(e.to_string())}
fn need(ok:bool,s:&str)->Result<()>{if ok{Ok(())}else{Err(bad(s))}}
fn save(p:impl AsRef<std::path::Path>,s:impl AsRef<[u8]>){std::fs::write(p,s).unwrap()}

fn flow(b:&ir::Block,depth:usize,rows:&mut Vec<String>){
 for (n,s) in b.iter().enumerate(){
  match s {
   ir::Statement::Block(x)=>flow(x,depth+1,rows),
   ir::Statement::If{condition,accept,reject}=>{rows.push(format!("depth={depth} statement={n} IF {condition:?} accept={} reject={}",accept.len(),reject.len()));flow(accept,depth+1,rows);flow(reject,depth+1,rows)},
   ir::Statement::Loop{body,continuing,break_if}=>{rows.push(format!("depth={depth} statement={n} LOOP body={} continuing={} break_if={break_if:?}",body.len(),continuing.len()));flow(body,depth+1,rows);flow(continuing,depth+1,rows)},
   ir::Statement::Switch{selector,cases}=>{rows.push(format!("depth={depth} statement={n} SWITCH {selector:?} cases={}",cases.len()));for c in cases{flow(&c.body,depth+1,rows)}},
   _=>{}
  }
 }
}

fn first_if(b:&mut naga::Block)->Option<(&mut naga::Block,&mut naga::Block)>{
 for s in b.iter_mut(){match s{naga::Statement::If{accept,reject,..}=>return Some((accept,reject)),naga::Statement::Block(b)=>{if let Some(x)=first_if(b){return Some(x)}},_=>{}}}None
}
fn check_selection_refusals(source:&ir::Module,m:&naga::Module,e:&ir::correspondence::EmissionReport,r:&naga::correspondence::ImportReport,w:&[u32],options:&naga::front::spv::Options,out:&std::path::Path,part:u64)->Vec<String>{
 let check=|m:&naga::Module,r:&naga::correspondence::ImportReport|crate::selection_proof::join(source,m,e,r).unwrap_err();
 let h=r.flow.iter().find_map(|e|match e{naga::correspondence::ImportedFlow::Selection{condition,..}=>match condition.owner{naga::correspondence::Owner::Function(h)=>Some(h),_=>None},_=>None}).unwrap();
 let mut labels=vec![];
 let mut swapped=m.clone();let(a,b)=first_if(&mut swapped.functions[h].body).unwrap();std::mem::swap(a,b);labels.push(format!("swapped_arms:{}",check(&swapped,r)));
 let mut reordered=m.clone();let(a,_)=first_if(&mut reordered.functions[h].body).unwrap();
 let indices=a.iter().enumerate().filter_map(|(i,s)|matches!(s,naga::Statement::Store{..}).then_some(i)).take(2).collect::<Vec<_>>();assert_eq!(indices.len(),2);
 let mut statements=a.iter().cloned().collect::<Vec<_>>();statements.swap(indices[0],indices[1]);*a=naga::Block::from_vec(statements);labels.push(format!("reordered_branch_stores:{}",check(&reordered,r)));
 let mut changed=r.clone();for x in &mut changed.flow{if let naga::correspondence::ImportedFlow::Selection{condition_id,..}=x{*condition_id^=1;break}}labels.push(format!("condition_id:{}",check(m,&changed)));
 let mut changed=r.clone();for x in &mut changed.flow{if let naga::correspondence::ImportedFlow::Store{direct,..}=x{*direct=false}}labels.push(format!("adapted_store:{}",check(m,&changed)));
 let mut changed=r.clone();let mut found=false;for x in &mut changed.flow{if let naga::correspondence::ImportedFlow::BinaryCall{argument_ids,..}=x{argument_ids.swap(0,1);found=true;break}}assert!(found);labels.push(format!("wrapped_argument_order:{}",check(m,&changed)));
 let mut looped=source.clone();looped.entry_points[0].function.body.push(ir::Statement::Loop{body:ir::Block::new(),continuing:ir::Block::new(),break_if:None},ir::Span::UNDEFINED);labels.push(format!("loop:{}",crate::selection_proof::preflight(&looped).unwrap_err()));
 let mut switched=source.clone();let selector=switched.entry_points[0].function.expressions.append(ir::Expression::Literal(ir::Literal::U32(0)),ir::Span::UNDEFINED);switched.entry_points[0].function.body.push(ir::Statement::Switch{selector,cases:vec![]},ir::Span::UNDEFINED);labels.push(format!("switch:{}",crate::selection_proof::preflight(&switched).unwrap_err()));
 let mut early=source.clone();let mut accept=ir::Block::new();accept.push(ir::Statement::Return{value:None},ir::Span::UNDEFINED);let condition=early.entry_points[0].function.expressions.append(ir::Expression::Literal(ir::Literal::Bool(true)),ir::Span::UNDEFINED);early.entry_points[0].function.body.push(ir::Statement::If{condition,accept,reject:ir::Block::new()},ir::Span::UNDEFINED);labels.push(format!("early_exit:{}",crate::selection_proof::preflight(&early).unwrap_err()));
 // A valid, unused OpPhi injected at the real source selection's merge. This
 // is a negative corpus mutation only; no altered shader enters preparation.
 let mut instructions=vec![];let mut at=5;while at<w.len(){let n=(w[at]>>16)as usize;instructions.push((at,w[at]&65535,&w[at+1..at+n]));at+=n;}
 let ty=instructions.iter().find(|(_,op,a)|*op==21&&a[1..]==[32,0]).unwrap().2[0];
 let zero=instructions.iter().find(|(_,op,a)|*op==43&&*a==[ty,a[1],0]).unwrap().2[1];
 let merge=instructions.iter().find(|(_,op,_)|*op==247).unwrap().2[0];
 let mut block=0;let mut predecessors=vec![];let mut insertion=0;
 for(at,op,a)in &instructions{if *op==248{block=a[0];if block==merge{insertion=at+2;}}if *op==249&&a[0]==merge{predecessors.push(block)}}
 assert_eq!(predecessors.len(),2);assert!(insertion>0);let mut phi=w.to_vec();let id=phi[3];phi[3]+=1;
 phi.splice(insertion..insertion,[(7<<16)|245,ty,id,zero,predecessors[0],zero,predecessors[1]]);
 let(pm,pr)=naga::front::spv::Frontend::new(phi.iter().copied(),options).parse_with_report().unwrap();
 naga::valid::Validator::new(naga::valid::ValidationFlags::all(),naga::valid::Capabilities::all()).validate(&pm).unwrap();assert!(!pr.flow_adapted_functions.is_empty());
 labels.push(format!("actual_spirv_phi:{}",check(&pm,&pr)));save(out.join(format!("part{part}-negative-phi.spv")),phi.iter().flat_map(|w|w.to_le_bytes()).collect::<Vec<_>>());
 labels
}

#[test]#[ignore="private original shader corpus, CPU only"]
fn selection_proof_for_five_original_draws(){
 let out=PathBuf::from(std::env::var_os("FLOW_OUTPUT").unwrap());
 let pins:serde_json::Value=serde_json::from_slice(&std::fs::read(std::env::var_os("FLOW_INPUT").unwrap()).unwrap()).unwrap();
 let mut rows=vec![];
 for row in pins["draws"].as_array().unwrap().iter().skip(1){
  let part=row["part"].as_u64().unwrap();let mut sources=vec![];let mut programs=vec![];
  for stage in ["vertex","fragment"]{
   let id:SourceIdentity=serde_json::from_value(row[stage].clone()).unwrap();
   let s=extract_original(&id,|p|Ok(std::fs::read(std::path::PathBuf::from(std::env::var_os("D2R_IRIDIA_EXTRACTED").expect("D2R_IRIDIA_EXTRACTED names the local extracted original data root")).join(p))?)).unwrap();
   let p=iridia_dxbc::lift(s.bytes()).unwrap();sources.push(s);programs.push(p);
   if stage=="vertex" {let bytes=sources.last().unwrap().bytes();save(out.join(format!("part{part}-source.private.txt")),format!("{}\n{:#?}",dxbc_reader::disassemble(bytes).unwrap(),dxbc_reader::decode(&dxbc_reader::code(bytes).unwrap()).unwrap()));}
  }
  let vc=particle_caller_contract(&sources[0]).unwrap();let pc=particle_caller_contract(&sources[1]).unwrap();
  for(k,c)in [&vc,&pc].into_iter().enumerate(){let sizes=resource_contract::prepare_contract(&programs[k],c).unwrap();programs[k]=iridia_dxbc::lift_with(sources[k].bytes(),&sizes).unwrap();}
  let draw=stage_link::DrawContract{revision:stage_link::DRAW_REVISION.into(),topology:"triangle-list".into(),base_group:0,base_binding:127};
  let result=precision_carrier::prepare_pair(&programs[0],&programs[1],&vc,&pc,&draw);
  let target=TargetContract{revision:"d2r-iridia50-target-v1".into(),backend:"dx12".into(),max_bind_groups:3,max_bindings_per_bind_group:128,max_uniform_buffer_binding_size:1536,max_storage_buffer_binding_size:134217728,compute:None};
  let graphics=prepare_controlled_graphics(&format!("original-corrected100-particle566-v1/part{part}"),&sources[0],&sources[1],&vc,&pc,&draw,&target,None);
  let graphics_outcome=graphics.as_ref().map(|p|serde_json::json!({"vertex_key":p.vertex.identity().key().unwrap(),"fragment_key":p.fragment.identity().key().unwrap(),"requires_host_profile_admission":p.requires_host_profile_admission})).map_err(|e|e.to_string());
  if let (Ok((v,p)),Ok(g))=(&result,&graphics){assert_eq!(v.payload_sha256(),g.vertex.payload().bytes_sha256());assert_eq!(p.payload_sha256(),g.fragment.payload().bytes_sha256());}
  if let Ok((v,p))=&result{for(stage,c)in [("vertex",v),("fragment",p)]{
   save(out.join(format!("part{part}-{stage}.spv")),c.words().iter().flat_map(|w|w.to_le_bytes()).collect::<Vec<_>>());
   let module=c.imported_module();let info=naga::valid::Validator::new(naga::valid::ValidationFlags::all(),naga::valid::Capabilities::all()).validate(module).unwrap();
   let mut text=String::new();let options=naga::back::hlsl::Options{shader_model:naga::back::hlsl::ShaderModel::V6_0,experimental_arithmetic_control_out_results:true,..Default::default()};let pipeline=naga::back::hlsl::PipelineOptions::default();
   let reflection=naga::back::hlsl::Writer::new(&mut text,&options,&pipeline).write(module,&info,None).unwrap();save(out.join(format!("part{part}-{stage}.hlsl")),text);save(out.join(format!("part{part}-{stage}-entry.private.txt")),reflection.entry_point_names[0].as_ref().unwrap());
  }}
  let outcome=result.as_ref().map(|(v,p)|serde_json::json!({"vs":v.payload_sha256(),"ps":p.payload_sha256(),"vs_joined":v.joined().len(),"ps_joined":p.joined().len()})).map_err(Clone::clone);
  let mut p=programs.remove(0);
  crate::sample_lod::repair_exact_lod(&mut p).unwrap();
  resource_contract::apply_resources(&mut p,&vc).unwrap();stage_link::apply_draw_contract(&mut p,&draw).unwrap();
  let pipeline=iridia::emit::Pipeline{bindings:resource_contract::pipeline_bindings(&p),feeds:Some(&programs[0].interface),..Default::default()};
  let mut prepared=iridia::emit::prepare_module(&p,&pipeline).unwrap();
  let(m,r,_)=prepared.precision.compact(&prepared.module,ir::compact::KeepUnused::Yes).unwrap();prepared.module=m;prepared.precision=r;
  let mut flows=vec![];for(h,f)in prepared.module.functions.iter(){flows.push(format!("function {h:?}"));flow(&f.body,0,&mut flows)}for e in &prepared.module.entry_points{flows.push(format!("entry {}",e.name));flow(&e.function.body,0,&mut flows)}
  save(out.join(format!("part{part}-prepared.private.txt")),format!("{:#?}\n{:#?}",prepared.module,prepared.precision));
  let info=ir::valid::Validator::new(ir::valid::ValidationFlags::all(),ir::valid::Capabilities::all()).validate(&prepared.module).unwrap();
  // Diagnostic writer/parser execution only; the real prepare_pair result above
  // retains every production guard. These words grant no carrier admission.
  let(w,e)=ir::back::spv::write_vec_with_report(&prepared.module,&info,&precision_carrier::internal_spirv_options(),None).unwrap();
  assert_eq!(w,ir::back::spv::write_vec(&prepared.module,&info,&precision_carrier::internal_spirv_options(),None).unwrap(),"reports must not alter emitted words");
  let options=naga::front::spv::Options{adjust_coordinate_space:false,strict_capabilities:true,block_ctx_dump_prefix:None};
  let parsed=naga::front::spv::Frontend::new(w.iter().copied(),&options).parse_with_report();
  let imported=match parsed{
   Ok((m,r))=>{
    let plain=naga::front::spv::Frontend::new(w.iter().copied(),&options).parse().unwrap();assert_eq!(format!("{m:?}"),format!("{plain:?}"),"reports must not alter imported IR");
    let proof=crate::selection_proof::join(&prepared.module,&m,&e,&r).unwrap();
    let refusals=check_selection_refusals(&prepared.module,&m,&e,&r,&w,&options,&out,part);
    save(out.join(format!("part{part}-imported.private.txt")),format!("{m:#?}\n{r:#?}"));
    let validation=naga::valid::Validator::new(naga::valid::ValidationFlags::all(),naga::valid::Capabilities::all()).validate(&m).map(|_|()).map_err(|e|format!("{e:?}"));
    serde_json::json!({"validation":validation,"selection_proof":proof.evidence(),"negative_cases":refusals,"arithmetic":r.arithmetic.len(),"unsupported":r.arithmetic.iter().filter(|r|matches!(r,naga::correspondence::ImportedArithmetic::Unsupported{..})).count()})
   },Err(e)=>serde_json::json!({"parse_error":e.to_string()})};
  let mut op=vec![];let mut at=5;while at<w.len(){let n=(w[at]>>16)as usize;assert!(n>0);if matches!(w[at]&0xffff,245|246|247|249|250|251){op.push(serde_json::json!({"word":at,"opcode":w[at]&0xffff,"operands":&w[at+1..at+n]}));}at+=n;}
  let code=dxbc_reader::code(sources[0].bytes()).unwrap();let decoded=dxbc_reader::decode(&code).unwrap();let source_flow=decoded.instructions.iter().filter(|i|matches!(i.name(),"if"|"else"|"endif"|"loop"|"endloop"|"switch"|"endswitch")).map(|i|serde_json::json!({"word":i.word,"name":i.name(),"opcode":i.opcode,"control":i.control,"words":&code[i.word..i.word+((code[i.word]>>24)&127)as usize],"operands":format!("{:?}",i.operands)})).collect::<Vec<_>>();
  rows.push(serde_json::json!({"part":part,"vertex":sources[0].identity(),"fragment":sources[1].identity(),"outcome":outcome,"controlled_graphics":graphics_outcome,"source_flow":source_flow,"flow":flows,"spirv_flow":op,"diagnostic_import":imported,"emitted_arithmetic":e.arithmetic.len(),"precision_records":prepared.precision.records().len(),"exact_proofs":prepared.precision.exact_proofs().len()}));
  assert!(result.is_ok(),"part{part}: {outcome:?}");assert!(graphics.is_ok(),"part{part}: {graphics_outcome:?}");
 }
 save(out.join("ACTUAL584.private.json"),serde_json::to_vec_pretty(&serde_json::json!({"GPU":false,"diagnostic_only":true,"draws":rows})).unwrap());
 println!("actual five-pair outcomes and diagnostic flow written");
}

fn raw_view()->d2r_shader_iridia::resource_contract::BufferView{d2r_shader_iridia::resource_contract::BufferView{source_first_element:0,source_num_elements:128,source_stride_bytes:4,source_resource_bytes:512}}
// Use the lifted SHEX resource declaration, not optional RDEF/name metadata.
// Missing names never remove a declared raw SRV; a missing/changed raw kind refuses.
fn raw_view_for_declaration(declaration:&serde_json::Value)->Result<d2r_shader_iridia::resource_contract::BufferView>{
    need(declaration["kind"]==serde_json::json!({"buffer":"raw"})&&declaration["count"]==1,"particle583 actual declared raw SRV required")?;Ok(raw_view())
}
fn particle_caller_contract(source:&SourceShader)->Result<d2r_shader_iridia::resource_contract::CallerContract>{
    use d2r_shader_iridia::resource_contract::*;
    let inventory=d2r_shader_iridia::inspect_source(source).map_err(bad)?;
    let declarations=inventory.interface["resources"].as_array().ok_or_else(||bad("original resource inventory"))?;
    let vertex=source.identity().stage==Stage::Vertex;let group=if vertex{0}else{1};let mut resources=Vec::new();
    // Enumeration joins original declarations to the EXPLICIT retained native
    // root slots; a declaration never creates an absent texture or sampler.
    for r in declarations{
        let d=&r["provenance"]["d3d"];let register=d["register"].as_u64().ok_or_else(||bad("source register"))? as u32;
        let space=d["space"].as_u64().ok_or_else(||bad("source space"))? as u32;
        let (class,binding,resource)=match d["class"].as_str(){
            Some("constant_buffer")=>{need(if vertex{[3,4,10].contains(&register)}else{[4,10].contains(&register)},"particle566 source CB not in original root")?;(RegisterClass::ConstantBuffer,register,ResourceContractKind::ConstantBuffer{bound_bytes:if !vertex&&register==10{1024}else if register==10{256}else if !vertex{256}else{512}})},
            Some("shader_resource") if vertex&&register==4=>(RegisterClass::ShaderResource,32+register,ResourceContractKind::RawBuffer{view:raw_view_for_declaration(r)?}),
            Some("shader_resource") if !vertex&&(10..20).contains(&register)=>(RegisterClass::ShaderResource,32+register,ResourceContractKind::Texture{dimension:"d2".into(),arrayed:false,multisampled:false,sample:"float".into()}),
            Some("sampler") if !vertex&&[0,5,6,7,8,9,10,1].contains(&register)=>(RegisterClass::Sampler,64+register,ResourceContractKind::Sampler{comparison:false}),
            _=>return Err(bad(format!("unsupported actual source/native binding stage={:?} class={} register={register}",source.identity().stage,d["class"]))),
        };
        resources.push(ResourceContract{class,register,space,count:1,group,binding,resource});
    }
    Ok(CallerContract{revision:RESOURCE_REVISION.into(),resources})
}
