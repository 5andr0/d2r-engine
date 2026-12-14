//! Standard668 source owner (feature `retained-standard`).
use super::*;
use crate::sha256;
use serde_json::json;
use std::io::Read;

pub(super) fn pins()->Result<Value>{crate::private_pins::load(&crate::private_pins::STANDARD_PINS)}
pub(super) fn bytes_pin(b:&[u8],p:&Value)->Result<()>{need(p["bytes"].as_u64()==Some(b.len()as u64)&&p["sha256"]==sha256(b),"actual complete source bytes/hash required; labels do not seal")}
/// Immutable shared bytes and exact original resource associations. The opener
/// streams each of four COMPLETE original source packets to authenticate material
/// and IBL payload identities without allocating/copying those large resources.
/// This proves compile-time source ownership only, never physical GPU bindings.
pub struct StandardSource {
    contract:Arc<[u8]>,closure:Arc<[u8]>,header:Arc<[u8]>,banks:Vec<Arc<[u8]>>,
    lights:[Arc<[u8]>;4],associations:Vec<Value>,
}
impl StandardSource {
    #[allow(clippy::too_many_arguments)]
    pub fn seal(contract:Arc<[u8]>,closure:Arc<[u8]>,original_source_bank_header:Arc<[u8]>,
        banks:Vec<Arc<[u8]>>,counts:Arc<[u8]>,indices:Arc<[u8]>,records:Arc<[u8]>,unit:Arc<[u8]>,
        mut open_packet:impl FnMut(&str)->Result<Box<dyn Read>>)->Result<Arc<Self>> {
        let pin=pins()?;
        bytes_pin(&contract,&pin["contract"])?;bytes_pin(&closure,&pin["closure"])?;bytes_pin(&original_source_bank_header,&pin["null_header"])?;
        let lights=[counts,indices,records,unit];
        for(b,p)in lights.iter().zip(pin["lights"].as_array().ok_or_else(||Error::Identity("Standard668 light pins".into()))?){bytes_pin(b,p)?;}
        validate_standard_lights(&lights[0],&lights[1],&lights[2],&lights[3]).map_err(Error::Identity)?;
        let c:Value=serde_json::from_slice(&contract)?;let closure_value:Value=serde_json::from_slice(&closure)?;
        let expected=pin["draws"].as_array().ok_or_else(||Error::Identity("Standard668 draw pins".into()))?;
        let rows=c["environment"]["banks"].as_array().ok_or_else(||Error::Identity("Standard668 contract banks".into()))?.iter().filter(|r|r["kind"].as_str().is_some_and(|s|s.starts_with("prop-"))).collect::<Vec<_>>();
        need(rows.len()==417&&banks.len()==417&&expected.len()==417,"complete ordered417 current original banks")?;
        let tables=closure_value["full_terrain_resource_index"].as_array().ok_or_else(||Error::Identity("Standard668 source tables".into()))?;
        need(tables.len()==4,"four exact source tiles")?;
        let mut associations=Vec::new();let mut at=0;
        for table in tables {
            let tex=table["physical_textures"].as_array().ok_or_else(||Error::Identity("Standard668 source textures".into()))?;
            for r in table["original_standard_draws"].as_array().ok_or_else(||Error::Identity("Standard668 Standard rows".into()))? {
                let row=rows.get(at).ok_or_else(||Error::Identity("Standard668 draw overflow".into()))?;
                need(row["tile"]==table["tile"]&&row["source_packet"]==table["packet"]&&row["source_span"]==r["banks"],"original per-tile bank/packet/order join")?;
                need(row["kind"]==format!("prop-{:03}",r["source_order"].as_u64().ok_or_else(||Error::Identity("Standard668 source order".into()))?),"exact original material row order")?;
                bytes_pin(&banks[at],&row["bank"])?;validate_standard_bank(&banks[at]).map_err(Error::Identity)?;
                let mut images=Vec::new();
                for binding in table["common_images"].as_array().ok_or_else(||Error::Identity("Standard668 common images".into()))?.iter().chain(r["images"].as_array().ok_or_else(||Error::Identity("Standard668 material images".into()))?) {
                    let slot=binding["slot"].as_u64().ok_or_else(||Error::Identity("Standard668 image slot".into()))?;
                    need(binding["stage_mask"]==2&&!cpu::NULLS.contains(&(slot as u32)),"original packet must not override a source-null slot")?;
                    let image=tex.get(binding["physical_index"].as_u64().ok_or_else(||Error::Identity("Standard668 image identity".into()))?as usize).ok_or_else(||Error::Identity("Standard668 texture index".into()))?;
                    images.push(json!({"binding":binding,"actual_source_payload":image}));
                }
                let a=json!({"source_row":*row,"original_draw":r,"images_including_undeclared36":images});
                need(expected[at]["bank"]==row["bank"]&&expected[at]["resources_sha256"]==crate::canonical_metadata_sha256(&a)?,"complete current bank/material/IBL metadata identity")?;
                associations.push(a);at+=1;
            }
        }
        need(at==417,"whole original417 material catalogue")?;
        // Hash full source packets with one bounded scratch buffer. No NULL
        // descriptor or nonnull material/IBL payload identity is inferred.
        use sha2::{Digest,Sha256};
        let mut scratch=vec![0u8;1024*1024];
        for p in pin["packets"].as_array().ok_or_else(||Error::Identity("Standard668 packet pins".into()))? {
            let path=p["path"].as_str().ok_or_else(||Error::Identity("Standard668 packet path".into()))?;
            let mut reader=open_packet(path)?;let mut h=Sha256::new();let mut n=0u64;
            loop{let got=reader.read(&mut scratch)?;if got==0{break}n=n.checked_add(got as u64).ok_or_else(||Error::Invalid("Standard668 source length overflow".into()))?;
                need(n<=p["bytes"].as_u64().unwrap_or(0),"source packet extent")?;h.update(&scratch[..got]);}
            need(p["bytes"].as_u64()==Some(n)&&p["sha256"]==format!("{:x}",h.finalize()),"actual full original packet identity")?;
        }
        Ok(Arc::new(Self{contract,closure,header:original_source_bank_header,banks,lights,associations}))
    }
    pub fn bank(&self,index:usize)->Result<&Arc<[u8]>>{self.banks.get(index).ok_or_else(||Error::Identity("Standard668 draw selection".into()))}
    pub fn resources(&self,index:usize)->Result<&Value>{self.associations.get(index).ok_or_else(||Error::Identity("Standard668 resource selection".into()))}
    fn recheck(&self,index:usize)->Result<()>{
        validate_standard_bank(self.bank(index)?).map_err(Error::Identity)?;
        validate_standard_lights(&self.lights[0],&self.lights[1],&self.lights[2],&self.lights[3]).map_err(Error::Identity)?;
        // These Arcs were authenticated in the private constructor and have no
        // mutable accessor. Resource/source buffers remain shared with Source631.
        need(self.contract.len()==664269&&self.closure.len()==726786&&self.header.len()==26940,"retained immutable complete source owners")
    }
}
pub(super) fn receipt(index:usize)->Result<Value>{
    let p=pins()?;let draw=p["draws"].as_array().and_then(|r|r.get(index)).ok_or_else(||Error::Identity("Standard668 receipt draw selection".into()))?;
    Ok(json!({"profile":PROFILE,"rule":RULE,"contract":p["contract"],"closure":p["closure"],"null_header":p["null_header"],"lights":p["lights"],
        "draw_index":index,"draw":draw,"source_pair":p["source_pair"],"source_module":cpu::SHAPE,"all_current_banks_authenticated":417,
        "source_packets":p["packets"],"sampleCompare_results":"not evaluated under proved original guards; no returned-zero assumption",
        "grants_current_host_authority":false}))
}
pub struct StandardCapability {owner:Arc<StandardSource>,index:usize,vertex:SourceIdentity,fragment:SourceIdentity,projection:CallerCapability}
impl StandardCapability {
    pub(crate)fn seal(owner:&Arc<StandardSource>,index:usize,vs:&SourceShader,ps:&SourceShader)->Result<Self>{
        owner.recheck(index)?;source(vs.identity())?;source(ps.identity())?;
        need(vs.identity().stage==Stage::Vertex&&ps.identity().stage==Stage::Fragment,"exact original stage pair")?;
        // A new sealed source capability; no old generic/background/UNIT constructor.
        let projection=CallerCapability{evidence:CallerEvidence{revision:CALLER_REVISION.into(),profile:PROFILE.into(),original_dxbc_sha256:cpu::PS.into(),
            fixtures:fixtures(),unit_consumed_t4:None,null_buffers:vec![],grants_current_host_authority:false},water_evidence:None};
        Ok(Self{owner:owner.clone(),index,vertex:vs.identity().clone(),fragment:ps.identity().clone(),projection})
    }
    pub(crate)fn projection(&self)->&CallerCapability{&self.projection}
    pub(crate)fn recheck(&self,owner:&Arc<StandardSource>,vs:&SourceShader,ps:&SourceShader)->Result<()>{
        need(Arc::ptr_eq(owner,&self.owner)&&vs.identity()==&self.vertex&&ps.identity()==&self.fragment,"same immutable Standard owner/source pair")?;
        owner.recheck(self.index)?;evidence(self.projection.evidence())
    }
    pub(crate)fn receipt(&self)->Result<Value>{receipt(self.index)}
}

