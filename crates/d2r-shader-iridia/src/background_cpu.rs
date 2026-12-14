//! Shared CPU predicates of the Background677 profile. No shader-value, device or upload authority.
pub const PROFILE:&str="original-background630-active19-three677-v1";
pub const RULE:&str="background630-three-active19-guarded-null-v1";
pub const CONTRACT:&str="4de6d5adf4d411724c0dd898b163f946d2ac0b0b40e86bbee8edc53e1c40a781";
pub const VS:&str="86f4e86f236d3c5ae512733c3d54e319f08e6c8c299057eebbb3b6708e262340";
pub const PS:&str="7a396f77cfddbd13aec8f29a33bc1a3262a557fca37dcb8ada0fa97458b5fd1d";
pub const SHAPE:&str="sha256:ba7fe1104870d4bcdb9a58f7115f548dfb025875bf40f4fdcf36f282611d114a";
pub const NULLS:[u32;12]=[30,31,32,33,39,40,41,44,45,46,47,48];
pub const PHYSICAL:[u32;6]=[10,11,12,34,35,37];
pub fn word(b:&[u8],at:usize)->Result<u32,String>{
    Ok(u32::from_le_bytes(b.get(at..at+4).ok_or("Background677 word extent")?.try_into().unwrap()))
}
pub fn bank(b:&[u8])->Result<(),String>{
    if b.len()!=43008{return Err("Background677 complete two-stage14x1536 bank required".into());}
    for(cb,row,lane,value)in [(2,20,0,2),(1,0,0,1),(10,31,3,0),(10,33,3,0),
        (10,85,3,0),(10,86,3,0),(10,13,2,1),(10,13,3,1)] {
        if word(b,(14+cb)*1536+row*16+lane*4)?!=value {
            return Err(format!("Background677 exact flag2/grid/lighting/shadow/volume predicate differs cb{cb}[{row}].{lane}"));
        }
    }
    Ok(())
}
/// Source loops: low6 ordinary lights0, next10 point lights5, next8 spots0,
/// upper8 units1. Six grid offsets0,3,6,9,12,15 identify the original t8 domain.
/// The first unit loads t8[15+2].w = ffffffff and IF_Z excludes all t33 samples.
pub fn lights(counts:&[u8],indices:&[u8],records:&[u8],unit:&[u8])->Result<(),String>{
    if counts.len()!=4||indices.len()!=1024||records.len()!=304||unit.len()!=64 {
        return Err("Background677 live4/1024/304/64 byte light domain required".into());
    }
    let count=word(counts,0)?;
    if count!=0x01000140{return Err("Background677 original live19 light counts required".into());}
    for i in 0..256 {if word(indices,4*i)?!=if i<6{3*i as u32}else{0}{return Err("Background677 original grid offsets differ".into());}}
    let first_unit=(count&63)+((count>>6)&1023)+((count>>16)&255);
    let unit_element=word(indices,first_unit as usize*4)?;
    if first_unit!=5||unit_element!=15||word(records,(unit_element as usize+2)*16+12)?!=u32::MAX||records[240..]!=*unit {
        return Err("Background677 exact original unit addressing/tail/nonzero shadow sentinel required".into());
    }
    Ok(())
}
pub fn operation(slot:u32,kind:&str)->Result<&'static str,String>{
    match(slot,kind){
        (30..=32,"gradient")|(33|39|40,"comparison-zero")|(39|45..=48,"exact")=>Ok("UnobservedUnderBackground630Active19Guards"),
        (41|44,"exact")=>Ok("DefinedMatchedNullZero"),
        _=>Err("Background677 unreviewed slot/operation; no comparison-zero result assumption".into()),
    }
}
pub fn operation_counts(slot:u32)->Option<[usize;3]>{ // exact, comparison, gradient
    Some(match slot{30|31=>[0,0,1],32=>[0,0,6],33|40=>[0,4,0],39=>[10,40,0],41|44..=48=>[1,0,0],_=>return None})
}
pub fn source(stage:u8,path:&str,parent:&str,bytes:u64,offset:u64,count:u64,hash:&str)->Result<(),String>{
    let(p,h,n,o,c,s)=match stage{
        0=>("data/hd/shaders/vs_models_v.bin","9cedad26a9cbdafad11f960a624842cd526914b0d612c5cca27fc3c463f5c555",31684,400,1440,VS),
        1=>("data/hd/shaders/ps_models_p.bin","af7daf1fd88d3e76460e2a22e497eedcd3e4a4e94299654b21bcf717196d958a",12012288,1360,57752,PS),
        _=>return Err("Background677 unsupported original stage/family".into())};
    if (path,parent,bytes,offset,count,hash)!=(p,h,n,o,c,s){return Err("Background677 exact original parent/slice/family identity required".into());}Ok(())
}

