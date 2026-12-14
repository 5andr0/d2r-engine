use super::*;
use iridia::{precision::*,build::Kind};
use iridia_naga::{Expression as E,Handle};
fn original()->(SourceShader,iridia::Program){
 let root=std::path::PathBuf::from(std::env::var_os("PARTICLE_FIXTURE").expect("private fixture required"));let rows:serde_json::Value=serde_json::from_slice(&std::fs::read(root.join("programs566.private.json")).unwrap()).unwrap();let id=serde_json::from_value(rows["draws"][0]["vertex"].clone()).unwrap();
 let source=extract_original(&id,|p|Ok(std::fs::read(std::path::PathBuf::from(std::env::var_os("D2R_IRIDIA_EXTRACTED").expect("D2R_IRIDIA_EXTRACTED names the local extracted original data root")).join(p))?)).unwrap();let p=iridia_dxbc::lift(source.bytes()).unwrap();(source,p)
}
fn fresh(p:&iridia::Program)->PrecisionReceipt{
 let mut r=PrecisionReceipt::new(p.precision.records().to_vec());r.set_raw_declarations582(p.precision.raw_declarations582().to_vec());for w in p.precision.visited(){r.visit(*w)}for b in p.precision.bindings(){r.bind(b.clone())}
 for mov in p.precision.exact_moves(){for a in &mov.assignments{r.bind_exact_assignment(mov.source_word,a.pointer.clone(),a.value.clone(),a.lanes.clone());}}r
}
fn seal(p:&iridia::Program,m:&iridia_naga::Module)->std::result::Result<(),String>{fresh(p).seal_initial(m,p.provenance.source_hash.as_deref())}
#[test]#[ignore="exact original private part0 source and frozen512-byte resource"]
fn raw_loads_bounds_bits_and_transport(){
 let (_,p)=original();p.validate().unwrap();let loads=p.precision.bindings().iter().filter(|b|b.role==ProducerRole::RawLoad582).collect::<Vec<_>>();assert_eq!(loads.iter().map(|b|b.source_word).collect::<Vec<_>>(),[128,207,283,292]);assert!(loads.iter().all(|b|b.kind==Kind::U && !b.controlled));
 let c=precision_carrier::prepare_spirv(&p,&Default::default()).unwrap();assert_eq!(c.raw_loads().len(),4);assert!(!c.unary().is_empty());c.validate_payload(c.words()).unwrap();
 let root=std::path::PathBuf::from(std::env::var_os("D2R_PARTICLE_EXPORT").expect("D2R_PARTICLE_EXPORT names the local scene-frame15 export directory"));
 let bytes=std::fs::read(root.join("part0-stream512.bin")).unwrap();assert_eq!(bytes.len(),512);assert_eq!(sha256(&bytes),"8bfeacbf8d9de39c8e0506d5a2a2a77487d19058f3fda07be8a4b3814a3d0643");let words=bytes.chunks_exact(4).map(|b|u32::from_le_bytes(b.try_into().unwrap())).collect::<Vec<_>>();
 // Evaluate only the checked uint raw-read graph, with the real frozen resource.
 // Select arms are both visited, so the supposedly-safe read address is checked too.
 fn eval(f:&iridia_naga::Function,h:Handle<E>,address:Handle<E>,offset:u32,words:&[u32])->Vec<u32>{
  if h==address{return vec![offset]}
  let scalar=|h|eval(f,h,address,offset,words)[0];
  match &f.expressions[h]{
   E::Literal(iridia_naga::Literal::U32(x))=>vec![*x],
   E::Compose{components,..}=>components.iter().flat_map(|h|eval(f,*h,address,offset,words)).collect(),
   E::ArrayLength(_)=>vec![words.len()as u32],
   E::Binary{op,left,right}=>vec![match op{iridia_naga::BinaryOperator::Add=>scalar(*left).wrapping_add(scalar(*right)),iridia_naga::BinaryOperator::ShiftRight=>scalar(*left)>>scalar(*right),iridia_naga::BinaryOperator::Less=>(scalar(*left)<scalar(*right))as u32,_=>panic!("nonraw operation")}],
   E::Select{condition,accept,reject}=>{let a=eval(f,*accept,address,offset,words);let b=eval(f,*reject,address,offset,words);if scalar(*condition)!=0{a}else{b}},
   E::Load{pointer}=>{let E::Access{index,..}=f.expressions[*pointer] else{panic!("not raw pointer")};vec![*words.get(scalar(index)as usize).expect("unsafe guarded load")]},
   _=>panic!("nonraw expression {h:?}"),
  }
 }
 for b in loads{let f=&p.module.entry_points[0].function;for offset in [0u32,156,496,500,504,508,512,0xfffffffc]{let actual=eval(f,b.producer.expression,b.operands[0].expression,offset,&words);let expected=(0..4).map(|lane|words.get((offset as u64/4+lane)as usize).copied().unwrap_or(0)).collect::<Vec<_>>();assert_eq!(actual,expected);}}
 // Exercise the real source draw wrapper as well as the plain stage path.
 let mut v=p.clone();stage_link::apply_draw_contract(&mut v,&stage_link::DrawContract{revision:stage_link::DRAW_REVISION.into(),topology:"triangle-list".into(),base_group:0,base_binding:127}).unwrap();precision_carrier::prepare_spirv(&v,&Default::default()).unwrap();
}
#[test]#[ignore="exact original private part0 source"]
fn raw_loads_wrong_resource_address_bounds_and_declaration_refuse(){
 let (source, p) = original();
 p.validate().unwrap();
 super::bits_tests::check_part0(&source, &p);
 let b=p.precision.bindings().iter().find(|b|b.role==ProducerRole::RawLoad582).unwrap();let global=p.module.global_variables.iter().find(|(_,g)|g.name.as_deref()==Some("sb4")).unwrap().0;
 for mode in 0..5{let mut m=p.module.clone();match mode{
  0=>m.global_variables[global].name=Some("sb5".into()),
  1=>m.global_variables[global].space=iridia_naga::AddressSpace::Storage{access:iridia_naga::StorageAccess::LOAD|iridia_naga::StorageAccess::STORE},
  2=>m.entry_points[0].function.expressions[b.operands[0].expression]=E::Literal(iridia_naga::Literal::U32(0)),
  3=>{let f=&mut m.entry_points[0].function;let E::Compose{components,..}=&f.expressions[b.producer.expression]else{panic!()};let h=components[0];let E::Select{condition,accept,..}=f.expressions[h]else{panic!()};f.expressions[h]=E::Select{condition,accept,reject:accept};},
  _=>m.global_variables[global].binding=Some(iridia_naga::ResourceBinding{group:1,binding:5}),
 };assert!(seal(&p,&m).is_err(),"wrong provenance accepted mode{mode}");}
 let mut bad=fresh(&p);let mut decl=bad.raw_declarations582().to_vec();decl[0].words[2]=5;bad.set_raw_declarations582(decl);assert!(bad.seal_initial(&p.module,p.provenance.source_hash.as_deref()).is_err());
 // A tracked EXP value used as a raw address must still refuse; it cannot vanish
 // into the new immutable-memory fact.
 let mut m=p.module.clone();let exp=p.precision.bindings().iter().find(|b|b.role==ProducerRole::Exp2Scalar).unwrap();m.entry_points[0].function.expressions[b.operands[0].expression]=E::As{expr:exp.producer.expression,kind:iridia_naga::ScalarKind::Uint,convert:None};
 assert!(iridia::precision::exact_eval::analyze_raw_words582(&m,&m.entry_points[0].function,&[],&[exp.producer.expression],&[global]).is_err());
}
#[test]#[ignore="exact original private part0 source"]
fn raw_loads_emitted_provenance_and_byte_address_mutation_refuse(){
 let (_,p)=original();let c=precision_carrier::prepare_spirv(&p,&Default::default()).unwrap();
 for opcode in [68u32,194]{let mut words=c.words().to_vec();let mut at=5;while at<words.len(){let n=(words[at]>>16)as usize;if words[at]&65535==opcode{if opcode==68{words[at+3]=0}else{words[at+4]=0}break}at+=n;}
 assert!(crate::raw_carrier::join(c.prepared_module(),c.receipt(),c.emitted_for_bit_test(),&words,c.imported_module()).is_err());}
}
