//! Authored adapter policy. Original and host inputs are supplied at run time and
//! authenticated; none are stored in the repository.
//! Exactly three original background draws under current shared630 ACTIVE19.
//! Source/copy-value checks are separate from the missing physical descriptor join.
use super::{CallerCapability,CallerEvidence,CallerProjectionReport,NullImageFixture,ProjectedOperation,UnreadResource,CALLER_REVISION};
use crate::{Error,Result,SourceIdentity,SourceShader,Stage,PreparedShader,sha256};
use crate::resource_contract::{CallerContract,RegisterClass as C,ResourceContractKind as K,UnreadReason,RESOURCE_REVISION};
use serde_json::{Value,json};
use std::{collections::{BTreeMap,BTreeSet},sync::Arc,io::Read};
use iridia_naga as ir;
use ir::Expression as E;
#[path="background_cpu.rs"]mod cpu;
pub use cpu::{PROFILE,RULE};
fn need(b:bool,s:&str)->Result<()>{if b{Ok(())}else{Err(Error::Unsupported(format!("Background677: {s}")))}}
fn pins()->Result<Value>{crate::private_pins::load(&crate::private_pins::BACKGROUND_PINS)}
fn bytes_pin(b:&[u8],p:&Value)->Result<()>{need(p["bytes"].as_u64()==Some(b.len()as u64)&&p["sha256"]==sha256(b),"actual complete immutable bytes/hash required; labels do not seal")}
fn source(s:&SourceIdentity)->Result<()>{cpu::source(match s.stage{Stage::Vertex=>0,Stage::Fragment=>1,_=>2},&s.path,&s.resource_sha256,s.resource_bytes,s.offset,s.byte_count,&s.dxbc_sha256).map_err(Error::Identity)}

