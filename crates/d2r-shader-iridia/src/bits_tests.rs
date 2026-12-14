use super::*;
use iridia::precision::ProducerRole;
fn signature(rows:&[(&str,u32,u32,u32,u32)])->Vec<u8>{
 let mut b=vec![];b.extend((rows.len() as u32).to_le_bytes());b.extend(8u32.to_le_bytes());let mut names=vec![];
 for (name,system,kind,register,mask) in rows {for w in [(8+24*rows.len()+names.len()) as u32,0,*system,*kind,*register,*mask|(*mask<<8)]{b.extend(w.to_le_bytes());}names.extend(name.as_bytes());names.push(0);}
 b.extend(names);while b.len()%4!=0{b.push(0)}b
}
const VECTOR_SHIFT: [u32; 10] = [0x0a080029,0x00100072,1,0x00101006,4,0x00004002,6,2,3,0];
fn fixture(shift:bool,wrong:u8)->Vec<u8>{
 let mut w=vec![0x10050,0,0x0100086a,0x02000068,2,0x0300005f,0x001010f2,4,0x04000067,0x001020f2,0,1,0x03000065,0x001020f2,1];
 if shift {w.extend(VECTOR_SHIFT);}
 else {w.extend([0x05000036,0x001000f2,1,0x00101e46,4]);}
 let at=w.len();let mask=if shift{7}else{15};
 w.extend([(5<<24)|(mask<<19)|54,0x00102002|(mask<<4),1,0x00100e46,1]);
 match wrong {1=>w[at+3]+=1<<12,2=>w[at]|=1<<13,3=>w[at+1]-=2<<12,4=>{w[at+3]|=1<<31;w.insert(at+4,1|(1<<6));w[at]+=1<<24;},5=>{w[at+3]|=1<<31;w.insert(at+4,1|(1<<14));w[at]+=1<<24;},6=>{w[22]=34;w[23]=31;},_=>{}}
 w.extend([0x08000036,0x001020f2,0,0x00004002,0,0,0,0x3f800000,0x0100003e]);w[1]=w.len() as u32;
 let chunks=[(*b"ISGN",signature(&[("ATTR",0,1,4,15)])),(*b"OSGN",signature(&[("SV_Position",1,3,0,15),("BITS",0,1,1,mask)])),(*b"SHEX",w.iter().flat_map(|w|w.to_le_bytes()).collect())];
 let mut b=b"DXBC".to_vec();b.extend([0;16]);let len=44+chunks.iter().map(|(_,b)|8+b.len()).sum::<usize>();for x in [1,len as u32,3]{b.extend(x.to_le_bytes());}let mut at=44u32;
 for (_,c) in &chunks{b.extend(at.to_le_bytes());at+=8+c.len() as u32;}for(tag,c)in chunks{b.extend(tag);b.extend((c.len() as u32).to_le_bytes());b.extend(c);}b
}
#[test]
fn bits_dynamic_copy_and_vector_shift_survive_typed_transport(){
 for shift in [false,true]{let p=iridia_dxbc::lift(&fixture(shift,0)).unwrap();p.validate().unwrap();
  let copy=p.precision.bindings().iter().find(|b|b.role==ProducerRole::RegisterCopy).unwrap();assert_eq!(copy.kind,iridia::build::Kind::U);assert!(!copy.controlled);
  let prepared=precision_carrier::prepare_spirv(&p,&Default::default()).unwrap();assert_eq!(prepared.bit_exact().len(),if shift{2}else{1});prepared.validate_payload(prepared.words()).unwrap();
  // Emit artifacts only into this owned CPU test's explicitly selected output.
  if let Some(out)=std::env::var_os("PARTICLE_TEST_OUTPUT") {let out=std::path::PathBuf::from(out);std::fs::create_dir_all(&out).unwrap();let name=if shift{"shift"}else{"copy"};std::fs::write(out.join(format!("{name}.spv")),prepared.words().iter().flat_map(|w|w.to_le_bytes()).collect::<Vec<_>>()).unwrap();
   let module=prepared.imported_module();let info=naga::valid::Validator::new(naga::valid::ValidationFlags::all(),naga::valid::Capabilities::all()).validate(module).unwrap();
   let mut text=String::new();let options=naga::back::hlsl::Options{shader_model:naga::back::hlsl::ShaderModel::V6_0,..Default::default()};let pipeline=naga::back::hlsl::PipelineOptions::default();let mut writer=naga::back::hlsl::Writer::new(&mut text,&options,&pipeline);writer.write(module,&info,None).unwrap();std::fs::write(out.join(format!("{name}.hlsl")),text).unwrap();
  }
 }
 let wrapped=iridia_dxbc::lift(&fixture(true,6)).unwrap();wrapped.validate().unwrap();precision_carrier::prepare_spirv(&wrapped,&Default::default()).unwrap();
}
#[test]
fn bits_wrong_domain_saturation_and_modifier_remain_refused(){
 for wrong in [1,2,4,5] {let e=iridia_dxbc::lift(&fixture(false,wrong)).unwrap_err();assert!(e.to_string().contains("PrecisionDiagnostic"),"wrong={wrong}: {e}");}
 // Case 3 turns the output destination into a temp. A precise temp-to-temp mov is now the
 // admitted raw register copy (D3D11.3 3.1.3.2 mov exception), no longer a wrong domain.
 let temp=iridia_dxbc::lift(&fixture(false,3)).unwrap();assert_eq!(temp.precision.bindings().iter().filter(|b|b.role==ProducerRole::RegisterCopy&&!b.controlled).count(),1);
}
#[test]
fn bits_tampered_receipt_and_swizzle_are_refused(){
 let p=iridia_dxbc::lift(&fixture(false,0)).unwrap();let b=p.precision.bindings().iter().find(|b|b.role==ProducerRole::RegisterCopy).unwrap();
 let mut module=p.module.clone();let f=&mut module.entry_points[0].function;
 if let iridia_naga::Expression::Swizzle{pattern,..}=&mut f.expressions[b.producer.expression]{pattern[0]=iridia_naga::SwizzleComponent::W;}else{panic!("copy is not a swizzle")}
 assert!(p.precision.validate(&module,p.provenance.source_hash.as_deref()).is_err());
 // Resealing must fail structurally, independently of the stale-module hash.
 let mut receipt=iridia::precision::PrecisionReceipt::new(p.precision.records().to_vec());for w in p.precision.visited(){receipt.visit(*w)}for b in p.precision.bindings(){receipt.bind(b.clone())}
 assert!(receipt.seal_initial(&module,p.provenance.source_hash.as_deref()).unwrap_err().contains("ProducerMismatch"));
 let c=precision_carrier::prepare_spirv(&p,&Default::default()).unwrap();let mut words=c.words().to_vec();let result=c.bit_exact()[0].result_id;let mut at=5;
 while at<words.len(){let n=(words[at]>>16)as usize;if words[at]&65535==79 && words[at+2]==result{words[at+5]=3;break;}at+=n;}
 assert!(c.validate_payload(&words).is_err());
 assert!(crate::bit_carrier::join(c.receipt(),c.emitted_for_bit_test(),&words).unwrap_err().contains("LaneMismatch"));
}
fn shex_start(bytes: &[u8]) -> usize {
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    (0..word(28))
        .map(|i| word(32 + 4 * i))
        .find(|&at| &bytes[at..at + 4] == b"SHEX")
        .expect("SHEX chunk")
        + 8
}