// Bank and light predicates of the recorded Standard668 fixtures.
fn read_word(b:&[u8],at:usize)->std::result::Result<u32,String>{
    Ok(u32::from_le_bytes(b.get(at..at+4).ok_or("Standard668 word extent")?.try_into().unwrap()))
}
fn validate_standard_bank(b:&[u8])->std::result::Result<(),String>{
    if b.len()!=43008{return Err("Standard668 complete two-stage14x1536 bank required".into());}
    for(cb,row,lane,value)in [(2,20,0,2),(1,0,0,1),(10,31,3,0),(10,33,3,0),
        (10,85,3,0),(10,86,3,0),(10,13,2,1),(10,13,3,1)] {
        if read_word(b,(14+cb)*1536+row*16+lane*4)?!=value {
            return Err(format!("Standard668 exact flag2/grid/lighting/shadow/volume predicate differs cb{cb}[{row}].{lane}"));
        }
    }
    Ok(())
}
/// Source loops: low6 ordinary lights0, next10 point lights5, next8 spots0,
/// upper8 units1. Six grid offsets0,3,6,9,12,15 identify the original t8 domain.
/// The first unit loads t8[15+2].w = ffffffff and IF_Z excludes all t33 samples.
fn validate_standard_lights(counts:&[u8],indices:&[u8],records:&[u8],unit:&[u8])->std::result::Result<(),String>{
    if counts.len()!=4||indices.len()!=1024||records.len()!=304||unit.len()!=64 {
        return Err("Standard668 live4/1024/304/64 byte light domain required".into());
    }
    let count=read_word(counts,0)?;
    if count!=0x01000140{return Err("Standard668 original live19 light counts required".into());}
    for i in 0..256 {if read_word(indices,4*i)?!=if i<6{3*i as u32}else{0}{return Err("Standard668 original grid offsets differ".into());}}
    let first_unit=(count&63)+((count>>6)&1023)+((count>>16)&255);
    let unit_element=read_word(indices,first_unit as usize*4)?;
    if first_unit!=5||unit_element!=15||read_word(records,(unit_element as usize+2)*16+12)?!=u32::MAX||records[240..]!=*unit {
        return Err("Standard668 exact original unit addressing/tail/nonzero shadow sentinel required".into());
    }
    Ok(())
}
#[cfg(test)]mod tests{
    use super::*;
    fn data()->(Vec<u8>,Vec<u8>,Vec<u8>,Vec<u8>,Vec<u8>){
        let dir=std::path::PathBuf::from(std::env::var("STANDARD_LIGHTS").unwrap());
        (std::fs::read(std::env::var("STANDARD_BANK").unwrap()).unwrap(),
         std::fs::read(dir.join("counts.bin")).unwrap(),std::fs::read(dir.join("indices.bin")).unwrap(),
         std::fs::read(dir.join("records.bin")).unwrap(),std::fs::read(dir.join("unit-view64.bin")).unwrap())
    }
    #[test]
    #[ignore="actual shared630 bank/light fixtures; CPU only"]
    fn actual_flags_shadow_predicates_and_wrong_flags_refuse(){
        let(b,_,_,_,_)=data();validate_standard_bank(&b).unwrap();
        for(cb,row,lane,v)in [(2,20,0,0),(2,20,0,18),(1,0,0,2),(10,31,3,1),(10,33,3,1),(10,85,3,1),(10,86,3,1)]{
            let mut bad=b.clone();let at=(14+cb)*1536+row*16+lane*4;bad[at..at+4].copy_from_slice(&(v as u32).to_le_bytes());assert!(validate_standard_bank(&bad).is_err());
        }
    }
    #[test]
    #[ignore="actual shared630 bank/light fixtures; CPU only"]
    fn live_lights_and_exact_unit_shadow_address_and_refusals(){
        let(_,c,i,r,u)=data();validate_standard_lights(&c,&i,&r,&u).unwrap();
        assert!(validate_standard_lights(&[0,0,0,1],&i,&r,&u).is_err());assert!(validate_standard_lights(&c,&i,&[0;64],&u).is_err());assert!(validate_standard_lights(&c,&i,&[0;352],&u).is_err());
        let mut bad=i.clone();bad[20..24].copy_from_slice(&16u32.to_le_bytes());assert!(validate_standard_lights(&c,&bad,&r,&u).is_err());
        let mut bad=r.clone();bad[284..288].fill(0);assert!(validate_standard_lights(&c,&i,&bad,&u).is_err());
    }
}
