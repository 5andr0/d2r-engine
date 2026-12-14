//! Authored adapter policy. Original and host inputs are supplied at run time and
//! authenticated; none are stored in the repository.
//! One exact original Standard pair under immutable shared630 flag2/live19 inputs.
//! No background/UNIT/Water permit, resource substitution or live GPU authority.
use super::{CallerCapability,CallerEvidence,CallerProjectionReport,NullImageFixture,ProjectedOperation,UnreadResource,CALLER_REVISION};
use crate::{Error,Result,SourceIdentity,SourceShader,Stage,PreparedShader};
use crate::resource_contract::{CallerContract,RegisterClass as C,ResourceContractKind as K,UnreadReason,RESOURCE_REVISION};
use serde_json::Value;
use std::{collections::{BTreeMap,BTreeSet},sync::Arc};
use iridia_naga as ir;
use ir::Expression as E;
#[path="standard_cpu.rs"]mod cpu;
pub use cpu::{PROFILE,RULE};
pub(crate) use cpu::{NULLS,PHYSICAL};
fn need(b:bool,s:&str)->Result<()>{if b{Ok(())}else{Err(Error::Unsupported(format!("Standard668: {s}")))}}
fn source(s:&SourceIdentity)->Result<()>{cpu::source(match s.stage{Stage::Vertex=>0,Stage::Fragment=>1,_=>2},&s.path,&s.resource_sha256,s.resource_bytes,s.offset,s.byte_count,&s.dxbc_sha256).map_err(Error::Identity)}

fn fixtures()->Vec<NullImageFixture>{cpu::NULLS.into_iter().map(|s|NullImageFixture{
    profile:PROFILE.into(),original_dxbc_sha256:cpu::PS.into(),group:1,binding:32+s,original_register:format!("ps:t{s}"),
    api:"D3D12-descriptor-table-null-SRV".into(),resource_is_null:true,dimension:match s{33=>"TextureCube",39|40=>"Texture2DArray",45..=48=>"Texture3D",_=>"Texture2D"}.into(),
    format:"R32G32B32A32_FLOAT".into(),array_layers:if matches!(s,39|40){1}else{0},mip_levels:1,first_array_slice:0,most_detailed_mip:0,
    shader_component_mapping:5768,plane_slice:0,resource_min_lod_clamp_bits:0,accepted_host_provenance_sha256:cpu::CONTRACT.into(),rule_revision:RULE.into(),
}).collect()}
fn evidence(e:&CallerEvidence)->Result<()>{need(e.revision==CALLER_REVISION&&e.profile==PROFILE&&e.original_dxbc_sha256==cpu::PS&&e.fixtures==fixtures()&&
    e.unit_consumed_t4.is_none()&&e.null_buffers.is_empty()&&!e.grants_current_host_authority,"exact Standard630 source-null descriptors; no old capability")}