/// Unforgeable source light package. Full records304 is the only t8 owner.
/// Arc clones share all immutable source bytes between the three draws. No
/// deserialize/mutable/alternate64 constructor, transform or regenerated grid.
pub struct BackgroundLights {counts:Arc<[u8]>,indices:Arc<[u8]>,records:Arc<[u8]>}
impl BackgroundLights {
    pub fn t4_counts(&self)->&Arc<[u8]>{&self.counts}
    pub fn t5_indices(&self)->&Arc<[u8]>{&self.indices}
    pub fn t8_records304(&self)->&Arc<[u8]>{&self.records}
    pub fn unit_tail64(&self)->&[u8]{&self.records[240..304]}
    fn recheck(&self)->Result<()>{cpu::lights(&self.counts,&self.indices,&self.records,self.unit_tail64()).map_err(Error::Identity)}
}
/// Caller supplies explicit source identity and the actual immutable bank owner.
/// The factory accepts exactly ordered243/244/245; first two bank byte hashes
/// are equal, so sharing those identical allocations is explicitly permitted.
pub struct BackgroundBankInput {pub source_draw:u32,pub bytes:Arc<[u8]>}
pub struct BackgroundSource {
    contract:Arc<[u8]>,source_bindings:Arc<[u8]>,camera:Arc<[u8]>,
    banks:[Arc<[u8]>;3],backdrop:Arc<[u8]>,lights:Arc<BackgroundLights>,
}
impl BackgroundSource {
    #[allow(clippy::too_many_arguments)]
    pub fn seal(contract:Arc<[u8]>,source_bindings:Arc<[u8]>,banks:[BackgroundBankInput;3],
        camera:Arc<[u8]>,counts:Arc<[u8]>,indices:Arc<[u8]>,records304:Arc<[u8]>,
        separate_unit64:Arc<[u8]>,backdrop:Arc<[u8]>,
        mut open_common_packet:impl FnMut(&str)->Result<Box<dyn Read>>)->Result<Arc<Self>> {
        let p=pins()?;
        bytes_pin(&contract,&p["contract"])?;bytes_pin(&source_bindings,&p["bindings676"])?;
        bytes_pin(&camera,&p["camera"])?;bytes_pin(&backdrop,&p["backdrop"])?;
        for(b,pin)in [&counts,&indices,&records304,&separate_unit64].into_iter().zip(p["lights"].as_array().ok_or_else(||Error::Identity("Background677 light pins".into()))?){bytes_pin(b,pin)?;}
        cpu::lights(&counts,&indices,&records304,&separate_unit64).map_err(Error::Identity)?;
        let c:Value=serde_json::from_slice(&contract)?;let b:Value=serde_json::from_slice(&source_bindings)?;
        need(b["schema"]=="OriginalBackground676-v4-active19"&&b["contract"]["sha256"]==cpu::CONTRACT&&
            b["frame"]["camera"]==c["camera"]&&b["frame"]["consumer_frame"]==1&&b["frame"]["source_particle_frame"]==114&&b["frame"]["seconds_f32_bits"]=="3ff33333","exact current background/camera/frame domain")?;
        let rows=c["environment"]["background"].as_array().ok_or_else(||Error::Identity("Background677 background source rows".into()))?;
        need(rows.len()==3&&b["draws"].as_array().is_some_and(|a|a.len()==3),"exactly three background draws")?;
        for (i,input) in banks.iter().enumerate(){
            let draw=&p["draws"][i];
            cpu::order(i,input.source_draw).map_err(Error::Identity)?;
            need(rows[i]["draw"]==input.source_draw&&rows[i]["bank"]==draw["bank"]&&
                b["draws"][i]["v4_bank"]==draw["bank"]&&b["draws"][i]["source_draw"]==input.source_draw,"original/current background bank/order association")?;
            bytes_pin(&input.bytes,&draw["bank"])?;cpu::bank(&input.bytes).map_err(Error::Identity)?;
            cpu::world_camera(i,&input.bytes,&camera).map_err(Error::Identity)?;
            for(name,stride,count)in [("VB",20,"vertex_count"),("IB",4,"index_count")]{
                let span=&draw[name];let bytes=source_span(&backdrop,span)?;
                need(span["bytes"].as_u64()==draw[count].as_u64().and_then(|n|n.checked_mul(stride)),"exact original geometry extent")?;
                bytes_pin(bytes,span)?;
            }
            cpu::indices(i,source_span(&backdrop,&draw["IB"])?) .map_err(Error::Identity)?;
            // Parse the exact source geometry packet, including each local
            // material record and all mip bytes. No f32 reinterpretation of raw20.
            need(draw["source_geometry_material_sha256"]==sha256(source_span(&backdrop,&draw["source_geometry_material_range"])?),"complete original geometry/material range identity")?;
        }
        // The four common IBL views come from the original scene570 common
        // packet, not an old Standard/438 permit. Stream-authenticate its full
        // immutable bytes while retaining only shared source metadata here.
        use sha2::{Digest,Sha256};let pin=&p["common_packet"];
        let mut reader=open_common_packet(pin["path"].as_str().ok_or_else(||Error::Identity("Background677 common packet path".into()))?)?;
        let mut scratch=vec![0u8;1024*1024];let mut h=Sha256::new();let mut n=0u64;
        loop{let got=reader.read(&mut scratch)?;if got==0{break}n+=got as u64;
            need(n<=pin["bytes"].as_u64().unwrap_or(0),"bounded complete common packet")?;h.update(&scratch[..got]);}
        need(pin["bytes"].as_u64()==Some(n)&&pin["sha256"]==format!("{:x}",h.finalize()),"actual complete common IBL source packet")?;
        let lights=Arc::new(BackgroundLights{counts,indices,records:records304});
        let [a,b,c]=banks;
        Ok(Arc::new(Self{contract,source_bindings,camera,banks:[a.bytes,b.bytes,c.bytes],backdrop,lights}))
    }
    pub fn lights(&self)->&Arc<BackgroundLights>{&self.lights}
    pub fn camera(&self)->&Arc<[u8]>{&self.camera}
    pub fn draw(self:&Arc<Self>,source_draw:u32)->Result<BackgroundDraw>{
        let i=source_draw.checked_sub(243).filter(|n|*n<3).ok_or_else(||Error::Identity("Background677 only243/244/245".into()))?as usize;
        self.recheck(i)?;Ok(BackgroundDraw{owner:self.clone(),index:i})
    }
    fn recheck(&self,index:usize)->Result<()>{
        need(index<3&&self.contract.len()==664269&&self.source_bindings.len()==82820,"same immutable background source domain")?;
        self.lights.recheck()?;cpu::bank(&self.banks[index]).map_err(Error::Identity)?;
        cpu::world_camera(index,&self.banks[index],&self.camera).map_err(Error::Identity)
    }
}
fn source_span<'a>(packet:&'a [u8],v:&Value)->Result<&'a [u8]>{
    let start=v["offset"].as_u64().ok_or_else(||Error::Identity("Background677 source span offset".into()))?;
    let n=v["bytes"].as_u64().ok_or_else(||Error::Identity("Background677 source span length".into()))?;
    let end=start.checked_add(n).filter(|e|*e<=packet.len()as u64).ok_or_else(||Error::Identity("Background677 source span bounds".into()))?;
    Ok(&packet[start as usize..end as usize])
}
/// A sealed selected draw keeps the SAME full19 source package and packet owners
/// alive for actual upload/encoding. Metadata is not an upload permit.
pub struct BackgroundDraw {owner:Arc<BackgroundSource>,index:usize}
impl BackgroundDraw {
    pub fn source_draw(&self)->u32{243+self.index as u32}
    pub fn bank(&self)->&Arc<[u8]>{&self.owner.banks[self.index]}
    pub fn lights(&self)->&Arc<BackgroundLights>{self.owner.lights()}
    pub fn camera(&self)->&Arc<[u8]>{self.owner.camera()}
    pub fn source_descriptor(&self)->Result<Value>{Ok(pins()?["draws"][self.index].clone())}
    pub fn image_sources(&self)->Result<Value>{
        self.owner.recheck(self.index)?;let p=pins()?;
        Ok(json!({"common_packet":p["common_packet"],"common_images_including_undeclared36":p["common_images"],
            "local_packet":p["backdrop"],"local_images":p["draws"][self.index]["local_images"]}))
    }
    pub fn vertex_bytes(&self)->Result<&[u8]>{let p=pins()?;source_span(&self.owner.backdrop,&p["draws"][self.index]["VB"])}
    pub fn index_bytes(&self)->Result<&[u8]>{let p=pins()?;source_span(&self.owner.backdrop,&p["draws"][self.index]["IB"])}
    pub fn physical_callers(&self)->Result<[CallerContract;2]>{
        self.owner.recheck(self.index)?;Ok([physical(false),physical(true)])
    }
    pub fn source_receipt(&self)->Result<Value>{self.owner.recheck(self.index)?;receipt(self.index)}
}
fn receipt(index:usize)->Result<Value>{
    let p=pins()?;need(index<3,"background receipt index")?;
    Ok(json!({"profile":PROFILE,"rule":RULE,"contract":p["contract"],"bindings676":p["bindings676"],"camera":p["camera"],"lights":p["lights"],
        "draw_index":index,"draw":p["draws"][index],"source_pair":p["source_pair"],"source_module":cpu::SHAPE,
        "common_packet":p["common_packet"],"common_images_including_undeclared36":p["common_images"],
        "proof_domain":"source-derived +676 actual copied values; physical per-draw descriptor/resource joins missing",
        "observed_descriptor_join":false,"sampleCompare_results":"unobserved under original guards; no zero-return assumption",
        "grants_current_host_authority":false}))
}
pub struct BackgroundCapability {draw:BackgroundDraw,vertex:SourceIdentity,fragment:SourceIdentity,projection:CallerCapability}
impl BackgroundCapability {
    pub(crate)fn seal(draw:&BackgroundDraw,vs:&SourceShader,ps:&SourceShader)->Result<Self>{
        draw.owner.recheck(draw.index)?;source(vs.identity())?;source(ps.identity())?;
        need(vs.identity().stage==Stage::Vertex&&ps.identity().stage==Stage::Fragment,"exact original background VS/PS roles")?;
        let projection=CallerCapability{evidence:CallerEvidence{revision:CALLER_REVISION.into(),profile:PROFILE.into(),original_dxbc_sha256:cpu::PS.into(),
            fixtures:fixtures(),unit_consumed_t4:None,null_buffers:vec![],grants_current_host_authority:false},water_evidence:None};
        Ok(Self{draw:BackgroundDraw{owner:draw.owner.clone(),index:draw.index},vertex:vs.identity().clone(),fragment:ps.identity().clone(),projection})
    }
    pub(crate)fn projection(&self)->&CallerCapability{&self.projection}
    pub(crate)fn recheck(&self,draw:&BackgroundDraw,vs:&SourceShader,ps:&SourceShader)->Result<()>{
        need(Arc::ptr_eq(&self.draw.owner,&draw.owner)&&self.draw.index==draw.index&&vs.identity()==&self.vertex&&ps.identity()==&self.fragment,"same actual background draw/source owner")?;
        draw.owner.recheck(draw.index)?;evidence(self.projection.evidence())
    }
    pub(crate)fn receipt(&self)->Result<Value>{receipt(self.draw.index)}
}
fn physical(fragment:bool)->CallerContract{
    use crate::resource_contract::{ResourceContract as R,BufferView};
    let group=if fragment{1}else{0};let mut resources=vec![];
    let mut add=|class,s,resource|resources.push(R{class,register:s,space:0,count:1,group,binding:match class{C::ConstantBuffer=>s,C::ShaderResource=>32+s,_=>96+s},resource});
    for s in if fragment{vec![0,1,2,3,4,6,10]}else{vec![0,3]}{add(C::ConstantBuffer,s,K::ConstantBuffer{bound_bytes:1536});}
    if fragment{
        for s in [0,1,3,4,6,7]{add(C::Sampler,s,K::Sampler{comparison:s>=6});}
        for(s,n)in [(4,4),(5,1024)]{add(C::ShaderResource,s,K::StructuredBuffer{stride_bytes:n,view:BufferView{source_first_element:0,source_num_elements:1,source_stride_bytes:n as u64,source_resource_bytes:n as u64}});}
        add(C::ShaderResource,8,K::TypedBuffer{format:"R32G32B32A32_FLOAT".into(),view:BufferView{source_first_element:0,source_num_elements:19,source_stride_bytes:16,source_resource_bytes:304}});
        for s in [10,11,12,30,31,32,33,34,35,37,39,40,41,44,45,46,47,48]{add(C::ShaderResource,s,K::Texture{dimension:match s{33|34=>"cube",45..=48=>"d3",_=>"d2"}.into(),arrayed:matches!(s,39|40),multisampled:false,sample:"float".into()});}
    }CallerContract{revision:RESOURCE_REVISION.into(),resources}
}
fn fixtures()->Vec<NullImageFixture>{cpu::NULLS.into_iter().map(|s|NullImageFixture{
    profile:PROFILE.into(),original_dxbc_sha256:cpu::PS.into(),group:1,binding:32+s,original_register:format!("ps:t{s}"),
    api:"D3D12-descriptor-table-null-SRV".into(),resource_is_null:true,dimension:match s{33=>"TextureCube",39|40=>"Texture2DArray",45..=48=>"Texture3D",_=>"Texture2D"}.into(),
    format:"R32G32B32A32_FLOAT".into(),array_layers:if matches!(s,39|40){1}else{0},mip_levels:1,first_array_slice:0,most_detailed_mip:0,
    shader_component_mapping:5768,plane_slice:0,resource_min_lod_clamp_bits:0,accepted_host_provenance_sha256:cpu::CONTRACT.into(),rule_revision:RULE.into(),
}).collect()}
fn evidence(e:&CallerEvidence)->Result<()>{need(e.revision==CALLER_REVISION&&e.profile==PROFILE&&e.original_dxbc_sha256==cpu::PS&&e.fixtures==fixtures()&&
    e.unit_consumed_t4.is_none()&&e.null_buffers.is_empty()&&!e.grants_current_host_authority,"exact Background630Active19 source-null descriptors; no old capability")}