pub const WORLD_WORDS:[[u32;16];3]=[[1066401792,0,0,0,0,1066401792,0,0,0,0,1066401792,0,3284992000,1124503408,1114898432,1065353216],[1066401792,0,0,0,0,1066401792,0,0,0,0,1066401792,0,3284992000,1124503408,1114898432,1065353216],[0,0,3252447825,0,1104964177,0,0,0,0,3252447825,0,0,3256574385,1087367075,1110835095,1065353216]];
pub const CAMERA_WORDS:[u32;32]=[1060439284,3199534325,3206333553,0,855638016,1063105497,3204448256,0,3207922932,3199534323,3206333553,0,3260849673,1113097343,1140944975,1065353216,1100349441,0,0,0,0,1107645782,0,0,0,0,1065361613,1065353216,0,0,3240110336,0];
pub const VR_WORDS:[u32;16]=[1060439284,3199534325,1058849905,0,855638016,1063105497,1056964608,0,3207922932,3199534323,1058849905,0,3260849673,1113097343,3288428623,1065353216];
pub fn order(index:usize,source_draw:u32)->Result<(),String>{
    if index>=3||source_draw!=243+index as u32{return Err("Background677 ordered243/244/245 source identities required".into());}Ok(())
}
pub fn world_camera(index:usize,b:&[u8],camera:&[u8])->Result<(),String>{
    if index>=3||b.len()!=43008||camera.len()!=128{return Err("Background677 bank/camera/draw extent".into());}
    for(i,w)in CAMERA_WORDS.iter().enumerate(){if word(camera,i*4)?!=*w{return Err("Background677 exact complete current camera bytes".into());}}
    for(i,w)in WORLD_WORDS[index].iter().enumerate(){if word(b,i*4)?!=*w{return Err("Background677 original draw/world association".into());}}
    for stage in [0,14]{for(i,w)in VR_WORDS.iter().enumerate(){if word(b,(stage+3)*1536+80+i*4)?!=*w{return Err("Background677 current RHview bank/camera join".into());}}
        if word(b,(stage+10)*1536+44)?!=0x3ff33333{return Err("Background677 frozen current1.9s bank clock".into());}}
    Ok(())
}
pub fn indices(index:usize,b:&[u8])->Result<(),String>{
    let(nv,ni)=match index{0|1=>(99,384),2=>(1971,8415),_=>return Err("Background677 geometry identity".into())};
    if b.len()!=ni*4{return Err("Background677 complete original index range".into());}
    let mut lo=u32::MAX;let mut hi=0;
    for x in b.chunks_exact(4){let w=u32::from_le_bytes(x.try_into().unwrap());if w>=nv{return Err("Background677 original raw20 index out of bounds".into());}lo=lo.min(w);hi=hi.max(w);}
    if lo!=0||hi!=nv-1{return Err("Background677 exact original index bounds".into());}Ok(())
}
#[cfg(test)]mod tests{
    use super::*;
    fn fixture(name:&str)->Vec<u8>{std::fs::read(std::env::var(name).unwrap()).unwrap()}
    #[test]#[ignore="immutable676/shared630 files; CPU only"]
    fn actual_active_and_unit64_or_count4_refusals(){
        let c=fixture("BACKGROUND_COUNTS");let i=fixture("BACKGROUND_INDICES");let r=fixture("BACKGROUND_RECORDS");let u=fixture("BACKGROUND_UNIT");
        lights(&c,&i,&r,&u).unwrap();
        assert!(lights(&[0,0,0,1],&i,&u,&u).is_err());
        assert!(lights(&c,&i,&r[..64],&u).is_err());
        let mut bad=r.clone();bad[284..288].fill(0);assert!(lights(&c,&i,&bad,&u).is_err());
        let mut bad=i.clone();bad[20..24].copy_from_slice(&16u32.to_le_bytes());assert!(lights(&c,&bad,&r,&u).is_err());
    }
    #[test]#[ignore="immutable676/shared630 files; CPU only"]
    fn actual_three_banks_camera_world_flags_order_refusals(){
        let camera=fixture("BACKGROUND_CAMERA");
        for(index,name)in ["BACKGROUND_BANK0","BACKGROUND_BANK1","BACKGROUND_BANK2"].into_iter().enumerate(){
            let b=fixture(name);order(index,243+index as u32).unwrap();bank(&b).unwrap();world_camera(index,&b,&camera).unwrap();
            let mut bad=b.clone();bad[16*1536+320..16*1536+324].fill(0);assert!(bank(&bad).is_err());
            let mut bad=camera.clone();bad[127]^=1;assert!(world_camera(index,&b,&bad).is_err());
            let mut bad=b.clone();bad[48]^=1;assert!(world_camera(index,&bad,&camera).is_err());
            assert!(order(index,243+(index as u32+1)%3).is_err());
        }
    }
    #[test]#[ignore="immutable676 backdrop packet; CPU only"]
    fn actual_geometry_spans_and_out_of_range_refuse(){
        let b=fixture("BACKGROUND_PACKET");
        for index in 0..3{
            // The full range list is passed as a tiny text env to avoid copying
            // game geometry into a test artifact. The first explicit span is a
            // stable source identity cross-check; remaining values are pinned.
            let spec=std::env::var(format!("BACKGROUND677_IB{index}")).unwrap();let v=spec.split(',').map(|s|s.parse::<usize>().unwrap()).collect::<Vec<_>>();
            if index==0{assert_eq!(v,vec![45012,1536]);}
            let ib=&b[v[0]..v[0]+v[1]];indices(index,ib).unwrap();
            let mut bad=ib.to_vec();bad[..4].copy_from_slice(&u32::MAX.to_le_bytes());assert!(indices(index,&bad).is_err());
        }
    }
    #[test]fn comparison_results_and_old_source_profiles_are_not_interchangeable(){
        assert_eq!(operation(33,"comparison-zero").unwrap(),"UnobservedUnderBackground630Active19Guards");
        assert_eq!(operation(41,"exact").unwrap(),"DefinedMatchedNullZero");
        assert!(operation(8,"exact").is_err());assert!(operation(30,"exact").is_err());
        assert_ne!(PROFILE,"original-standard630-flag2-live19-668-v1");assert_ne!(PROFILE,"standard-rock0-source-profile-v1");
        assert!(source(1,"data/hd/shaders/ps_models_p.bin","label",12012288,1360,57752,PS).is_err());
        assert!(source(0,"data/hd/shaders/ps_models_p.bin","af7daf1fd88d3e76460e2a22e497eedcd3e4a4e94299654b21bcf717196d958a",12012288,1360,57752,PS).is_err());
    }
}
