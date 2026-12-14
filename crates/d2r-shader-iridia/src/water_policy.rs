//! Authored adapter policy. Original and host inputs are supplied at run time and
//! authenticated; none are stored in the repository.
//! Exact shared630 compile-time Water admission. Never a current-frame permit.
use super::{CallerCapability, CallerEvidence, NullImageFixture, CALLER_REVISION};
use crate::{Error, Result, SourceIdentity, Stage, PreparedShader};
use crate::resource_contract::{CallerContract, RegisterClass as C, ResourceContractKind as K, RESOURCE_REVISION};
use serde_json::{json, Value};
#[path="water_policy_cpu.rs"] mod cpu;
pub use cpu::{PROFILE, RULE, CONTRACT};

/// Sealed only after hashing the actual borrowed source contract/header/bank and
/// current630 light exports. It cannot be deserialized or made from a SHA label.
/// The host renderer owns the upload; this capability only authenticates this
/// immutable compile-time domain, never GPU residency.
#[derive(Clone)]
pub struct WaterSource { evidence: Value }
impl WaterSource {
    #[allow(clippy::too_many_arguments)]
    pub fn seal(contract: &[u8], original_null_source: &[u8], bank: &[u8],
        counts: &[u8], indices: &[u8], records: &[u8], unit: &[u8]) -> Result<Self> {
        let bytes=[contract,original_null_source,bank,counts,indices,records,unit];
        let hashes=bytes.map(crate::sha256);
        let pins=std::array::from_fn(|i|cpu::Pin{bytes:bytes[i].len(),sha:&hashes[i]});
        cpu::inputs(&pins).map_err(Error::Identity)?;
        cpu::grid(counts,indices,records,unit).map_err(Error::Identity)?;
        // The entire pinned contract authenticates all original texture metadata,
        // including undeclared t35/t36; do not infer an image from its absence.
        Ok(Self{evidence:receipt()})
    }
    pub fn evidence(&self) -> &Value { &self.evidence }
}
fn receipt() -> Value {
    json!({"revision":RULE,"profile":PROFILE,"shared630_contract_sha256":CONTRACT,
        "inputs":cpu::INPUTS.map(|(bytes,sha)|json!({"bytes":bytes,"sha256":sha})),
        "original_vertex_sha256":cpu::VS,"original_fragment_sha256":cpu::PS,
        "source_null_image_slots":cpu::NULLS,"light_view":[0,19,16,304],
        "original_grid":"one cell; packed01000140;0,3,6,9,12,15 then zero;5point/1unit",
        "t35_t36":"not declared by selected original PS; full source mip custody remains Water645 obligation",
        "grants_current_host_authority":false})
}
fn fixtures() -> Vec<NullImageFixture> {
    cpu::NULLS.into_iter().map(|s|NullImageFixture{
        profile:PROFILE.into(),original_dxbc_sha256:cpu::PS.into(),group:1,binding:32+s,
        original_register:format!("ps:t{s}"),api:"D3D12-descriptor-table-null-SRV".into(),resource_is_null:true,
        dimension:match s{33=>"TextureCube",39|40=>"Texture2DArray",44=>"Texture2D",_=>"Texture3D"}.into(),
        format:"R32G32B32A32_FLOAT".into(),array_layers:if matches!(s,39|40){1}else{0},mip_levels:1,
        first_array_slice:0,most_detailed_mip:0,shader_component_mapping:5768,plane_slice:0,resource_min_lod_clamp_bits:0,
        accepted_host_provenance_sha256:CONTRACT.into(),rule_revision:RULE.into(),
    }).collect()
}
impl CallerCapability {
    pub fn seal_water(source: &WaterSource) -> Result<Self> {
        if source.evidence!=receipt(){return Err(Error::Identity("Water649 sealed source differs".into()));}
        let images=fixtures();
        for f in &images {super::validate_fixture(PROFILE,cpu::PS,f).map_err(Error::Identity)?;}
        Ok(Self{evidence:CallerEvidence{revision:CALLER_REVISION.into(),profile:PROFILE.into(),
            original_dxbc_sha256:cpu::PS.into(),fixtures:images,unit_consumed_t4:None,
            null_buffers:vec![],grants_current_host_authority:false},water_evidence:Some(source.clone())})
    }
}
pub(crate) fn check_cap(cap: &CallerCapability) -> Result<&Value> {
    let source=cap.water_evidence.as_ref().ok_or_else(||Error::Identity("Water649 requires actual shared630 source seal".into()))?;
    check_evidence(&cap.evidence)?;
    if source.evidence!=receipt(){return Err(Error::Identity("Water649 source provenance receipt differs".into()));}
    Ok(&source.evidence)
}
fn check_evidence(e: &CallerEvidence) -> Result<()> {
    let slots=e.fixtures.iter().map(|f|f.binding.checked_sub(32).ok_or_else(||Error::Identity("Water649 null namespace".into()))).collect::<Result<Vec<_>>>()?;
    cpu::null_slots(&slots).map_err(Error::Identity)?;
    if e.revision!=CALLER_REVISION||e.profile!=PROFILE||e.original_dxbc_sha256!=cpu::PS||
        e.fixtures!=fixtures()||e.unit_consumed_t4.is_some()||!e.null_buffers.is_empty()||e.grants_current_host_authority {
        return Err(Error::Identity("Water649 exact source-null images required; live lights/t43 cannot project".into()));
    }
    Ok(())
}
pub(crate) fn check_source(s: &SourceIdentity) -> Result<()> {
    let stage=match s.stage{Stage::Vertex=>0,Stage::Fragment=>1,_=>2};
    cpu::stage_source(stage,&s.path,&s.resource_sha256,s.resource_bytes,s.offset,s.byte_count,&s.dxbc_sha256).map_err(Error::Identity)
}
/// Whole original declaration join. No extra/missing rows or typed/null buffers.
/// Projection may omit ONLY the eight images and their unused sampler dependencies.
pub(crate) fn check_contract(stage: Stage, c: &CallerContract, projected: bool) -> Result<()> {
    let group=match stage{Stage::Vertex=>0,Stage::Fragment=>1,_=>return Err(Error::Identity("Water649 caller stage".into()))};
    let cb: &[u32]=if group==0{&[0,3,4,10]}else{&[0,1,2,3,4,6,10]};
    let tex: &[u32]=if group==0{&[10,11]}else{&[10,11,12,13,33,34,37,38,39,40,43,44,45,46,47,48]};
    let sam: &[u32]=if group==0{&[0,3]}else{&[0,1,3,4,6,7]};
    let expected=cb.len()+tex.len()+sam.len()+if group==1{3}else{0};
    if c.revision!=RESOURCE_REVISION||c.resources.len()!=expected{return Err(Error::Identity("Water649 whole source caller row count/revision".into()));}
    let mut keys=std::collections::BTreeSet::new();
    for r in &c.resources {
        let s=r.register;
        if r.space!=0||r.count!=1||r.group!=group||!keys.insert((r.class,s)) {
            return Err(Error::Identity("Water649 caller source namespace/duplicate".into()));
        }
        let binding=match r.class{C::ConstantBuffer=>Some(s),C::ShaderResource=>s.checked_add(32),C::Sampler=>s.checked_add(128),_=>None}
            .ok_or_else(||Error::Identity("Water649 invalid caller binding namespace".into()))?;
        let null=group==1&&projected&&r.class==C::ShaderResource&&cpu::NULLS.contains(&s);
        let unused_sampler=group==1&&projected&&r.class==C::Sampler&&[4,6,7].contains(&s);
        let valid=if null||unused_sampler {
            // Existing projection independently proves the source declaration
            // digest and entrypoint unreadness; this gate does not replace it.
            matches!(&r.resource,K::UnreadDeclaration{reason,..} if *reason==if null{crate::resource_contract::UnreadReason::MatchedNull}else{crate::resource_contract::UnreadReason::UnusedProjectionDependency})
        } else {match &r.resource {
            K::ConstantBuffer{bound_bytes}=>r.class==C::ConstantBuffer&&cb.contains(&s)&&*bound_bytes==1536,
            K::Texture{dimension,arrayed,multisampled,sample}=>r.class==C::ShaderResource&&tex.contains(&s)&&
                dimension==match s{33|34=>"cube",45..=48=>"d3",_=>"d2"}&&*arrayed==matches!(s,39|40)&&!*multisampled&&sample=="float",
            K::Sampler{comparison}=>r.class==C::Sampler&&sam.contains(&s)&&*comparison==(s>=6),
            K::StructuredBuffer{stride_bytes,view}=>group==1&&r.class==C::ShaderResource&&[4,5].contains(&s)&&
                *stride_bytes==if s==4{4}else{1024}&&view.source_first_element==0&&view.source_num_elements==1&&
                view.source_stride_bytes==u64::from(*stride_bytes)&&view.source_resource_bytes==u64::from(*stride_bytes),
            K::TypedBuffer{format,view}=>group==1&&r.class==C::ShaderResource&&s==8&&format=="R32G32B32A32_FLOAT"&&
                view.source_first_element==0&&view.source_num_elements==19&&view.source_stride_bytes==16&&view.source_resource_bytes==304,
            _=>false,
        }};
        if r.binding!=binding||!valid{return Err(Error::Identity(format!("Water649 exact caller row differs {group}/{s}")));}
    }
    Ok(())
}
/// Cache evidence is consistency data. It cannot recreate WaterSource or
/// authorize runtime payload upload; consumers retain/reseal the actual source.
pub(crate) fn check_cached_stage(p: &PreparedShader) -> Result<()> {
    if p.caller_contract()["profile"]!=PROFILE {
        if !p.caller_contract()["water649"].is_null(){return Err(Error::Identity("Water649 receipt on another profile".into()));}
        return Ok(());
    }
    check_source(&p.identity().source)?;
    if p.caller_contract()["water649"]!=receipt()||p.payload().kind()!="controlled-spirv104"||
        p.payload().source_sha256()!=Some(p.identity().source.dxbc_sha256.as_str())||p.manifest()["draw"]!=Value::Null {
        return Err(Error::Identity("Water649 controlled source/provenance/draw cache gate".into()));
    }
    check_contract(p.stage(),&p.resource_contract()?,p.stage()==Stage::Fragment)?;
    if p.stage()==Stage::Fragment {
        let r: super::CallerProjectionReport=serde_json::from_value(p.manifest()["caller_projection"].clone())?;
        check_evidence(&r.evidence)?;
        if r.unread_resources.iter().any(|r|!cpu::NULLS.contains(&r.register))||
            r.operations.iter().any(|r|!cpu::NULLS.contains(&r.source_register)) {
            return Err(Error::Identity("Water649 projection outside exact source-null images".into()));
        }
        let unique=r.operations.iter().map(|o|(&o.function,o.expression)).collect::<std::collections::BTreeSet<_>>();
        if unique.len()!=r.operations.len(){return Err(Error::Identity("Water649 duplicate projected operation".into()));}
        for slot in cpu::NULLS {
            let mut actual=[0usize;3];
            for op in r.operations.iter().filter(|o|o.source_register==slot) {
                if op.source_result_semantics!="DefinedMatchedNullZero" {
                    return Err(Error::Identity("Water649 source-null result semantics differ".into()));
                }
                actual[0]+=1;
                actual[match op.source_kind.as_str(){"exact"=>1,"comparison-zero"=>2,_=>return Err(Error::Identity("Water649 unreviewed source operation".into()))}]+=1;
            }
            let expected=match slot{39=>[50,10,40],33|40=>[4,0,4],_=>[1,1,0]};
            if actual!=expected{return Err(Error::Identity(format!("Water649 original operation coverage differs t{slot}")));}
        }
    }
    Ok(())
}

