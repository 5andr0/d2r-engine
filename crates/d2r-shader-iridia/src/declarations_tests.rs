#[test]
fn controlled_carrier_keeps_unused_source_declarations(){
 let mut w:Vec<u32>=vec![0x50050,0,0x0100086a,0x0400009b,1,1,1,0x04000059,0x00208e46,0,1,0x0100003e];w[1]=w.len() as u32;
 let code:Vec<u8>=w.iter().flat_map(|x|x.to_le_bytes()).collect();
 let chunks=[(*b"ISGN",vec![0,0,0,0,8,0,0,0]),(*b"OSGN",vec![0,0,0,0,8,0,0,0]),(*b"SHEX",code)];
 let mut b=b"DXBC".to_vec();b.extend([0;16]);let len=44+chunks.iter().map(|(_,c)|8+c.len()).sum::<usize>();
 for x in [1,len as u32,3]{b.extend(x.to_le_bytes());}let mut at=44u32;
 for (_,c) in &chunks{b.extend(at.to_le_bytes());at+=8+c.len() as u32;}
 for (tag,c) in chunks{b.extend(tag);b.extend((c.len() as u32).to_le_bytes());b.extend(c);}
 let p=iridia_dxbc::lift(&b).unwrap();let carrier=crate::precision_carrier::prepare_spirv(&p,&Default::default()).unwrap();
 let m=carrier.imported_module();assert_eq!(m.entry_points.len(),1);
 let (h,g)=m.global_variables.iter().find(|(_,g)|g.binding.as_ref().is_some_and(|b|b.group==0&&b.binding==0)).expect("unused CB0 declaration must survive actual carrier");
 assert_eq!(g.space,naga::AddressSpace::Uniform);
 let info=naga::valid::Validator::new(naga::valid::ValidationFlags::all(),naga::valid::Capabilities::all()).validate(m).unwrap();assert!(info.get_entry_point(0)[h].is_empty());
}
