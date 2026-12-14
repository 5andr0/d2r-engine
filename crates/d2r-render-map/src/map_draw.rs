//! Actual prepared-map/source-program/current-view association. No shader fallback.
//! Missing arbitrary-window original stage domains keep draw/coverage HOLD.
use crate::map_streaming_gpu::{self as gpu,BufferRole,Key,Raw};
use d2r_map::{renderer_prep::{self as src,RendererPrepared},streaming::Window,streaming_runtime::{self as rt,QueueIdentity}};
use sha2::{Digest,Sha256};
use std::{collections::{BTreeMap,BTreeSet},path::Path,sync::Arc};
type Result<T>=rt::Result<T>;
fn bad(s:impl Into<String>)->rt::Error{rt::Error::Worker(s.into())}
fn hash(b:&[u8])->[u8;32]{Sha256::digest(b).into()}
fn sha(h:&str)->Result<[u8;32]>{d2r_map::authority::parse_sha(h).map_err(|e|bad(e.to_string()))}
#[derive(Clone,Copy,Debug,PartialEq,Eq,PartialOrd,Ord)]
pub enum Program{TerrainVertex,TerrainHull,TerrainDomain,TerrainPixel,StandardVertex,StandardPixel,FoliageVertex,FoliagePixel,GrassVertex,GrassVisibilityPixel,GrassLightingPixel,GrassCompute}
#[derive(Clone)]
pub struct OriginalProgram{pub role:Program,pub sha256:[u8;32],bytes:Arc<[u8]>}
impl OriginalProgram{pub fn original_dxbc(&self)->&[u8]{&self.bytes}}
pub struct OriginalPrograms{programs:BTreeMap<Program,OriginalProgram>}
use Program::*;
const PROGRAMS:&[(Program,&str,&str)]=&[
(TerrainVertex,"artifacts/synchronous-water/native08/private/vs_terrain-2c12f546abbf316623b09f3d102e5f341cf910ec0e74abd2852b6473f5fd8cfc.dxbc","2c12f546abbf316623b09f3d102e5f341cf910ec0e74abd2852b6473f5fd8cfc"),
(TerrainHull,"artifacts/synchronous-water/native08/private/hs_terrain_h-eb5e004bdad33b588e7af8676bd92b42a258c8ae60617fa3672b6c1424a95197.dxbc","eb5e004bdad33b588e7af8676bd92b42a258c8ae60617fa3672b6c1424a95197"),
(TerrainDomain,"artifacts/synchronous-water/native08/private/ds_terrain_d-f2d609f0b8fb85018cdb8426a90ce9070d142db79b44c1a82937976eebc2f8c0.dxbc","f2d609f0b8fb85018cdb8426a90ce9070d142db79b44c1a82937976eebc2f8c0"),
(TerrainPixel,"artifacts/synchronous-water/native08/private/ps_terrain-6bf62d4eb835f430734fef9ef1474e4a25ea667ca8d149932e8ee8cb5dbbee37.dxbc","6bf62d4eb835f430734fef9ef1474e4a25ea667ca8d149932e8ee8cb5dbbee37"),
(StandardVertex,"artifacts/synchronous-water/native09/private/vs_models_v-first.dxbc","86f4e86f236d3c5ae512733c3d54e319f08e6c8c299057eebbb3b6708e262340"),
(StandardPixel,"artifacts/synchronous-water/native09/private/ps_models_p-first.dxbc","7a396f77cfddbd13aec8f29a33bc1a3262a557fca37dcb8ada0fa97458b5fd1d"),
(FoliageVertex,"artifacts/synchronous-water/foliage21/private/vs_models_v-1.dxbc","73fc27a632d87206f46ad99562fd0bb8b93e337f18c91c0e67592673439cce5f"),
(FoliagePixel,"artifacts/synchronous-water/foliage21/private/ps_foliage_p-1.dxbc","a3e7889bda18585cbc5ddb1f9fa7aecc21e63347816c27ddd19bff51ab49fdcf"),
(GrassVertex,"artifacts/lighting/grass-source/original.vs.dxbc","b39b1faa0603830f5f4f76315a63edba35c6f57829be9c321caff66bc245c1fa"),
(GrassVisibilityPixel,"artifacts/developer-update43/bank45/grass-original11/ps_grass_visibility_p.dxbc","e76a442eff51bd6cf6b7d5cdba93f31f4c9f82a7a7eda250491785daf3dcfd99"),
(GrassLightingPixel,"artifacts/developer-update43/bank45/grass-original11/ps_grass_lighting_p.dxbc","332a05da3da2717fcca68ae5dacde3beeee3e7412d39a21bf0e6727188495ae3"),
];
/// Original resource and PRM[ key of each program (keys: the shader selection936 evidence for
/// models_v/foliage_p, single-permutation resources otherwise; CPU test
/// `d2r_assets::shader_container::storage_tests`).
fn storage(role:Program)->(&'static str,u32){match role{TerrainVertex=>("data/hd/shaders/vs_terrain.bin",0),TerrainHull=>("data/hd/shaders/hs_terrain_h.bin",0),TerrainDomain=>("data/hd/shaders/ds_terrain_d.bin",0),TerrainPixel=>("data/hd/shaders/ps_terrain.bin",0),StandardVertex=>("data/hd/shaders/vs_models_v.bin",0),StandardPixel=>("data/hd/shaders/ps_models_p.bin",0),FoliageVertex=>("data/hd/shaders/vs_models_v.bin",1),FoliagePixel=>("data/hd/shaders/ps_foliage_p.bin",1),GrassVertex=>("data/hd/shaders/vs_grass_visibility_v.bin",0),GrassVisibilityPixel=>("data/hd/shaders/ps_grass_visibility_p.bin",0),GrassLightingPixel=>("data/hd/shaders/ps_grass_lighting_p.bin",0),GrassCompute=>("",0)}}
fn stage(role:Program)->u32{use Program::*;match role{TerrainPixel|StandardPixel|FoliagePixel|GrassVisibilityPixel|GrassLightingPixel=>0,TerrainVertex|StandardVertex|FoliageVertex|GrassVertex=>1,TerrainHull=>3,TerrainDomain=>4,GrassCompute=>5}}
/// Checks exact source identity plus actual DXBC stage-container membership.
/// This is source intake, never translated stage/compiler or draw admission.
fn original(role:Program,bytes:Arc<[u8]>,expected:[u8;32])->Result<OriginalProgram>{
 if bytes.len()<36||bytes.len()>2*1024*1024||&bytes[..4]!=b"DXBC"||hash(&bytes)!=expected{return Err(bad("original program identity/container"));}
 let u=|n:usize|->Result<u32>{bytes.get(n..n+4).map(|b|u32::from_le_bytes(b.try_into().unwrap())).ok_or_else(||bad("original DXBC bounds"))};
 if u(24)? as usize!=bytes.len(){return Err(bad("DXBC declared span"));}let n=u(28)? as usize;if n>128||32+4*n>bytes.len(){return Err(bad("DXBC chunk count"));}let mut found=0;for i in 0..n{let at=u(32+4*i)? as usize;let size=u(at+4)? as usize;if at.checked_add(8+size).is_none_or(|end|end>bytes.len()){return Err(bad("DXBC chunk span"));}if matches!(bytes.get(at..at+4),Some(b"SHEX")|Some(b"SHDR")){if u(at+8)?>>16!=stage(role){return Err(bad("original shader stage mismatch"));}found+=1;}}if found!=1{return Err(bad("single original shader body"));}Ok(OriginalProgram{role,sha256:expected,bytes})
}
impl OriginalPrograms{
 /// Bounded background source IO. Never loads a compiler, helper or graphics DLL.
 pub fn load(root:&Path)->Result<Arc<Self>>{let mut programs=BTreeMap::new();for &(role,path,digest) in PROGRAMS{
  // arrow GameFiles: the original resource's PRM[ permutation from the installed storage;
  // the pinned digest is a cache identity (warning on a different game build), not a refusal.
  if d2r_assets::gamefiles::active().is_some(){let (res,key)=storage(role);let bytes=d2r_assets::gamefiles::shader_permutation(res,key).map_err(|e|bad(e.0))?;let h=hash(&bytes);let want=sha(digest)?;if h!=want{eprintln!("map_draw: {res} permutation {key}: installed DXBC differs from the 3.3.93847 identity (cache key only)");}programs.insert(role,original(role,bytes.into(),h)?);continue;}
  let p=root.join(path);if p.metadata().map_err(|e|bad(e.to_string()))?.len()>2*1024*1024{return Err(bad("original program file bound"));}let bytes=std::fs::read(p).map_err(|e|bad(e.to_string()))?;programs.insert(role,original(role,bytes.into(),sha(digest)?)?);}Ok(Arc::new(Self{programs}))}
 pub fn get(&self,role:Program)->Option<&OriginalProgram>{self.programs.get(&role)}
}
#[derive(Clone,Copy,Debug,PartialEq,Eq,PartialOrd,Ord)]
pub enum Family{Terrain,Standard,Foliage,GrassPlacement,GrassVisibility,GrassLighting}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum NullKind{Texture2dFloat,CubeFloat,ArrayFloat,Texture3dFloat,Structured4,Structured1024,Float4Buffer}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum ResourceRequirement{TypedNull(NullKind),OriginalTexture(String),SourcePointGrid{packet:usize,slot:u32}}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Slot{pub stage:u32,pub slot:u32,pub resource:ResourceRequirement,pub original_header:Option<[u32;8]>}
fn default_slots()->Vec<Slot>{(0..2).flat_map(|stage|(0..64).map(move|slot|{let kind=match(stage,slot){(1,4)=>NullKind::Structured4,(1,5)=>NullKind::Structured1024,(1,8)=>NullKind::Float4Buffer,(1,33|34)=>NullKind::CubeFloat,(1,39|40)=>NullKind::ArrayFloat,(1,45..=48)=>NullKind::Texture3dFloat,_=>NullKind::Texture2dFloat};Slot{stage,slot,resource:ResourceRequirement::TypedNull(kind),original_header:None}})).collect()}
fn overlay(slots:&mut[Slot],bindings:&[src::TextureBinding])->Result<()>{for b in bindings{let src::BindingStage::VertexPixelMask(mask)=b.stage()else{return Err(bad("packet texture stage domain"));};for stage in 0..2{if mask&(1<<stage)!=0{let s=&mut slots[stage*64+b.slot()as usize];s.resource=ResourceRequirement::OriginalTexture(b.texture().identity().into());s.original_header=b.header();}}}Ok(())}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct CameraWords{pub extent:[u32;2],pub viewport:[u32;8],pub rh_view:[u32;16],pub inverse_rh_view:[u32;16],pub view_projection:[u32;16],pub previous_view_projection:[u32;16],pub seconds_bits:u32,pub exposure_bits:u32}
fn words<const N:usize>(b:&[u8],at:usize)->Result<[u32;N]>{let b=b.get(at..at+4*N).ok_or_else(||bad("complete source bank range"))?;Ok(std::array::from_fn(|i|u32::from_le_bytes(b[i*4..i*4+4].try_into().unwrap())))}
impl CameraWords{
 pub fn validate(&self)->Result<()>{if self.extent.contains(&0)||self.extent.iter().any(|x|*x>4096){return Err(bad("source view extent"));}let expected=[(self.extent[0]as f32).to_bits(),(self.extent[1]as f32).to_bits(),(1f32/self.extent[0]as f32).to_bits(),(1f32/self.extent[1]as f32).to_bits()];if self.viewport[..4]!=expected||self.viewport[4..]!=expected{return Err(bad("current viewport/extent mismatch"));}for row in [&self.rh_view,&self.inverse_rh_view,&self.view_projection,&self.previous_view_projection]{if row.iter().any(|w|!f32::from_bits(*w).is_finite()){return Err(bad("nonfinite current camera matrix"));}}if [self.seconds_bits,self.exposure_bits].iter().any(|w|!f32::from_bits(*w).is_finite()){return Err(bad("nonfinite frame time/exposure"));}Ok(())}
 fn from_bank(b:&[u8],extent:[u32;2],stage:usize)->Result<Self>{if b.len()!=43008{return Err(bad("whole28 source bank"));}let base=(3+14*stage)*1536;let out=Self{extent,viewport:words(b,base)?,rh_view:words(b,base+80)?,inverse_rh_view:words(b,base+144)?,view_projection:words(b,base+336)?,previous_view_projection:words(b,base+464)?,seconds_bits:words::<1>(b,(10+14*stage)*1536+44)?[0],exposure_bits:words::<1>(b,(10+14*stage)*1536)?[0]};Ok(out)}
}
#[derive(Clone)]
pub struct SourceDraw{pub family:Family,pub packet:usize,pub mesh:usize,pub index_count:u32,pub stride:u32,pub topology:src::Topology,pub attributes:Vec<src::Attribute>,pub world_bits:[u32;16],pub original_camera:CameraWords,pub original_pixel_camera:CameraWords,pub bindings:Vec<Slot>,keys:[Key;3]}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum DepthPolicy{LessEqualWrite,LessEqualReadOnly,EqualReadOnly}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlendPolicy{Opaque,OriginalFoliageAccumulationAndRevealage}
#[derive(Clone,Debug)]
pub struct PassRequirement{pub family:Family,pub depth:DepthPolicy,pub blend:BlendPolicy,pub targets:Vec<TargetRole>,pub programs:Vec<Program>,pub indirect:bool}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum GrassBinding{SourceRecords{stage:u32,slot:u32,capacity:u32},SourceAtlas{slot:u32},CurrentIds{slot:u32},CurrentUv{slot:u32},TypedNullArray{slot:u32},OriginalBank{root:u32},ZeroBiome256{root:u32},SourceGrassConstant{root:u32,index:usize}}
#[derive(Clone,Debug)]
pub struct GrassRequirements{pub visibility:Vec<GrassBinding>,pub lighting:Vec<GrassBinding>,pub compute_inputs:Vec<(u32,String)>,pub placement_requires_source_compaction_and_indirect_order:bool}
fn grass_bindings(capacity:u32)->(Vec<GrassBinding>,Vec<GrassBinding>){let mut common:Vec<_>=(0..28).map(|root|GrassBinding::OriginalBank{root}).collect();for(root,replacement)in[(4,GrassBinding::ZeroBiome256{root:4}),(16,GrassBinding::ZeroBiome256{root:16}),(18,GrassBinding::SourceGrassConstant{root:18,index:2})]{common[root as usize]=replacement;}common.extend([GrassBinding::SourceRecords{stage:0,slot:4,capacity},GrassBinding::SourceRecords{stage:1,slot:7,capacity}]);let mut visibility=common.clone();visibility.push(GrassBinding::SourceAtlas{slot:10});let mut lighting=common;lighting.extend([GrassBinding::CurrentIds{slot:10},GrassBinding::CurrentUv{slot:11},GrassBinding::SourceAtlas{slot:12}]);for slot in [30,31,32]{lighting.push(GrassBinding::TypedNullArray{slot});}(visibility,lighting)}
fn pass_requirements()->Vec<PassRequirement>{use Family::*;use Program::*;use TargetRole::*;vec![PassRequirement{family:Terrain,depth:DepthPolicy::LessEqualWrite,blend:BlendPolicy::Opaque,targets:vec![Hdr,Normal,Velocity],programs:vec![TerrainVertex,TerrainHull,TerrainDomain,TerrainPixel],indirect:false},PassRequirement{family:Standard,depth:DepthPolicy::LessEqualWrite,blend:BlendPolicy::Opaque,targets:vec![Hdr,Normal,Velocity],programs:vec![StandardVertex,StandardPixel],indirect:false},PassRequirement{family:Foliage,depth:DepthPolicy::LessEqualReadOnly,blend:BlendPolicy::OriginalFoliageAccumulationAndRevealage,targets:vec![FoliageAccumulation,FoliageRevealage],programs:vec![FoliageVertex,FoliagePixel],indirect:false},PassRequirement{family:GrassVisibility,depth:DepthPolicy::LessEqualWrite,blend:BlendPolicy::Opaque,targets:vec![GrassIds,GrassUv],programs:vec![GrassVertex,GrassVisibilityPixel],indirect:true},PassRequirement{family:GrassLighting,depth:DepthPolicy::EqualReadOnly,blend:BlendPolicy::Opaque,targets:vec![Hdr,GrassNormal],programs:vec![GrassVertex,GrassLightingPixel],indirect:true}]}
/// Genuine source recipe, assembled off the frame thread. No draw permit.
pub struct SourceRecipe{source:RendererPrepared,programs:Arc<OriginalPrograms>,window:Window,draws:Vec<SourceDraw>,grass_capacity:u32,grass_compute:OriginalProgram,grass_vertex:OriginalProgram,grass_requirements:GrassRequirements,required:BTreeSet<Key>}
impl SourceRecipe{
 pub fn build(source:RendererPrepared,programs:Arc<OriginalPrograms>)->Result<Arc<Self>>{
  source.check()?;let ticket=source.ticket()?;let window=Window{key:ticket.key().into(),content:ticket.content()};let mut draws=Vec::new();let mut required=BTreeSet::new();
  for p in 0..2{let packet=source.packet(p)?;if packet.profile()!=if p==0{src::Profile::SourceBank}else{src::Profile::SourceFoliage}{return Err(bad("exact current source profile"));}if !packet.points().is_empty(){required.insert(gpu::buffer_key(packet.points(),BufferRole::Points)?);}let mut base=default_slots();overlay(&mut base,packet.terrain().bindings())?;
   for(n,m)in std::iter::once(packet.terrain()).chain(packet.models()).enumerate(){if p==1&&n==0{continue;}if draws.len()>=15001{return Err(bad("source draw metadata cap"));}let mut bank=vec![0;43008];m.constants().read_exact_at(0,&mut bank)?;let mut bindings=base.clone();overlay(&mut bindings,m.bindings())?;for slot in [4,5,8]{bindings[64+slot].resource=ResourceRequirement::SourcePointGrid{packet:p,slot:slot as u32};}
    let keys=[gpu::buffer_key(m.vertices(),BufferRole::Vertex)?,gpu::buffer_key(m.indices(),BufferRole::Index)?,gpu::buffer_key(m.constants(),BufferRole::ConstantBank)?];for k in &keys{if n==0&&matches!(k,Key::Buffer(_,_,0)){continue;}/* The empty views of an empty terrain mesh are not uploaded */required.insert(k.clone());}for b in &bindings{if let ResourceRequirement::OriginalTexture(id)=&b.resource{required.insert(Key::Texture(id.clone()));}}
    draws.push(SourceDraw{family:if p==1{Family::Foliage}else if n==0{Family::Terrain}else{Family::Standard},packet:p,mesh:n,index_count:m.index_count(),stride:m.stride(),topology:m.topology(),attributes:m.attributes().to_vec(),world_bits:words(&bank,0)?,original_camera:CameraWords::from_bank(&bank,packet.extent(),0)?,original_pixel_camera:CameraWords::from_bank(&bank,packet.extent(),1)?,bindings,keys});
   }
  }
  let grass=source.grass()?;/* Keys from gpu::buffer_key, as the upload plan */for v in grass.constants(){if !v.is_empty(){required.insert(gpu::buffer_key(v,BufferRole::GrassConstants)?);}}for(v,role)in[(grass.triangles(),BufferRole::GrassTriangles),(grass.wind(),BufferRole::GrassWind)]{if !v.is_empty(){required.insert(gpu::buffer_key(v,role)?);}}for b in grass.inputs(){required.insert(Key::Texture(b.texture().identity().into()));}required.insert(Key::Texture(grass.atlas().identity().into()));let read=|v:&src::ByteView|->Result<Arc<[u8]>>{if v.len()>2*1024*1024{return Err(bad("original grass shader bound"));}let mut b=vec![0;v.len()as usize];v.read_exact_at(0,&mut b)?;Ok(b.into())};let grass_compute=original(Program::GrassCompute,read(grass.compute_shader())?,grass.compute_shader().sha256()?)?;let grass_vertex=original(Program::GrassVertex,read(grass.vertex_shader())?,grass.vertex_shader().sha256()?)?;if grass_vertex.sha256!=programs.get(Program::GrassVertex).unwrap().sha256{if !d2r_shader::compiler::version_tolerant(){return Err(bad("actual source grass VS differs from source shade45 VS"));}eprintln!("VERSION WARN: map_draw: grass VS of the window packet differs from the installed vs_grass_visibility_v.bin program (packet from another D2R build)");}
  let (visibility,lighting)=grass_bindings(grass.capacity());let compute_inputs=grass.inputs().iter().map(|b|(b.slot(),b.texture().identity().to_string())).collect();let grass_requirements=GrassRequirements{visibility,lighting,compute_inputs,placement_requires_source_compaction_and_indirect_order:true};source.check()?;Ok(Arc::new(Self{grass_capacity:grass.capacity(),source,programs,window,draws,grass_compute,grass_vertex,grass_requirements,required}))
 }
 pub fn check(&self)->Result<()>{self.source.check()?;let t=self.source.ticket()?;if t.key()!=self.window.key||t.content()!=self.window.content{return Err(bad("source recipe ticket changed"));}Ok(())}
 pub fn window(&self)->&Window{&self.window}
 pub fn draws(&self)->&[SourceDraw]{&self.draws}
 pub fn grass_capacity(&self)->u32{self.grass_capacity}
 pub fn grass_programs(&self)->(&OriginalProgram,&OriginalProgram){(&self.grass_compute,&self.grass_vertex)}
 pub fn programs(&self)->&OriginalPrograms{&self.programs}
 pub fn pass_requirements(&self)->Vec<PassRequirement>{pass_requirements()}
 pub fn grass_requirements(&self)->&GrassRequirements{&self.grass_requirements}
 pub fn source_inputs(&self)->&RendererPrepared{&self.source}
}
#[derive(Clone,Copy,Debug,PartialEq,Eq,PartialOrd,Ord)]
pub enum TargetRole{Hdr,Normal,Velocity,Depth,FoliageAccumulation,FoliageRevealage,GrassIds,GrassUv,GrassNormal}
fn target_format(role:TargetRole)->wgpu::TextureFormat{use TargetRole::*;match role{Depth=>wgpu::TextureFormat::Depth32Float,Velocity|GrassUv=>wgpu::TextureFormat::Rg32Float,GrassIds=>wgpu::TextureFormat::R32Uint,_=>wgpu::TextureFormat::Rgba16Float}}
fn target_spec(role:TargetRole,format:wgpu::TextureFormat,size:[u32;3],samples:u32,mips:u32,dimension:wgpu::TextureDimension,usage:wgpu::TextureUsages,extent:[u32;2])->Result<()>{if format!=target_format(role)||size!=[extent[0],extent[1],1]||samples!=1||mips!=1||dimension!=wgpu::TextureDimension::D2||!usage.contains(wgpu::TextureUsages::RENDER_ATTACHMENT){return Err(bad(format!("actual current {role:?} target shape/format/usage")));}Ok(())}
/// Actual views are supplied from the renderer's current target owner, never
/// allocated as replacement resources by this adapter. Reuse across frames.
pub struct ViewTargets{custodian:gpu::GpuCustodian,view_id:u64,epoch:u64,extent:[u32;2],views:Vec<(TargetRole,wgpu::TextureView)>}
impl ViewTargets{
 /// # Safety
 /// Caller supplies current full-mip0/layer0 D2 views with the exact original
 /// formats, all from queue's actual shared Device/Render World. wgpu cannot
 /// reflect an existing view's format/subrange. Its owner must retain that fact.
 pub unsafe fn capture(queue:&gpu::UploadQueue,view_id:u64,epoch:u64,extent:[u32;2],views:Vec<(TargetRole,wgpu::TextureView)>)->Result<Arc<Self>>{
  let custodian=queue.draw_custodian();let validation:Result<()>=(||{  if view_id==0||epoch==0||extent.contains(&0)||views.len()>9{return Err(bad("actual current view identity/targets"));}custodian.check()?;let mut seen=BTreeSet::new();for(i,(role,view))in views.iter().enumerate(){if !seen.insert(*role){return Err(bad("duplicate current target role"));}let t=view.texture();target_spec(*role,t.format(),[t.width(),t.height(),t.depth_or_array_layers()],t.sample_count(),t.mip_level_count(),t.dimension(),t.usage(),extent)?;if views[..i].iter().any(|(_,v)|v.texture()==t){return Err(bad("current render target alias"));}}for role in [TargetRole::Hdr,TargetRole::Normal,TargetRole::Velocity,TargetRole::Depth]{if !seen.contains(&role){return Err(bad("incomplete current opaque target tuple"));}}Ok(())})();if let Err(e)=validation{custodian.defer_views(views.into_iter().map(|(_,v)|v).collect());return Err(e);}Ok(Arc::new(Self{custodian,view_id,epoch,extent,views}))
 }
 fn has(&self,role:TargetRole)->bool{self.views.iter().any(|(r,_)|*r==role)}
 pub fn view_id(&self)->u64{self.view_id}
 pub fn epoch(&self)->u64{self.epoch}
 pub fn queue_identity(&self)->QueueIdentity{self.custodian.identity()}
}
impl Drop for ViewTargets{fn drop(&mut self){self.custodian.defer_views(std::mem::take(&mut self.views).into_iter().map(|(_,v)|v).collect());}}
#[derive(Clone)]
pub struct CurrentFrame{targets:Arc<ViewTargets>,ordinal:u64,camera:CameraWords}
impl CurrentFrame{pub fn targets(&self)->&Arc<ViewTargets>{&self.targets}pub fn ordinal(&self)->u64{self.ordinal}pub fn camera(&self)->&CameraWords{&self.camera}pub fn new(targets:Arc<ViewTargets>,ordinal:u64,camera:CameraWords)->Result<Self>{camera.validate()?;if ordinal==0||camera.extent!=targets.extent{return Err(bad("current frame/target extent"));}targets.custodian.check()?;Ok(Self{targets,ordinal,camera})}}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Frontier{TerrainHullDomainArbitraryWindow,StandardOriginalCallerDomain,FoliageOriginalCallerDomain,GrassOriginalComputePlacementDomain,GrassOriginalVisibilityDomain,GrassOriginalLightingGsBridgeDomain,NativeSamplerTableUnresolved,CurrentSourceLightGridAdmission,CurrentFrameBankSetter{draw:usize},MissingTarget(TargetRole)}
/// Concrete uploaded source association. Its handles remain unexposed to callers;
/// no arbitrary callback can mark it drawable or record a source draw.
pub struct BoundWindow{recipe:Arc<SourceRecipe>,handles:gpu::UploadedHandles,frame:CurrentFrame,frontiers:Vec<Frontier>}
impl BoundWindow{
 /// Background factory-only: retains exact GPU handles and source owners.
 pub fn bind(recipe:Arc<SourceRecipe>,uploaded:&gpu::UploadedWindow,frame:CurrentFrame)->Result<Arc<Self>>{recipe.check()?;let handles=uploaded.source_handles(&recipe.source)?;handles.check(&recipe.source)?;if !frame.targets.custodian.same_upload(&handles)||handles.identity!=frame.targets.queue_identity(){return Err(bad("source upload/current view queue generation mismatch"));}let keys:BTreeSet<_>=handles.resources().map(|(k,_)|k.clone()).collect();if !recipe.required.is_subset(&keys){return Err(bad("actual uploaded source resource set incomplete"));}for(k,raw)in handles.resources(){match(k,raw){(Key::Buffer(_,_,n),Raw::Buffer(b))if b.size()>=*n=>{},(Key::Texture(_),Raw::Texture(_))=>{},_=>return Err(bad("actual typed allocation role/span mismatch"))}}
  for draw in &recipe.draws{for(key,usage)in draw.keys.iter().zip([wgpu::BufferUsages::VERTEX,wgpu::BufferUsages::INDEX,wgpu::BufferUsages::UNIFORM]){let Some((_,Raw::Buffer(buffer)))=handles.resources().find(|(k,_)|*k==key)else{return Err(bad("actual mesh allocation absent"));};if !buffer.usage().contains(usage){return Err(bad("actual mesh allocation usage differs"));}}}
  let frontiers=frontiers(&recipe,Some(&frame));Ok(Arc::new(Self{recipe,handles,frame,frontiers}))}
 pub fn window(&self)->&Window{&self.recipe.window}
 pub fn frame(&self)->&CurrentFrame{&self.frame}
 pub fn blockers(&self)->&[Frontier]{&self.frontiers}
 /// Observed association/report only. It cannot manufacture a draw permit.
 pub fn coverage_record(&self)->Result<CoverageRecord>{self.recipe.check()?;self.handles.check(&self.recipe.source)?;Ok(CoverageRecord{window:self.recipe.window.clone(),queue:self.handles.identity,view_id:self.frame.targets.view_id,view_epoch:self.frame.targets.epoch,frame_ordinal:self.frame.ordinal,source_draws:self.recipe.draws.len(),recorded_draws:0,completed_draw_submission:false,frontiers:self.frontiers.clone()})}
 pub fn draw_ready(&self)->Result<bool>{self.recipe.check()?;self.handles.check(&self.recipe.source)?;self.frame.targets.custodian.check()?;Ok(false)}
}
#[derive(Clone,Debug)]
pub struct CoverageRecord{pub window:Window,pub queue:QueueIdentity,pub view_id:u64,pub view_epoch:u64,pub frame_ordinal:u64,pub source_draws:usize,pub recorded_draws:usize,pub completed_draw_submission:bool,pub frontiers:Vec<Frontier>}
fn frontiers(recipe:&SourceRecipe,frame:Option<&CurrentFrame>)->Vec<Frontier>{let mut out=vec![Frontier::TerrainHullDomainArbitraryWindow,Frontier::StandardOriginalCallerDomain,Frontier::FoliageOriginalCallerDomain,Frontier::GrassOriginalComputePlacementDomain,Frontier::GrassOriginalVisibilityDomain,Frontier::GrassOriginalLightingGsBridgeDomain,Frontier::NativeSamplerTableUnresolved,Frontier::CurrentSourceLightGridAdmission];if let Some(frame)=frame{for(n,d)in recipe.draws.iter().enumerate(){if d.original_camera!=frame.camera||d.original_pixel_camera!=frame.camera{out.push(Frontier::CurrentFrameBankSetter{draw:n});}}for role in [TargetRole::FoliageAccumulation,TargetRole::FoliageRevealage,TargetRole::GrassIds,TargetRole::GrassUv,TargetRole::GrassNormal]{if !frame.targets.has(role){out.push(Frontier::MissingTarget(role));}}}out}
impl SourceRecipe{pub fn source_frontiers(&self)->Vec<Frontier>{frontiers(self,None)}}
/// Keeps the previous actual view/source/resource owners while a candidate is
/// incomplete. No publication occurs because original stage domains remain HOLD.
pub struct ViewTransition{previous:Option<Arc<BoundWindow>>,candidate:Arc<BoundWindow>}
impl ViewTransition{pub fn begin(previous:Option<Arc<BoundWindow>>,candidate:Arc<BoundWindow>)->Self{Self{previous,candidate}}pub fn retained_previous(&self)->Option<&Arc<BoundWindow>>{self.previous.as_ref()}pub fn try_adopt(&mut self,current:&CurrentFrame)->Result<bool>{let f=&self.candidate.frame;if !Arc::ptr_eq(&f.targets,&current.targets)||f.ordinal!=current.ordinal||f.camera!=current.camera{return Err(bad("stale current-frame/view coverage"));}if !self.candidate.draw_ready()?{return Ok(false);}Err(bad("original source draw/fence/coverage recorder not implemented"))}}
#[cfg(test)]
#[path="map_draw_tests.rs"]
mod tests;