/// Validate the unchanged physical recipe before projection; afterwards only
/// proved source-null resources and their dead sampler dependencies may omit binds.
pub(crate)fn contract(stage:Stage,c:&CallerContract,projected:bool)->Result<()>{
    let group=match stage{Stage::Vertex=>0,Stage::Fragment=>1,_=>return Err(Error::Identity("Background677 stage".into()))};
    let cb:&[u32]=if group==0{&[0,3]}else{&[0,1,2,3,4,6,10]};
    let sam:&[u32]=if group==0{&[]}else{&[0,1,3,4,6,7]};
    need(c.revision==RESOURCE_REVISION&&c.resources.len()==if group==0{2}else{34},"complete original caller/revision")?;
    let mut keys=BTreeSet::new();
    for r in &c.resources{
        let s=r.register;need(r.group==group&&r.space==0&&r.count==1&&keys.insert((r.class,s)),"whole original caller namespace/uniqueness")?;
        let b=match r.class{C::ConstantBuffer=>Some(s),C::ShaderResource=>s.checked_add(32),C::Sampler=>s.checked_add(96),_=>None}.ok_or_else(||Error::Identity("Background677 namespace".into()))?;
        let null=group==1&&r.class==C::ShaderResource&&cpu::NULLS.contains(&s);
        let dead_sampler=group==1&&r.class==C::Sampler&&[3,4,6,7].contains(&s);
        let valid=if projected&&(null||dead_sampler){
            matches!(&r.resource,K::UnreadDeclaration{reason,..}if *reason==if dead_sampler{UnreadReason::UnusedProjectionDependency}else if matches!(s,41|44){UnreadReason::MatchedNull}else{UnreadReason::UnobservedSourceBranch})
        }else{match &r.resource{
            K::ConstantBuffer{bound_bytes}=>r.class==C::ConstantBuffer&&cb.contains(&s)&&*bound_bytes==1536,
            K::StructuredBuffer{stride_bytes,view}=>group==1&&r.class==C::ShaderResource&&matches!(s,4|5)&&*stride_bytes==if s==4{4}else{1024}&&view.source_first_element==0&&view.source_num_elements==1&&view.source_stride_bytes==u64::from(*stride_bytes)&&view.source_resource_bytes==u64::from(*stride_bytes),
            K::TypedBuffer{format,view}=>group==1&&r.class==C::ShaderResource&&s==8&&format=="R32G32B32A32_FLOAT"&&view.source_first_element==0&&view.source_num_elements==19&&view.source_stride_bytes==16&&view.source_resource_bytes==304,
            K::Texture{dimension,arrayed,multisampled,sample}=>group==1&&r.class==C::ShaderResource&&(null||cpu::PHYSICAL.contains(&s))&&
                dimension==match s{33|34=>"cube",45..=48=>"d3",_=>"d2"}&&*arrayed==matches!(s,39|40)&&!*multisampled&&sample=="float",
            K::Sampler{comparison}=>r.class==C::Sampler&&sam.contains(&s)&&*comparison==(s>=6),_=>false,
        }};
        need(r.binding==b&&valid,"original physical caller changed; no substituted view/light/texture")?;
    }Ok(())
}
pub(crate)fn apply(p:&mut iridia::Program,cap:&CallerCapability)->Result<CallerProjectionReport>{
    evidence(cap.evidence())?;
    need(p.stage==iridia::Stage::Pixel&&p.provenance.source_hash.as_deref()==Some(format!("sha256:{}",cpu::PS).as_str()),"original three-background PS provenance")?;
    p.precision.validate(&p.module,p.provenance.source_hash.as_deref()).map_err(Error::Unsupported)?;
    // Exact immutable631 bound lift: seals every store, bit extraction, sampler,
    // branch, loop entry/break, guard Emit and nonnull arithmetic/declaration.
    // If a consumed compiler/lifter changes this shape, refuse and obtain new
    // immutable source proof; never drop this check to make preparation succeed.
    need(iridia::precision::module_identity(&p.module)==cpu::SHAPE&&p.module.functions.is_empty()&&p.module.entry_points.len()==1&&p.interface.resources.len()==34,"exact original bound source execution/declaration shape")?;
    let mut globals=BTreeMap::new();let mut declarations=BTreeMap::new();
    for r in &p.interface.resources{if let Some(d)=r.provenance.d3d{if d.class==iridia::D3dClass::ShaderResource&&cpu::NULLS.contains(&d.register){
        need(d.space==0&&r.count==1,"original null declaration namespace")?;
        let g=p.global(r.id).ok_or_else(||Error::Identity("Background677 source global".into()))?;
        super::validate_image_declaration(p,g,d.register,PROFILE).map_err(Error::Unsupported)?;
        globals.insert(g,d.register);declarations.insert(d.register,(r.id,crate::resource_contract::source_declaration_sha256(r).map_err(Error::Unsupported)?));
    }}}
    need(declarations.len()==12,"complete original null image declarations")?;
    let f=&p.module.entry_points[0].function;let mut types=ir::front::Typifier::new();let ctx=ir::proc::ResolveContext::with_locals(&p.module,&f.local_variables,&f.arguments);
    let mut next=p.clone();let mut operations=vec![];let mut counts=BTreeMap::<u32,[usize;3]>::new();let mut zeros=BTreeSet::new();
    for(h,e)in f.expressions.iter(){
        let E::ImageSample{image,level,depth_ref,gather,..}=e else{continue};let E::GlobalVariable(g)=f.expressions[*image]else{continue};let Some(&slot)=globals.get(&g)else{continue};
        need(gather.is_none(),"unreviewed original NULL gather")?;
        let(kind,k)=match level{ir::SampleLevel::Gradient{..}if depth_ref.is_none()=>("gradient",2),ir::SampleLevel::Exact(_)if depth_ref.is_none()=>("exact",0),ir::SampleLevel::Zero if depth_ref.is_some()=>("comparison-zero",1),_=>return Err(Error::Unsupported("Background677 exact source operation family".into()))};
        let semantics=cpu::operation(slot,kind).map_err(Error::Unsupported)?;counts.entry(slot).or_default()[k]+=1;
        types.grow(h,&f.expressions,&ctx).map_err(|e|Error::Unsupported(e.to_string()))?;let inner=types.get(h,&p.module.types);
        let ty=next.module.types.insert(ir::Type{name:None,inner:inner.clone()},ir::Span::UNDEFINED);
        next.module.entry_points[0].function.expressions[h]=E::ZeroValue(ty);zeros.insert(h.index());
        operations.push(ProjectedOperation{function:p.module.entry_points[0].name.clone(),expression:h.index(),source_register:slot,source_kind:kind.into(),result_type:format!("{inner:?}"),source_result_semantics:semantics.into()});
    }
    for slot in cpu::NULLS{need(counts.get(&slot).copied()==cpu::operation_counts(slot),"exact source NULL operation counts")?;}
    super::constant_scopes(&mut next.module.entry_points[0].function.body,&zeros);
    next.precision=p.precision.unchanged_arithmetic(&p.module,&next.module,iridia::precision::TransformKind::CallerNull).map_err(Error::Unsupported)?;
    next.validate().map_err(|e|Error::Validation(format!("Background677 projected source: {e:?}")))?;
    let unread=next.unread_resources().map_err(|e|Error::Validation(e.to_string()))?;
    let mut resources=vec![];
    for(slot,(id,sha))in declarations{need(unread.contains(&id),"source null declaration remains read; no omission")?;
        resources.push(UnreadResource{resource_id:id.0,register:slot,original_resource_sha256:sha,reason:if matches!(slot,41|44){"MatchedNull"}else{"UnobservedSourceBranch"}.into()});}
    *p=next;Ok(CallerProjectionReport{revision:CALLER_REVISION.into(),evidence:cap.evidence().clone(),operations,unread_resources:resources,dead_guard_emits:vec![],unchanged_control_flow:true,unchanged_global_declarations:true,complete_resource_projection:true,grants_current_host_authority:false})
}
pub(crate)fn cached(p:&PreparedShader)->Result<()>{
    if p.caller_contract()["profile"]!=PROFILE{return need(p.caller_contract()["background677"].is_null(),"Standard receipt on another profile");}
    source(&p.identity().source)?;
    let index=p.caller_contract()["background677"]["draw_index"].as_u64().filter(|n|*n<3).ok_or_else(||Error::Identity("Background677 cached draw".into()))?as usize;
    need(p.caller_contract()["background677"]==receipt(index)?&&p.identity().passes.get(RULE)==Some(&1)&&p.payload().kind()=="controlled-spirv104"&&p.payload().source_sha256()==Some(p.identity().source.dxbc_sha256.as_str())&&p.manifest()["draw"].is_null(),"controlled source/provenance/caller cache identity")?;
    contract(p.stage(),&p.resource_contract()?,p.stage()==Stage::Fragment)?;
    if p.stage()==Stage::Fragment{
        let report:CallerProjectionReport=serde_json::from_value(p.manifest()["caller_projection"].clone())?;evidence(&report.evidence)?;
        let mut counts=BTreeMap::<u32,[usize;3]>::new();let mut seen=BTreeSet::new();
        for op in &report.operations{let semantics=cpu::operation(op.source_register,&op.source_kind).map_err(Error::Identity)?;
            need(op.source_result_semantics==semantics&&seen.insert((&op.function,op.expression)),"cached source operation/semantics coverage")?;
            let k=match op.source_kind.as_str(){"exact"=>0,"comparison-zero"=>1,"gradient"=>2,_=>return Err(Error::Identity("Background677 operation".into()))};counts.entry(op.source_register).or_default()[k]+=1;}
        for slot in cpu::NULLS{need(counts.get(&slot).copied()==cpu::operation_counts(slot),"cached exact source operation counts")?;}
        need(report.unread_resources.len()==12&&report.unread_resources.iter().all(|r|cpu::NULLS.contains(&r.register)&&r.reason==if matches!(r.register,41|44){"MatchedNull"}else{"UnobservedSourceBranch"}),"cached source-null declaration coverage/reasons")?;
    }Ok(())
}