#[cfg(test)]mod tests {
    use super::*;
    #[test]
    #[ignore="requires immutable shared630-v4 exports and source45 header; CPU only"]
    fn actual_source_factory_refuses_payload_and_provenance_mutations(){
        let root=std::path::PathBuf::from(std::env::var("WATER_REPO").unwrap());
        let contract=std::fs::read(std::env::var("WATER_CONTRACT").unwrap()).unwrap();
        let v:Value=serde_json::from_slice(&contract).unwrap();
        let read=|pin:&Value|std::fs::read(pin["path"].as_str().unwrap()).unwrap();
        let header=std::fs::read(root.join("artifacts/developer-update43/bank45/native/src/source_water45.h")).unwrap();
        let bank=read(&v["environment"]["water"]["bank"]);
        let counts=read(&v["lights"]["counts"]);let indices=read(&v["lights"]["indices"]);
        let records=read(&v["lights"]["records"]);let unit=read(&v["lights"]["unit_view"]);
        let seal=|c:&[u8],h:&[u8],b:&[u8],t4:&[u8],t5:&[u8],t8:&[u8]|WaterSource::seal(c,h,b,t4,t5,t8,&unit);
        let source=seal(&contract,&header,&bank,&counts,&indices,&records).unwrap();
        check_cap(&CallerCapability::seal_water(&source).unwrap()).unwrap();
        let mut wrong=records.clone();wrong[16]^=1;
        assert!(seal(&contract,&header,&bank,&counts,&indices,&wrong).is_err());
        assert!(seal(&contract,&header,&bank,&counts,&indices,&[0;352]).is_err());
        let mut wrong=bank.clone();wrong[14*1536+4*1536+4]^=1;
        assert!(seal(&contract,&header,&wrong,&counts,&indices,&records).is_err());
        assert!(seal(CONTRACT.as_bytes(),&header,&bank,&counts,&indices,&records).is_err());
        assert!(seal(&contract,b"source45-label",&bank,&counts,&indices,&records).is_err());
    }
    #[test]fn generic_seal_cannot_mint_new_profile_or_relabel_old_cap(){
        assert!(CallerCapability::seal(PROFILE,fixtures(),None).is_err());
        let cap=CallerCapability::seal_water(&WaterSource{evidence:receipt()}).unwrap();
        check_cap(&cap).unwrap();
        let mut wrong=cap;wrong.water_evidence=None;assert!(check_cap(&wrong).is_err());
    }
    #[test]fn exact_fixtures_and_wrong_slot_stage_source_provenance_refuse(){
        let cap=CallerCapability::seal_water(&WaterSource{evidence:receipt()}).unwrap();
        for (key,value) in [("binding",json!(75)),("group",json!(0)),("original_dxbc_sha256",json!(cpu::VS)),
            ("accepted_host_provenance_sha256",json!("ee52435be416bc59f13402d3f2da3d203f84756eb36a5330e3240c8e645c4795")),
            ("dimension",json!("Texture2D")),("resource_is_null",json!(false))] {
            let mut e=cap.evidence.clone();let mut v=serde_json::to_value(&e.fixtures[0]).unwrap();v[key]=value;
            e.fixtures[0]=serde_json::from_value(v).unwrap();assert!(check_evidence(&e).is_err(),"{key}");
        }
    }
    #[test]fn old_original_and_mixed_null_policies_keep_separate_provenance(){
        for (p,hash,rule) in [
            ("original-water0-v1","b3838a1c7e6e2e87af56c7b0fc27feba7c058df29b2961903e29afdeed7d6f55","source-water45-explicit-null-lightviews-v1"),
            ("original-water0-source45-grid26-mixed160-v1","ee52435be416bc59f13402d3f2da3d203f84756eb36a5330e3240c8e645c4795","source-water45-controlled-waypoint-unit-mixed160-null-view-v1")
        ] {
            let mut f=fixtures();for f in &mut f{f.profile=p.into();f.accepted_host_provenance_sha256=hash.into();f.rule_revision=rule.into();}
            let cap=CallerCapability::seal(p,f,None).unwrap();assert!(cap.water_evidence.is_none());assert!(check_cap(&cap).is_err());
        }
    }
    #[test]fn physical_t8_refuses_old_record_counts_and_wrong_binding(){
        use crate::resource_contract::{ResourceContract as R,BufferView};
        // Derive a complete physical caller from the same immutable645 contract.
        let c=physical_test_caller();check_contract(Stage::Fragment,&c,false).unwrap();
        for n in [10,22] {let mut bad=c.clone();let r=bad.resources.iter_mut().find(|r|r.class==C::ShaderResource&&r.register==8).unwrap();
            r.resource=K::TypedBuffer{format:"R32G32B32A32_FLOAT".into(),view:BufferView{source_first_element:0,source_num_elements:n,source_stride_bytes:16,source_resource_bytes:n*16}};
            assert!(check_contract(Stage::Fragment,&bad,false).is_err());}
        let mut bad=c.clone();bad.resources.iter_mut().find(|r|r.class==C::ShaderResource&&r.register==8).unwrap().binding=41;
        assert!(check_contract(Stage::Fragment,&bad,false).is_err());
        let mut bad=c;bad.resources.push(R{class:C::ShaderResource,register:35,space:0,count:1,group:1,binding:67,resource:K::Texture{dimension:"d2".into(),arrayed:false,multisampled:false,sample:"float".into()}});
        assert!(check_contract(Stage::Fragment,&bad,false).is_err());
    }
    #[test]
    #[ignore="root647 consumed-target original Water CPU preparation; not executed649"]
    fn actual_pair_projection_and_cache_provenance_refusals(){
        use crate::resource_contract::ResourceContract as R;
        let repo=std::path::PathBuf::from(std::env::var("WATER_REPO").unwrap());
        let contract=std::fs::read(std::env::var("WATER_CONTRACT").unwrap()).unwrap();
        let v:Value=serde_json::from_slice(&contract).unwrap();
        let read=|pin:&Value|std::fs::read(pin["path"].as_str().unwrap()).unwrap();
        let source=WaterSource::seal(&contract,
            &std::fs::read(repo.join("artifacts/developer-update43/bank45/native/src/source_water45.h")).unwrap(),
            &read(&v["environment"]["water"]["bank"]),&read(&v["lights"]["counts"]),
            &read(&v["lights"]["indices"]),&read(&v["lights"]["records"]),&read(&v["lights"]["unit_view"])).unwrap();
        let cap=CallerCapability::seal_water(&source).unwrap();
        let extract=|stage:Stage,path:&str,n,sha:&str|crate::extract_original(&SourceIdentity{
            path:path.into(),resource_sha256:sha.into(),resource_bytes:n,offset:0,byte_count:n,dxbc_sha256:sha.into(),stage,
        },|p|Ok(std::fs::read(repo.join(p))?)).unwrap();
        let vs=extract(Stage::Vertex,"artifacts/synchronous-water/native05/vs_water_v.dxbc",15240,cpu::VS);
        let ps=extract(Stage::Fragment,"artifacts/synchronous-water/native05/ps_water_p.dxbc",52204,cpu::PS);
        let mut resources=vec![];let mut add=|class,s,resource|resources.push(R{class,register:s,space:0,count:1,group:0,binding:match class{C::ConstantBuffer=>s,C::ShaderResource=>32+s,_=>128+s},resource});
        for s in [0,3,4,10]{add(C::ConstantBuffer,s,K::ConstantBuffer{bound_bytes:1536});}
        for s in [10,11]{add(C::ShaderResource,s,K::Texture{dimension:"d2".into(),arrayed:false,multisampled:false,sample:"float".into()});}
        for s in [0,3]{add(C::Sampler,s,K::Sampler{comparison:false});}
        let vertex=CallerContract{revision:RESOURCE_REVISION.into(),resources};
        let physical=physical_test_caller();
        let fragment=crate::projected_caller_contract(&ps,&physical,&cap).unwrap();
        check_contract(Stage::Fragment,&fragment,true).unwrap();
        assert!(crate::projected_caller_contract(&vs,&vertex,&cap).is_err());
        let draw=crate::stage_link::DrawContract{revision:crate::stage_link::DRAW_REVISION.into(),topology:"triangle-list".into(),base_group:0,base_binding:127};
        let target=crate::TargetContract{revision:"d2r-iridia50-target-v1".into(),backend:"dx12".into(),max_bind_groups:2,
            max_bindings_per_bind_group:136,max_uniform_buffer_binding_size:1536,max_storage_buffer_binding_size:1024,compute:None};
        assert!(crate::prepare_graphics_pair(PROFILE,&vs,&ps,&vertex,&fragment,&draw,&target,Some(&cap)).is_err());
        assert!(crate::prepare_controlled_graphics(PROFILE,&vs,&ps,&vertex,&fragment,&draw,&target,None).is_err());
        let pair=crate::prepare_controlled_graphics(PROFILE,&vs,&ps,&vertex,&fragment,&draw,&target,Some(&cap)).unwrap();
        pair.validate_for_profile(PROFILE,vs.identity(),ps.identity()).unwrap();
        for s in [&pair.vertex,&pair.fragment]{check_cached_stage(s).unwrap();}
        let mut bad=serde_json::to_value(&pair.fragment).unwrap();
        bad["caller_contract"]["water649"]["shared630_contract_sha256"]=json!("foreign");
        let bad:PreparedShader=serde_json::from_value(bad).unwrap();
        assert!(check_cached_stage(&bad).is_err()); // independent of checksum refusal
    }
    fn physical_test_caller()->CallerContract {
        use crate::resource_contract::{ResourceContract as R,BufferView};
        let mut resources=vec![];let mut add=|class,s,resource|resources.push(R{class,register:s,space:0,count:1,group:1,binding:match class{C::ConstantBuffer=>s,C::ShaderResource=>32+s,_=>128+s},resource});
        for s in [0,1,2,3,4,6,10]{add(C::ConstantBuffer,s,K::ConstantBuffer{bound_bytes:1536});}
        for s in [10,11,12,13,33,34,37,38,39,40,43,44,45,46,47,48]{add(C::ShaderResource,s,K::Texture{dimension:match s{33|34=>"cube",45..=48=>"d3",_=>"d2"}.into(),arrayed:matches!(s,39|40),multisampled:false,sample:"float".into()});}
        for s in [0,1,3,4,6,7]{add(C::Sampler,s,K::Sampler{comparison:s>=6});}
        for (s,n) in [(4,4),(5,1024)]{add(C::ShaderResource,s,K::StructuredBuffer{stride_bytes:n,view:BufferView{source_first_element:0,source_num_elements:1,source_stride_bytes:n as u64,source_resource_bytes:n as u64}});}
        add(C::ShaderResource,8,K::TypedBuffer{format:"R32G32B32A32_FLOAT".into(),view:BufferView{source_first_element:0,source_num_elements:19,source_stride_bytes:16,source_resource_bytes:304}});
        CallerContract{revision:RESOURCE_REVISION.into(),resources}
    }
}
