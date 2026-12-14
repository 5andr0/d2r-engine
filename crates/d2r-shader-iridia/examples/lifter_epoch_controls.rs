//! Local qualification only; no assets or tests are added to the upstream diff.
use d2r_shader_iridia::*;
use serde_json::{Value,json};
use std::{fs,path::Path};
fn main()->std::result::Result<(),Box<dyn std::error::Error>>{
 let a=std::env::args().skip(1).collect::<Vec<_>>();if a.len()!=3{return Err("lifter_epoch_controls <patched-pair> <baseline-pair> <fresh-out>".into())}
 let current:PreparedGraphics=serde_json::from_slice(&fs::read(&a[0])?)?;
 let old:PreparedGraphics=serde_json::from_slice(&fs::read(&a[1])?)?;
 current.validate_artifact()?;
 let mut controls=vec![("previous-actual-lifter-pair-rejected",old.validate_artifact().is_err())];
 for name in ["old-lifter-version","old-decoder-epoch","old-adapter-epoch"]{
  let mut v=serde_json::to_value(&current)?;
  for stage in ["vertex","fragment"]{let id=&mut v[stage]["identity"];match name{
   "old-lifter-version"=>id["lifter_version"]=json!(11),
   "old-decoder-epoch"=>id["decoder_version"]=json!("0.5.0+d2r-source-mad-fma38-v1"),
   "old-adapter-epoch"=>id["adapter_revision"]=json!("d2r-iridia50-source-boundary-v10-mad-lifter38"),_=>unreachable!()}}
  let bad:PreparedGraphics=serde_json::from_value(v)?;controls.push((name,bad.validate_artifact().is_err()));
 }
 let out=Path::new(&a[2]);if out.exists(){return Err("preserve prior controls".into())}fs::create_dir_all(out)?;
 let cache=out.join("cold-cache");let mut shared=SharedPreparedCache::new(4,32*1024*1024)?;
 for (shader,prior) in [(&current.vertex,&old.vertex),(&current.fragment,&old.fragment)]{
  assert_ne!(shader.identity().key()?,prior.identity().key()?);
  assert!(matches!(load_cache(&cache,prior.identity()),Err(Error::Identity(_))));
  store_cache(&cache,shader)?;assert_eq!(load_cache(&cache,shader.identity())?,*shader);
  let x=shared.intern(shader.clone())?;let y=shared.intern(shader.clone())?;assert!(std::sync::Arc::ptr_eq(&x,&y));
 }
 assert!(controls.iter().all(|(_,ok)|*ok));
 // A self-contained rounding witness, not a statement of every GPU's MAD implementation.
 let x=f32::from_bits(0x3f800001);let y=f32::from_bits(0x3f7ffffe);let c=-1.0f32;
 let product=std::hint::black_box(x*y);let separate=product+c;let fused=x.mul_add(y,c);
 assert_eq!(separate.to_bits(),0);assert_eq!(fused.to_bits(),0xa8800000);
 let result:Value=json!({"schema":"actual-lifter-epoch38-controls-v1","controls":controls,"cold_cache_replay":true,"shared_arc":true,"prior_keys_different":true,"numeric_witness":{"a_bits":x.to_bits(),"b_bits":y.to_bits(),"c_bits":c.to_bits(),"separate_bits":separate.to_bits(),"fused_bits":fused.to_bits(),"universal_gpu_mad_claim":false},"gpu":false});
 fs::write(out.join("RESULT.json"),serde_json::to_vec_pretty(&result)?)?;Ok(())
}