#[cfg(test)]mod tests{
    use super::*;
    fn read(p:&Value)->Arc<[u8]>{Arc::from(std::fs::read(p["path"].as_str().unwrap()).unwrap())}
    fn banks(p:&Value)->[BackgroundBankInput;3]{std::array::from_fn(|i|BackgroundBankInput{source_draw:243+i as u32,bytes:read(&p["draws"][i]["bank"])})}
    #[test]fn physical_full_view_and_new_profile_cannot_relabel_old_permits(){
        contract(Stage::Vertex,&physical(false),false).unwrap();let good=physical(true);contract(Stage::Fragment,&good,false).unwrap();
        assert!(CallerCapability::seal(PROFILE,fixtures(),None).is_err());
        for(n,bytes)in [(4,64),(10,160),(22,352)]{
            let mut bad=good.clone();let r=bad.resources.iter_mut().find(|r|r.class==C::ShaderResource&&r.register==8).unwrap();
            if let K::TypedBuffer{view,..}=&mut r.resource{view.source_num_elements=n;view.source_resource_bytes=bytes;}
            assert!(contract(Stage::Fragment,&bad,false).is_err());
        }
        let mut bad=good;let r=bad.resources.iter_mut().find(|r|r.class==C::ShaderResource&&r.register==30).unwrap();
        if let K::Texture{arrayed,..}=&mut r.resource{*arrayed=true;}assert!(contract(Stage::Fragment,&bad,false).is_err());
    }
    #[test]#[ignore="requires the local pin manifest; see private_pins::PRIVATE_PINS_ENV"]
    fn receipt_binds_three_backgrounds_and_preserves_missing_descriptor_boundary(){
        assert_ne!(receipt(0).unwrap(),receipt(1).unwrap());assert_ne!(receipt(0).unwrap(),receipt(2).unwrap());assert!(receipt(3).is_err());
        let r=receipt(0).unwrap();assert_eq!(r["observed_descriptor_join"],false);assert_eq!(r["grants_current_host_authority"],false);
        assert!(bytes_pin(cpu::CONTRACT.as_bytes(),&pins().unwrap()["contract"]).is_err());
    }
    #[test]fn evidence_refuses_relabelled_profile_or_old_provenance(){
        let e=CallerEvidence{revision:CALLER_REVISION.into(),profile:PROFILE.into(),original_dxbc_sha256:cpu::PS.into(),fixtures:fixtures(),unit_consumed_t4:None,null_buffers:vec![],grants_current_host_authority:false};
        evidence(&e).unwrap();let mut bad=e.clone();bad.profile="original-standard630-flag2-live19-668-v1".into();assert!(evidence(&bad).is_err());
        let mut bad=e;bad.fixtures[0].accepted_host_provenance_sha256="old438-inactive64".into();assert!(evidence(&bad).is_err());
    }
    #[test]#[ignore="actual immutable676 source files; source-only677"]
    fn actual_factory_wrong_light_bank_camera_order_refusals_before_common_reader(){
        let p=pins().unwrap();let mut wrong=banks(&p);wrong[0].source_draw=244;
        let make=|b:[BackgroundBankInput;3],camera:Arc<[u8]>,counts:Arc<[u8]>,records:Arc<[u8]>|BackgroundSource::seal(
            read(&p["contract"]),read(&p["bindings676"]),b,camera,counts,read(&p["lights"][1]),records,read(&p["lights"][3]),read(&p["backdrop"]),
            |_|panic!("invalid source must refuse before common packet reader"));
        assert!(make(wrong,read(&p["camera"]),read(&p["lights"][0]),read(&p["lights"][2])).is_err());
        assert!(make(banks(&p),read(&p["camera"]),read(&p["lights"][0]),read(&p["lights"][3])).is_err()); // unit64 != t8
        assert!(make(banks(&p),read(&p["camera"]),Arc::from([0u8,0,0,1]),read(&p["lights"][2])).is_err());
        let mut bad=read(&p["camera"]).to_vec();bad[127]^=1;
        assert!(make(banks(&p),bad.into(),read(&p["lights"][0]),read(&p["lights"][2])).is_err());
        let mut b=banks(&p);let mut v=b[0].bytes.to_vec();v[16*1536+320..16*1536+324].fill(0);b[0].bytes=v.into();
        assert!(make(b,read(&p["camera"]),read(&p["lights"][0]),read(&p["lights"][2])).is_err());
    }
    #[test]#[ignore="root667 actual factory/original-pair/SDK consumed graph; not executed677"]
    fn actual_owner_accessors_source_pair_and_cross_profile_cache_refusals(){
        let p=pins().unwrap();let owner=BackgroundSource::seal(read(&p["contract"]),read(&p["bindings676"]),banks(&p),read(&p["camera"]),
            read(&p["lights"][0]),read(&p["lights"][1]),read(&p["lights"][2]),read(&p["lights"][3]),read(&p["backdrop"]),
            |name|Ok(Box::new(std::fs::File::open(name)?)as Box<dyn Read>)).unwrap();
        let a=owner.draw(243).unwrap();let b=owner.draw(244).unwrap();let c=owner.draw(245).unwrap();
        assert!(Arc::ptr_eq(a.lights(),b.lights())&&Arc::ptr_eq(b.lights(),c.lights()));assert_eq!(a.lights().t8_records304().len(),304);
        assert_eq!(a.lights().unit_tail64(),&a.lights().t8_records304()[240..]);assert!(owner.draw(242).is_err()&&owner.draw(246).is_err());
        assert_eq!(a.vertex_bytes().unwrap().len(),99*20);assert_eq!(c.index_bytes().unwrap().len(),8415*4);
        let root=std::path::PathBuf::from(std::env::var("BACKGROUND_ORIGINAL_SOURCE_ROOT").unwrap());
        let shaders=p["source_pair"].as_array().unwrap().iter().map(|s|{let id:SourceIdentity=serde_json::from_value(s.clone()).unwrap();crate::extract_original(&id,|path|Ok(std::fs::read(root.join(path))?)).unwrap()}).collect::<Vec<_>>();
        let draw=crate::stage_link::DrawContract{revision:crate::stage_link::DRAW_REVISION.into(),topology:"triangle-list".into(),base_group:0,base_binding:127};
        let target=crate::TargetContract{revision:"d2r-iridia50-target-v1".into(),backend:"dx12".into(),max_bind_groups:2,max_bindings_per_bind_group:128,max_uniform_buffer_binding_size:1536,max_storage_buffer_binding_size:1024,compute:None};
        let pair=crate::prepare_active_background_graphics(&a,&shaders[0],&shaders[1],&draw,&target).unwrap();
        pair.validate_for_profile(PROFILE,shaders[0].identity(),shaders[1].identity()).unwrap();
        let mut bad=serde_json::to_value(&pair.fragment).unwrap();bad["caller_contract"]["profile"]=json!("original-standard630-flag2-live19-668-v1");
        let bad:PreparedShader=serde_json::from_value(bad).unwrap();assert!(cached(&bad).is_err());
        let mut bad=serde_json::to_value(&pair.fragment).unwrap();bad["caller_contract"]["background677"]["camera"]["sha256"]=json!("foreign");
        let bad:PreparedShader=serde_json::from_value(bad).unwrap();assert!(cached(&bad).is_err());
        let mut bad=pair;let mut value=serde_json::to_value(&bad.fragment).unwrap();value["caller_contract"]["background677"]=receipt(1).unwrap();
        bad.fragment=serde_json::from_value(value).unwrap();assert!(bad.validate_artifact().is_err());
    }
}