#[cfg(feature = "retained-standard")]
#[path = "standard_source.rs"]
mod standard_source;
#[cfg(feature = "retained-standard")]
pub use standard_source::{StandardCapability, StandardSource};
#[cfg(feature = "retained-standard")]
use standard_source::receipt;
#[cfg(all(test, feature = "retained-standard"))]
use standard_source::{bytes_pin, pins};
/// Without `retained-standard` the Standard668 source types have no values.
#[cfg(not(feature = "retained-standard"))]
pub enum StandardSource {}
#[cfg(not(feature = "retained-standard"))]
pub enum StandardCapability {}
#[cfg(not(feature = "retained-standard"))]
impl StandardCapability {
    pub(crate) fn seal(owner: &Arc<StandardSource>, _: usize, _: &SourceShader, _: &SourceShader) -> Result<Self> { match **owner {} }
    pub(crate) fn projection(&self) -> &CallerCapability { match *self {} }
    pub(crate) fn recheck(&self, _: &Arc<StandardSource>, _: &SourceShader, _: &SourceShader) -> Result<()> { match *self {} }
    pub(crate) fn receipt(&self) -> Result<Value> { match *self {} }
}
#[cfg(not(feature = "retained-standard"))]
fn receipt(_: usize) -> Result<Value> {
    Err(Error::Unsupported("Standard668: not part of this build".into()))
}
/// Validate the unchanged physical recipe before projection; afterwards only
/// proved source-null resources and their dead sampler dependencies may omit binds.
pub(crate)fn contract(stage:Stage,c:&CallerContract,projected:bool)->Result<()>{
    contract_with_shadows(stage,c,projected,false)
}
pub(crate) fn contract_with_shadows(stage: Stage, c: &CallerContract, projected: bool, shadows: bool) -> Result<()> {
    contract_variant(stage, c, projected, shadows, false)
}
/// `decals` = the map decal receiver (`standard_map::DECAL_PROFILE`): on top of the shadow
/// receiver, t30 / t31 / t32 are physical float 2D arrays (their source declaration) instead of typed NULLs.
pub(crate) fn contract_variant(stage: Stage, c: &CallerContract, projected: bool, shadows: bool, decals: bool) -> Result<()> {
    need(shadows || !decals, "the decal receiver is a shadow receiver variant")?;
    let group=match stage{Stage::Vertex=>0,Stage::Fragment=>1,_=>return Err(Error::Identity("Standard668 stage".into()))};
    let cb:&[u32]=if group==0{&[0,3]}else{&[0,1,2,3,4,6,10]};
    let sam:&[u32]=if group==0{&[]}else{&[0,1,3,4,6,7]};
    need(c.revision==RESOURCE_REVISION&&c.resources.len()==if group==0{2}else{34},"complete original caller/revision")?;
    let mut keys=BTreeSet::new();
    for r in &c.resources{
        let s=r.register;need(r.group==group&&r.space==0&&r.count==1&&keys.insert((r.class,s)),"whole original caller namespace/uniqueness")?;
        let b=match r.class{C::ConstantBuffer=>Some(s),C::ShaderResource=>s.checked_add(32),C::Sampler=>s.checked_add(96),_=>None}.ok_or_else(||Error::Identity("Standard668 namespace".into()))?;
        let shadow_image=group==1&&shadows&&r.class==C::ShaderResource&&matches!(s,39|40);
        let decal_image=group==1&&decals&&r.class==C::ShaderResource&&matches!(s,30..=32);
        let null=group==1&&r.class==C::ShaderResource&&cpu::NULLS.contains(&s)&&!shadow_image&&!decal_image;
        let dead_sampler=group==1&&r.class==C::Sampler&&[3,4,6,7].contains(&s)&&!(shadows&&matches!(s,3|6));
        let valid=if projected&&(null||dead_sampler){
            matches!(&r.resource,K::UnreadDeclaration{reason,..}if *reason==if dead_sampler{UnreadReason::UnusedProjectionDependency}else if matches!(s,41|44){UnreadReason::MatchedNull}else{UnreadReason::UnobservedSourceBranch})
        }else{match &r.resource{
            K::ConstantBuffer{bound_bytes}=>r.class==C::ConstantBuffer&&cb.contains(&s)&&*bound_bytes==1536,
            K::StructuredBuffer{stride_bytes,view}=>group==1&&r.class==C::ShaderResource&&matches!(s,4|5)&&*stride_bytes==if s==4{4}else{1024}&&view.source_first_element==0&&view.source_num_elements==1&&view.source_stride_bytes==u64::from(*stride_bytes)&&view.source_resource_bytes==u64::from(*stride_bytes),
            K::TypedBuffer{format,view}=>group==1&&r.class==C::ShaderResource&&s==8&&format=="R32G32B32A32_FLOAT"&&view.source_first_element==0&&view.source_num_elements==19&&view.source_stride_bytes==16&&view.source_resource_bytes==304,
            K::Texture{dimension,arrayed,multisampled,sample}=>group==1&&r.class==C::ShaderResource&&(null||shadow_image||decal_image||cpu::PHYSICAL.contains(&s))&&
                dimension==match s{33|34=>"cube",45..=48=>"d3",_=>"d2"}&&*arrayed==(matches!(s,39|40)||decal_image)&&!*multisampled&&sample==if shadow_image{"depth"}else{"float"},
            K::Sampler{comparison}=>r.class==C::Sampler&&sam.contains(&s)&&*comparison==(s>=6),_=>false,
        }};
        need(r.binding==b&&valid,"original physical caller changed; no substituted view/light/texture")?;
    }Ok(())
}
pub(crate)fn apply(p:&mut iridia::Program,cap:&CallerCapability)->Result<CallerProjectionReport>{
    evidence(cap.evidence())?;
    project(p,cap.evidence(),Shape::Refuse)
}
/// What the projection does when the lifted module identity differs from `cpu::SHAPE`.
/// This authority always refuses; only the separately sealed map authority may warn.
#[derive(Clone,Copy,PartialEq,Eq)]
pub(crate)enum Shape{Refuse,Warn(&'static str)}
/// The Standard630 source-null projection itself (shared by this authority and the separately
/// sealed map authority `standard_map`); the caller has checked its own evidence.
pub(crate)fn project(p:&mut iridia::Program,evidence:&CallerEvidence,shape:Shape)->Result<CallerProjectionReport>{
    project_with_slots(p,evidence,shape,&cpu::NULLS)
}
pub(crate) fn project_with_slots(p: &mut iridia::Program, evidence: &CallerEvidence, shape: Shape, nulls: &[u32]) -> Result<CallerProjectionReport> {
    need(p.stage==iridia::Stage::Pixel&&p.provenance.source_hash.as_deref()==Some(format!("sha256:{}",cpu::PS).as_str()),"original Standard PS provenance")?;
    p.precision.validate(&p.module,p.provenance.source_hash.as_deref()).map_err(Error::Unsupported)?;
    // Exact immutable631 bound lift: seals every store, bit extraction, sampler,
    // branch, loop entry/break, guard Emit and nonnull arithmetic/declaration.
    // If a consumed compiler/lifter changes this shape, refuse and obtain new
    // immutable source proof; never drop this check to make preparation succeed.
    let lifted=iridia::precision::module_identity(&p.module);
    if lifted!=cpu::SHAPE{if let Shape::Warn(who)=shape{eprintln!("{who}: WARNING lifted Standard PS module identity {lifted} differs from the Standard668 shape pin {}; continuing under the map authority (every other check unchanged)",cpu::SHAPE);}}
    need((lifted==cpu::SHAPE||shape!=Shape::Refuse)&&p.module.functions.is_empty()&&p.module.entry_points.len()==1&&p.interface.resources.len()==34,"exact original bound source execution/declaration shape")?;
    let mut globals=BTreeMap::new();let mut declarations=BTreeMap::new();
    for r in &p.interface.resources{if let Some(d)=r.provenance.d3d{if d.class==iridia::D3dClass::ShaderResource&&nulls.contains(&d.register){
        need(d.space==0&&r.count==1,"original null declaration namespace")?;
        let g=p.global(r.id).ok_or_else(||Error::Identity("Standard668 source global".into()))?;
        super::validate_image_declaration(p,g,d.register,PROFILE).map_err(Error::Unsupported)?;
        globals.insert(g,d.register);declarations.insert(d.register,(r.id,crate::resource_contract::source_declaration_sha256(r).map_err(Error::Unsupported)?));
    }}}
    need(declarations.len()==nulls.len(),"complete original null image declarations")?;
    let f=&p.module.entry_points[0].function;let mut types=ir::front::Typifier::new();let ctx=ir::proc::ResolveContext::with_locals(&p.module,&f.local_variables,&f.arguments);
    let mut next=p.clone();let mut operations=vec![];let mut counts=BTreeMap::<u32,[usize;3]>::new();let mut zeros=BTreeSet::new();
    for(h,e)in f.expressions.iter(){
        let E::ImageSample{image,level,depth_ref,gather,..}=e else{continue};let E::GlobalVariable(g)=f.expressions[*image]else{continue};let Some(&slot)=globals.get(&g)else{continue};
        need(gather.is_none(),"unreviewed original NULL gather")?;
        let(kind,k)=match level{ir::SampleLevel::Gradient{..}if depth_ref.is_none()=>("gradient",2),ir::SampleLevel::Exact(_)if depth_ref.is_none()=>("exact",0),ir::SampleLevel::Zero if depth_ref.is_some()=>("comparison-zero",1),_=>return Err(Error::Unsupported("Standard668 exact source operation family".into()))};
        let semantics=cpu::operation(slot,kind).map_err(Error::Unsupported)?;counts.entry(slot).or_default()[k]+=1;
        types.grow(h,&f.expressions,&ctx).map_err(|e|Error::Unsupported(e.to_string()))?;let inner=types.get(h,&p.module.types);
        let ty=next.module.types.insert(ir::Type{name:None,inner:inner.clone()},ir::Span::UNDEFINED);
        next.module.entry_points[0].function.expressions[h]=E::ZeroValue(ty);zeros.insert(h.index());
        operations.push(ProjectedOperation{function:p.module.entry_points[0].name.clone(),expression:h.index(),source_register:slot,source_kind:kind.into(),result_type:format!("{inner:?}"),source_result_semantics:semantics.into()});
    }
    for &slot in nulls {need(counts.get(&slot).copied()==cpu::operation_counts(slot),"exact source NULL operation counts")?;}
    super::constant_scopes(&mut next.module.entry_points[0].function.body,&zeros);
    next.precision=p.precision.unchanged_arithmetic(&p.module,&next.module,iridia::precision::TransformKind::CallerNull).map_err(Error::Unsupported)?;
    next.validate().map_err(|e|Error::Validation(format!("Standard668 projected source: {e:?}")))?;
    let unread=next.unread_resources().map_err(|e|Error::Validation(e.to_string()))?;
    let mut resources=vec![];
    for(slot,(id,sha))in declarations{need(unread.contains(&id),"source null declaration remains read; no omission")?;
        resources.push(UnreadResource{resource_id:id.0,register:slot,original_resource_sha256:sha,reason:if matches!(slot,41|44){"MatchedNull"}else{"UnobservedSourceBranch"}.into()});}
    *p=next;Ok(CallerProjectionReport{revision:CALLER_REVISION.into(),evidence:evidence.clone(),operations,unread_resources:resources,dead_guard_emits:vec![],unchanged_control_flow:true,unchanged_global_declarations:true,complete_resource_projection:true,grants_current_host_authority:false})
}
pub(crate)fn cached(p:&PreparedShader)->Result<()>{
    if p.caller_contract()["profile"]!=PROFILE{return need(p.caller_contract()["standard668"].is_null(),"Standard receipt on another profile");}
    source(&p.identity().source)?;
    let index=p.caller_contract()["standard668"]["draw_index"].as_u64().filter(|n|*n<417).ok_or_else(||Error::Identity("Standard668 cached draw".into()))?as usize;
    need(p.caller_contract()["standard668"]==receipt(index)?&&p.identity().passes.get(RULE)==Some(&1)&&p.payload().kind()=="controlled-spirv104"&&p.payload().source_sha256()==Some(p.identity().source.dxbc_sha256.as_str())&&p.manifest()["draw"].is_null(),"controlled source/provenance/caller cache identity")?;
    contract(p.stage(),&p.resource_contract()?,p.stage()==Stage::Fragment)?;
    if p.stage()==Stage::Fragment{
        let report:CallerProjectionReport=serde_json::from_value(p.manifest()["caller_projection"].clone())?;evidence(&report.evidence)?;
        let mut counts=BTreeMap::<u32,[usize;3]>::new();let mut seen=BTreeSet::new();
        for op in &report.operations{let semantics=cpu::operation(op.source_register,&op.source_kind).map_err(Error::Identity)?;
            need(op.source_result_semantics==semantics&&seen.insert((&op.function,op.expression)),"cached source operation/semantics coverage")?;
            let k=match op.source_kind.as_str(){"exact"=>0,"comparison-zero"=>1,"gradient"=>2,_=>return Err(Error::Identity("Standard668 operation".into()))};counts.entry(op.source_register).or_default()[k]+=1;}
        for slot in cpu::NULLS{need(counts.get(&slot).copied()==cpu::operation_counts(slot),"cached exact source operation counts")?;}
        need(report.unread_resources.len()==12&&report.unread_resources.iter().all(|r|cpu::NULLS.contains(&r.register)&&r.reason==if matches!(r.register,41|44){"MatchedNull"}else{"UnobservedSourceBranch"}),"cached source-null declaration coverage/reasons")?;
    }Ok(())
}

#[cfg(test)]mod tests{
    use super::*;
    fn physical(vertex:bool)->CallerContract{
        use crate::resource_contract::{ResourceContract as R,BufferView};
        let group=if vertex{0}else{1};let mut resources=vec![];
        let mut add=|class,s,resource|resources.push(R{class,register:s,space:0,count:1,group,binding:match class{C::ConstantBuffer=>s,C::ShaderResource=>32+s,_=>96+s},resource});
        for s in if vertex{vec![0,3]}else{vec![0,1,2,3,4,6,10]}{add(C::ConstantBuffer,s,K::ConstantBuffer{bound_bytes:1536});}
        if !vertex{
            for s in [0,1,3,4,6,7]{add(C::Sampler,s,K::Sampler{comparison:s>=6});}
            for(s,n)in [(4,4),(5,1024)]{add(C::ShaderResource,s,K::StructuredBuffer{stride_bytes:n,view:BufferView{source_first_element:0,source_num_elements:1,source_stride_bytes:n as u64,source_resource_bytes:n as u64}});}
            add(C::ShaderResource,8,K::TypedBuffer{format:"R32G32B32A32_FLOAT".into(),view:BufferView{source_first_element:0,source_num_elements:19,source_stride_bytes:16,source_resource_bytes:304}});
            for s in [10,11,12,30,31,32,33,34,35,37,39,40,41,44,45,46,47,48]{add(C::ShaderResource,s,K::Texture{dimension:match s{33|34=>"cube",45..=48=>"d3",_=>"d2"}.into(),arrayed:matches!(s,39|40),multisampled:false,sample:"float".into()});}
        }
        CallerContract{revision:RESOURCE_REVISION.into(),resources}
    }
    #[test]fn source_null_descriptors_refuse_view_slot_and_old_provenance_changes(){
        let good=CallerEvidence{revision:CALLER_REVISION.into(),profile:PROFILE.into(),original_dxbc_sha256:cpu::PS.into(),fixtures:fixtures(),unit_consumed_t4:None,null_buffers:vec![],grants_current_host_authority:false};
        evidence(&good).unwrap();assert!(CallerCapability::seal(PROFILE,fixtures(),None).is_err());
        let mut bad=good.clone();bad.fixtures[0].dimension="Texture2DArray".into();bad.fixtures[0].array_layers=1;assert!(evidence(&bad).is_err());
        let mut bad=good.clone();bad.fixtures[0].accepted_host_provenance_sha256="21007827dddb55b6876967ba355139956ce450442caafe9032451e0f3a0b789f".into();assert!(evidence(&bad).is_err());
        let mut bad=good;bad.fixtures[0].binding=66;assert!(evidence(&bad).is_err()); // live IBL34
    }
    #[test]fn physical_recipe_refuses_retyped_nulls_live_light_or_material_omission(){
        contract(Stage::Vertex,&physical(true),false).unwrap();let good=physical(false);contract(Stage::Fragment,&good,false).unwrap();
        let mut bad=good.clone();let r=bad.resources.iter_mut().find(|r|r.class==C::ShaderResource&&r.register==30).unwrap();
        if let K::Texture{arrayed,..}=&mut r.resource{*arrayed=true;}assert!(contract(Stage::Fragment,&bad,false).is_err());
        let mut bad=good.clone();let r=bad.resources.iter_mut().find(|r|r.class==C::ShaderResource&&r.register==33).unwrap();
        if let K::Texture{sample,..}=&mut r.resource{*sample="depth".into();}assert!(contract(Stage::Fragment,&bad,false).is_err());
        let mut bad=good.clone();let r=bad.resources.iter_mut().find(|r|r.class==C::ShaderResource&&r.register==8).unwrap();
        if let K::TypedBuffer{view,..}=&mut r.resource{view.source_num_elements=22;view.source_resource_bytes=352;}assert!(contract(Stage::Fragment,&bad,false).is_err());
        let mut bad=good;bad.resources.retain(|r|!(r.class==C::ShaderResource&&r.register==35));assert!(contract(Stage::Fragment,&bad,false).is_err());
    }
    /// The decal receiver accepts t30..t32 only as float 2D arrays, and only with the shadow inputs.
    #[test]fn decal_receiver_takes_t30_to_t32_as_float_arrays(){
        let mut decal=physical(false);
        for r in decal.resources.iter_mut(){if let K::Texture{arrayed,sample,..}=&mut r.resource{
            if matches!(r.register,30..=32){*arrayed=true;}if matches!(r.register,39|40){*sample="depth".into();}}}
        contract_variant(Stage::Fragment,&decal,false,true,true).unwrap();
        assert!(contract_variant(Stage::Fragment,&decal,false,true,false).is_err(),"arrayed t30 without the decal profile");
        assert!(contract_variant(Stage::Fragment,&decal,false,false,true).is_err(),"decals without shadows");
        let mut bad=decal.clone();let r=bad.resources.iter_mut().find(|r|r.class==C::ShaderResource&&r.register==31).unwrap();
        if let K::Texture{sample,..}=&mut r.resource{*sample="depth".into();}assert!(contract_variant(Stage::Fragment,&bad,false,true,true).is_err());
        let mut bad=decal;let r=bad.resources.iter_mut().find(|r|r.class==C::ShaderResource&&r.register==32).unwrap();
        if let K::Texture{arrayed,..}=&mut r.resource{*arrayed=false;}assert!(contract_variant(Stage::Fragment,&bad,false,true,true).is_err());
    }
    #[cfg(feature = "retained-standard")]
    #[test]#[ignore="requires the local pin manifest; see private_pins::PRIVATE_PINS_ENV"]
    fn source_labels_cannot_authenticate_actual_contract_or_complete_bank(){
        let p=pins().unwrap();assert!(bytes_pin(cpu::CONTRACT.as_bytes(),&p["contract"]).is_err());
        assert!(bytes_pin(p["draws"][0]["bank"]["sha256"].as_str().unwrap().as_bytes(),&p["draws"][0]["bank"]).is_err());
        assert!(receipt(417).is_err());assert_ne!(receipt(0).unwrap(),receipt(1).unwrap());
    }
    #[cfg(feature = "retained-standard")]
    #[test]
    #[ignore="root667 consumed factory + original Standard pair preparation; not executed668"]
    fn actual_sealed_factory_and_original_pair(){
        use serde_json::json;use std::io::Read;
        let p=pins().unwrap();let read=|pin:&Value|Arc::<[u8]>::from(std::fs::read(pin["path"].as_str().unwrap()).unwrap());
        let banks=p["draws"].as_array().unwrap().iter().map(|r|read(&r["bank"])).collect();
        let owner=StandardSource::seal(read(&p["contract"]),read(&p["closure"]),read(&p["null_header"]),banks,
            read(&p["lights"][0]),read(&p["lights"][1]),read(&p["lights"][2]),read(&p["lights"][3]),
            |name|Ok(Box::new(std::fs::File::open(name)?)as Box<dyn Read>)).unwrap();
        let root=std::path::PathBuf::from(std::env::var("STANDARD_ORIGINAL_SOURCE_ROOT").unwrap());
        let shaders=p["source_pair"].as_array().unwrap().iter().map(|s|{
            let id:SourceIdentity=serde_json::from_value(s.clone()).unwrap();crate::extract_original(&id,|path|Ok(std::fs::read(root.join(path))?)).unwrap()
        }).collect::<Vec<_>>();
        let draw=crate::stage_link::DrawContract{revision:crate::stage_link::DRAW_REVISION.into(),topology:"triangle-list".into(),base_group:0,base_binding:127};
        let target=crate::TargetContract{revision:"d2r-iridia50-target-v1".into(),backend:"dx12".into(),max_bind_groups:2,max_bindings_per_bind_group:128,max_uniform_buffer_binding_size:1536,max_storage_buffer_binding_size:1024,compute:None};
        assert!(crate::prepare_controlled_graphics(PROFILE,&shaders[0],&shaders[1],&physical(true),&physical(false),&draw,&target,None).is_err());
        let pair=crate::prepare_standard_graphics(&owner,0,&shaders[0],&shaders[1],&physical(true),&physical(false),&draw,&target).unwrap();
        pair.validate_for_profile(PROFILE,shaders[0].identity(),shaders[1].identity()).unwrap();cached(&pair.vertex).unwrap();cached(&pair.fragment).unwrap();
        let mut bad=serde_json::to_value(&pair.fragment).unwrap();bad["caller_contract"]["standard668"]["draw"]["resources_sha256"]=json!("foreign");
        let bad:PreparedShader=serde_json::from_value(bad).unwrap();assert!(cached(&bad).is_err());
    }
}
