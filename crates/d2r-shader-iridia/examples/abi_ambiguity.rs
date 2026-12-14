use std::{fs,path::Path};use serde_json::json;
fn main()->Result<(),Box<dyn std::error::Error>>{
 let a:Vec<_>=std::env::args().collect();let dir=Path::new(&a[1]);let out=Path::new(&a[2]);fs::create_dir(out)?;let mut rows=vec![];
 for (name,locs,proof) in [("unused_index_range",vec![0,1,2,3],vec![false;4]),("dynamic",vec![0,1,2,3,4],vec![false;5]),("declared_zero_read",vec![0,1,2,3],vec![false;4]),("undeclared_nonzero_read",vec![0,1,3],vec![false,false,true,false])]{
  let p=iridia_dxbc::lift(&fs::read(dir.join(format!("{name}.dxbc")))?)?;p.validate().map_err(|e|format!("{e:?}"))?;
  assert_eq!(p.interface.inputs.iter().map(|v|v.provenance.input_undeclared).collect::<Vec<_>>(),proof);
  let io=iridia::entry_io(&p.interface)?;let actual=io.arguments.iter().map(|a|match a.binding{iridia_naga::Binding::Location{location,..}=>location,_=>panic!()}).collect::<Vec<_>>();assert_eq!(actual,locs);
  let text=iridia::emit::wgsl_for(&p,&Default::default())?.text;assert_eq!(text,iridia::emit::wgsl(&p)?);
  let m=naga::front::wgsl::parse_str(&text).map_err(|e|e.emit_to_string(&text))?;naga::valid::Validator::new(naga::valid::ValidationFlags::all(),naga::valid::Capabilities::all()).validate(&m).map_err(|e|format!("{e:?}"))?;
  fs::write(out.join(format!("{name}.wgsl")),text)?;fs::write(out.join(format!("{name}.interface.json")),serde_json::to_vec_pretty(&p.interface)?)?;
  rows.push(json!({"name":name,"locations":actual,"proof":proof,"Program_validate":true,"wgsl_for":true,"stock_Naga":true}));
 }fs::write(out.join("RESULT.json"),serde_json::to_vec_pretty(&json!({"gpu":false,"rows":rows}))?)?;println!("extended controls passed");Ok(())
}
