//! Exact buffer-layout transport; no resource residency or host capability.
use crate::validation::uniform;
fn check(text:&str,bytes:u32)->bool{
 let m=naga::front::wgsl::parse_str(text).unwrap();
 let g=m.global_variables.iter().next().unwrap().1;
 uniform(&m,g,bytes)
}
#[test]
fn exact_uniform_block(){
 let text="@group(0) @binding(0) var<uniform> cb:array<vec4<u32>,96>; @vertex fn main()->@builtin(position) vec4<f32>{return vec4<f32>(f32(cb[0].x),0.0,0.5,1.0);}";
 assert!(check(text,1536));
 let p=crate::authored_transport::transport(text,false);let m=p.module().unwrap();
 let g=m.global_variables.iter().find(|(_,g)|g.binding.is_some()).unwrap().1;
 assert!(matches!(m.types[g.ty].inner,naga::TypeInner::Struct{..}));
 assert!(uniform(&m,g,1536));assert!(!uniform(&m,g,1520));assert!(!uniform(&m,g,1552));
 for (decl,ty) in [
  ("struct B{v:array<vec4<f32>,96>}","B"),
  ("struct B{v:array<vec3<u32>,96>}","B"),
  ("struct B{v:array<vec4<u32>,95>}","B"),
  ("struct B{v:array<vec4<u32>,96>,extra:vec4<u32>}","B"),
  ("struct Inner{v:array<vec4<u32>,96>} struct B{v:Inner}","B"),
  ("struct B{padding:vec4<u32>,v:array<vec4<u32>,95>}","B"),
  ("struct B{@size(1552) v:array<vec4<u32>,96>}","B"),
 ]{assert!(!check(&format!("{decl} @group(0) @binding(0) var<uniform> cb:{ty};"),1536),"{decl}");}
 assert!(!check("@group(0) @binding(0) var<storage,read> cb:array<vec4<u32>,96>;",1536));
}

#[test]
fn exact_storage_block(){
 use crate::validation::{buffer_array,words};
 for item in ["u32","vec4<u32>"] {
  let text=format!("@group(0) @binding(0) var<storage,read> b:array<{item}>; @compute @workgroup_size(1) fn main(){{let x=b[0];}}");
  let p=crate::authored_transport::transport(&text,false);let m=p.module().unwrap();
  let g=m.global_variables.iter().find(|(_,g)|g.binding.is_some()).unwrap().1;
  assert!(matches!(m.types[g.ty].inner,naga::TypeInner::Struct{..}));
  assert!(words(&m,g.ty,if item=="u32"{4}else{16},item!="u32"));
 }
 for decl in [
  "struct B{@size(8) v:array<u32,1>}",
  "struct B{pad:u32,v:array<u32>}",
  "struct I{v:array<u32,4>} struct B{v:I}",
  "struct B{v:array<u32,4>,tail:u32}",
 ] {
  let m=naga::front::wgsl::parse_str(&format!("{decl} @group(0) @binding(0) var<storage,read> b:B;")).unwrap();
  let g=m.global_variables.iter().next().unwrap().1;
  assert!(buffer_array(&m,g.ty).is_none(),"{decl}");
 }
 for (item,stride,vector) in [("f32",4,false),("vec3<u32>",16,true),("u32",16,true),("vec4<u32>",4,false)] {
  let m=naga::front::wgsl::parse_str(&format!("struct B{{v:array<{item}>}} @group(0) @binding(0) var<storage,read> b:B;")).unwrap();
  assert!(!words(&m,m.global_variables.iter().next().unwrap().1.ty,stride,vector));
 }
}