// The authored shift is an independent byte reference. The following raw
// load is supported now, so check the binding at the former refusal site.
pub(super) fn check_part0(source: &SourceShader, p: &iridia::Program) {
    assert_eq!(source.identity().stage, Stage::Vertex);
    let bytes = source.bytes();
    let start = shex_start(bytes) + 110 * 4;
    let expected = VECTOR_SHIFT.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>();
    assert_eq!(&bytes[start..start + expected.len()], expected.as_slice());
    let shift = p.precision.records().iter().find(|r| r.word == 110).unwrap();
    assert_eq!(shift.instruction.name(), "ishl");
    assert_eq!(&shift.words[..], &VECTOR_SHIFT[..]);
    let first = p.precision.bindings().iter().find(|b| b.role == ProducerRole::RawLoad582).unwrap();
    assert_eq!((first.source_word, first.width.get()), (128, 4));
}

#[test]
#[ignore="requires frozen private566 source resources"]
fn bits_frozen_real_vertices_and_wrong_source_domains(){
 let q=std::path::PathBuf::from(std::env::var_os("PARTICLE_FIXTURE").expect("explicit frozen fixture required"));
 let receipt:serde_json::Value=serde_json::from_slice(&std::fs::read(q.join("programs566.private.json")).unwrap()).unwrap();
 let draws = receipt["draws"].as_array().unwrap();
 let mut parts = draws.iter().map(|row| row["part"].as_u64().unwrap()).collect::<Vec<_>>();
 parts.sort_unstable();
 assert_eq!(parts, [0, 1, 2, 3, 4, 5], "expected all six original draws exactly once");
 for row in draws {let part=row["part"].as_u64().unwrap();
  let id:SourceIdentity=serde_json::from_value(row["vertex"].clone()).unwrap();
  let source=extract_original(&id,|p|Ok(std::fs::read(std::path::PathBuf::from(std::env::var_os("D2R_IRIDIA_EXTRACTED").expect("D2R_IRIDIA_EXTRACTED names the local extracted original data root")).join(p))?)).unwrap();
  let p=iridia_dxbc::lift(source.bytes()).unwrap();p.validate().unwrap();
  if part == 0 {
      check_part0(&source, &p);
      continue;
  }
  let b=p.precision.bindings().iter().find(|b|b.role==ProducerRole::RegisterCopy).unwrap();assert_eq!(b.source_word,match part{1|4=>665,2=>579,3=>613,5=>546,_=>unreachable!()});assert_eq!(b.original_lanes,[0,1,2]);
  let src=p.precision.records().iter().find(|r|r.word==b.source_word).unwrap();assert_eq!(iridia::precision::register_copy_lanes(src).unwrap(),[0,1,2]);
  // Mutate the actual source operand domain in the original code chunk. This is
  // a negative fixture only; no mutated shader enters six-program preparation.
  let mut bytes=source.bytes().to_vec();
  let start=shex_start(&bytes);
  let at=start+4*(b.source_word+3);let token=u32::from_le_bytes(bytes[at..at+4].try_into().unwrap());bytes[at..at+4].copy_from_slice(&(token+(1<<12)).to_le_bytes());
  assert!(iridia_dxbc::lift(&bytes).unwrap_err().detail.contains("ExactMoveOperandDomainUnsupported"));
 }
}
