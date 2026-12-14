use super::*;
fn identity()->[u32;16]{std::array::from_fn(|i|if i%5==0{1f32.to_bits()}else{0})}
fn camera()->CameraWords{CameraWords{extent:[1920,1080],viewport:[1920f32.to_bits(),1080f32.to_bits(),(1f32/1920.).to_bits(),(1f32/1080.).to_bits(),1920f32.to_bits(),1080f32.to_bits(),(1f32/1920.).to_bits(),(1f32/1080.).to_bits()],rh_view:identity(),inverse_rh_view:identity(),view_projection:identity(),previous_view_projection:identity(),seconds_bits:0,exposure_bits:1f32.to_bits()}}
#[test]
fn current_target_format_extent_depth_and_alias_requirements_are_strict(){let f=wgpu::TextureFormat::Depth32Float;let u=wgpu::TextureUsages::RENDER_ATTACHMENT;assert!(target_spec(TargetRole::Depth,f,[1920,1080,1],1,1,wgpu::TextureDimension::D2,u,[1920,1080]).is_ok());assert!(target_spec(TargetRole::Depth,wgpu::TextureFormat::R32Float,[1920,1080,1],1,1,wgpu::TextureDimension::D2,u,[1920,1080]).is_err());assert!(target_spec(TargetRole::Depth,f,[1920,1080,2],1,1,wgpu::TextureDimension::D2,u,[1920,1080]).is_err());assert!(target_spec(TargetRole::Depth,f,[1920,1080,1],4,1,wgpu::TextureDimension::D2,u,[1920,1080]).is_err());assert!(target_spec(TargetRole::Hdr,wgpu::TextureFormat::Rgba16Float,[1920,1080,1],1,1,wgpu::TextureDimension::D2,wgpu::TextureUsages::TEXTURE_BINDING,[1920,1080]).is_err());}
#[test]
fn current_camera_refuses_wrong_target_extent_nonfinite_and_viewport(){let c=camera();assert!(c.validate().is_ok());let mut b=c.clone();b.extent=[1280,720];assert!(b.validate().is_err());let mut b=c.clone();b.rh_view[3]=f32::NAN.to_bits();assert!(b.validate().is_err());let mut b=c;b.viewport[4]=0;assert!(b.validate().is_err());}
#[test]
fn source_nulls_remain_typed_and_are_not_replacement_textures(){let s=default_slots();assert_eq!(s.len(),128);assert_eq!(s[64+4].resource,ResourceRequirement::TypedNull(NullKind::Structured4));assert_eq!(s[64+5].resource,ResourceRequirement::TypedNull(NullKind::Structured1024));assert_eq!(s[64+33].resource,ResourceRequirement::TypedNull(NullKind::CubeFloat));assert_eq!(s[64+39].resource,ResourceRequirement::TypedNull(NullKind::ArrayFloat));assert_eq!(s[64+45].resource,ResourceRequirement::TypedNull(NullKind::Texture3dFloat));assert_eq!(s[64+44].resource,ResourceRequirement::TypedNull(NullKind::Texture2dFloat));assert!(s.iter().all(|s|s.original_header.is_none()));}

fn installed_program_root() -> &'static Path {
    d2r_assets::gamefiles::init_from_env()
        .expect("failed to initialize D2R_GAME_FILES for map shaders")
        .expect("D2R_GAME_FILES must name a game cache for map shaders")
        .mirror()
}

#[test]
fn actual_original_program_intake_cannot_relabel_stage_or_mutated_code() {
    let programs = OriginalPrograms::load(installed_program_root()).expect("load installed map shaders");
    let vertex = programs.get(Program::FoliageVertex).unwrap();
    assert!(original(Program::FoliageVertex, vertex.bytes.clone(), vertex.sha256).is_ok());
    assert!(original(Program::FoliagePixel, vertex.bytes.clone(), vertex.sha256).is_err());
    let mut changed = vertex.bytes.to_vec();
    changed[60] ^= 1;
    assert!(original(vertex.role, changed.into(), vertex.sha256).is_err());
    assert_ne!(programs.get(Program::GrassVisibilityPixel).unwrap().sha256, programs.get(Program::GrassLightingPixel).unwrap().sha256);
}

#[test]
fn source_bank_cameras_keep_both_stages_and_original_world_anchor(){let mut bank=vec![0u8;43008];let source=camera();for(stage,x)in[(0,1f32.to_bits()),(1,2f32.to_bits())]{let base=(3+14*stage)*1536;for(i,v)in source.viewport.into_iter().enumerate(){bank[base+i*4..base+i*4+4].copy_from_slice(&v.to_le_bytes());}for(offset,mut words)in[(80,source.rh_view),(144,source.inverse_rh_view),(336,source.view_projection),(464,source.previous_view_projection)]{words[12]=x;for(i,v)in words.into_iter().enumerate(){bank[base+offset+i*4..base+offset+i*4+4].copy_from_slice(&v.to_le_bytes());}}}let v=CameraWords::from_bank(&bank,[1920,1080],0).unwrap();let p=CameraWords::from_bank(&bank,[1920,1080],1).unwrap();assert_eq!(v.rh_view[12],1f32.to_bits());assert_eq!(p.rh_view[12],2f32.to_bits());assert_ne!(v,p);assert_eq!(words::<16>(&bank,0).unwrap(),[0;16]);}

#[test]
#[ignore="requires D2R_GAME_FILES, a D2R_MAP_DRAW_OWNER fixture and fresh D2R_MAP_DRAW_OUTPUT"]
fn actual_source_window_has_exact_program_draw_and_current_frame_frontiers()->std::result::Result<(),Box<dyn std::error::Error>>{
    use std::{thread,time::{Duration,Instant}};
    use d2r_map::{
        authority::*,cache,encoded::{
            LocalResolver,Reference,VerifiedWorld,WindowValidator
        }
        ,streaming::Priority
    }
    ;
    use serde_json::{
        Value,json
    }
    ;
    use sha2::{
        Digest,Sha256
    }
    ;
    use std::path::{
        Path,PathBuf
    }
    ;
    fn read(p:impl AsRef<Path>)->std::result::Result<Value,Box<dyn std::error::Error>>{
        Ok(serde_json::from_slice(&std::fs::read(p)?)?)
    }
    fn fresh(p:&Path,v:&Value)->std::result::Result<(),Box<dyn std::error::Error>>{
        use std::io::Write;
        std::fs::create_dir_all(p.parent().unwrap())?;
        let mut f=std::fs::OpenOptions::new().write(true).create_new(true).open(p)?;
        f.write_all(&serde_json::to_vec(v)?)?;
        Ok(())
    }
    fn reference(p:&Path)->std::result::Result<Value,Box<dyn std::error::Error>>{
        let b=std::fs::read(p)?;
        Ok(json!({
            "path":p.canonicalize()?,"bytes":b.len(),"sha256":format!("{:x}",Sha256::digest(&b))
        }
        ))
    }
    let input = std::env::var_os("D2R_MAP_DRAW_OWNER").filter(|v| !v.is_empty())
        .ok_or("D2R_MAP_DRAW_OWNER must name the owner JSON file")?;
    let output = std::env::var_os("D2R_MAP_DRAW_OUTPUT").filter(|v| !v.is_empty())
        .map(PathBuf::from).ok_or("D2R_MAP_DRAW_OUTPUT must name a fresh directory")?;
    assert!(!output.exists(), "D2R_MAP_DRAW_OUTPUT already exists");
    let root = installed_program_root();
    let owner = read(&input).map_err(|e| format!("cannot read D2R_MAP_DRAW_OWNER: {e}"))?;
    std::fs::create_dir_all(&output)?;
    let started=Instant::now();
    println!("841PHASE original-start");
    let mut active=owner["active"].clone();
    let base=read(active["runtimeStorage"]["manifest"]["path"].as_str().unwrap())?;
    let manifest=output.join("active/stream-manifest50.json");
    fresh(&manifest,&base)?;
    let mut transaction=read(active["runtimeStorage"]["transaction"]["path"].as_str().unwrap())?;
    active["runtimeStorage"]["manifest"]=reference(&manifest)?;
    transaction["files"]["manifest"]=active["runtimeStorage"]["manifest"].clone();
    let txn=output.join("active/transaction50.json");
    fresh(&txn,&transaction)?;
    active["runtimeStorage"]["transaction"]=reference(&txn)?;
    let mut resolver=LocalResolver;
    let world=VerifiedWorld::load(&mut resolver,&active,&Reference::parse(&owner["originalCatalog"])?)?;
    let domain=Domain::new();
    let store=SnapshotStore::new(domain.clone())?;
    let authority=Arc::new(Authority::from_snapshots(domain.clone(),parse_sha(active["logical"]["assemblySHA256"].as_str().unwrap())?,world.facts())?);
    let store_root=PathBuf::from(base["windows"].as_object().unwrap().values().next().unwrap()["inputs"][0]["storeRoot"].as_str().unwrap());
    let validator=WindowValidator::new(authority.source(),store,store_root,PathBuf::from(owner["inputRoot"].as_str().unwrap()),world)?;
    let baseline=validator.pin_base(&mut resolver)?;
    println!("841PHASE genuine-base-validated {:?}",started.elapsed());
    let config=cache::Config{
        directory:output.clone(),active,active_revision:owner["activeRevision"].as_u64().unwrap(),world_seed:151
    }
    ;
    let mut driver=rt::Driver::start(authority.clone(),validator,baseline,config,LocalResolver,true,rt::Limits{
        windows:2,completed:2,total_row_bytes:1024*1024,source_fact_cache_bytes:8*1024*1024
    }
    )?;
    let key=base["windows"].as_object().unwrap().keys().next().unwrap().clone();
    driver.publish(1,vec![rt::RequestedWindow{
        key:key.clone(),row:base["windows"][&key].clone().into(),priority:Priority::Current
    }
    ])?;
    let handoff=loop{
        if let Some(e)=driver.poll()?{
            match e{
                rt::Event::Prepared(h)=>break h,rt::Event::Failed{
                    error,..
                }
                =>return Err(error.into()),_=>{
                }
            }
        }
        if started.elapsed()>Duration::from_secs(90){
            return Err("source preparation timeout".into());
        }
        thread::sleep(Duration::from_millis(1));
    }
    ;
    let inputs=handoff.inputs()?.clone();

    let programs=OriginalPrograms::load(root)?;
    let recipe=SourceRecipe::build(inputs.clone(),programs)?;
    assert_eq!(recipe.window().key,key);
    assert_eq!(recipe.draws().len(),1+inputs.packet(0)?.models().len()+inputs.packet(1)?.models().len());
    assert_eq!(recipe.draws().iter().filter(|d|d.family==Family::Terrain).count(),1,"native Foliage23 does not redraw its terrain packet");
    for draw in recipe.draws(){let packet=inputs.packet(draw.packet)?;let mesh=if draw.mesh==0{packet.terrain()}else{&packet.models()[draw.mesh-1]};let mut world=[0u8;64];mesh.constants().read_exact_at(0,&mut world)?;assert_eq!(draw.world_bits,words::<16>(&world,0)?);assert_eq!(draw.index_count,mesh.index_count());assert_eq!(draw.attributes,mesh.attributes());assert_eq!(draw.bindings.len(),128);for slot in [4,5,8]{assert_eq!(draw.bindings[64+slot].resource,ResourceRequirement::SourcePointGrid{packet:draw.packet,slot:slot as u32});}assert_eq!(draw.stride,if draw.family==Family::Terrain{28}else if draw.family==Family::Standard{20}else{24});}
    let frontier=recipe.source_frontiers();assert!(frontier.contains(&Frontier::FoliageOriginalCallerDomain));assert!(frontier.contains(&Frontier::GrassOriginalLightingGsBridgeDomain));assert!(frontier.contains(&Frontier::TerrainHullDomainArbitraryWindow));assert!(frontier.contains(&Frontier::NativeSamplerTableUnresolved));assert_eq!(recipe.grass_programs().1.sha256,recipe.programs().get(Program::GrassVertex).unwrap().sha256);
    fresh(&output.join("PROOF.private.json"),&json!({"cpu_only":true,"GPU_executed":false,"draws_described":recipe.draws().len(),"terrain_draws":1,"foliage_terrain_draws":0,"programs_loaded":recipe.programs().programs.len(),"original_grass_compute_sha256":format!("{:x}",Sha256::digest(recipe.grass_programs().0.original_dxbc())),"grass_capacity":recipe.grass_capacity(),"source_ticket_live":true,"current_view_or_draw_coverage_observed":false,"source_admission":"HOLD_EXPLICIT_FAMILY_DOMAINS","elapsed_seconds":started.elapsed().as_secs_f64()}))?;
    driver.publish(2,vec![])?;assert!(recipe.check().is_err());assert!(SourceRecipe::build(inputs,OriginalPrograms::load(root)?).is_err());drop(recipe);drop(handoff);driver.shutdown()?;println!("841PHASE genuine-source-refusal-pass {:?}",started.elapsed());Ok(())
}

#[test]
fn original_grass_visibility_lighting_domains_remain_distinct(){let(v,l)=grass_bindings(1327104);assert!(v.contains(&GrassBinding::SourceAtlas{slot:10}));assert!(!v.iter().any(|b|matches!(b,GrassBinding::CurrentIds{..})));assert!(l.contains(&GrassBinding::CurrentIds{slot:10}));assert!(l.contains(&GrassBinding::CurrentUv{slot:11}));assert!(l.contains(&GrassBinding::SourceAtlas{slot:12}));for slot in [30,31,32]{assert!(l.contains(&GrassBinding::TypedNullArray{slot}));}assert!(v.contains(&GrassBinding::ZeroBiome256{root:4}));assert!(l.contains(&GrassBinding::SourceGrassConstant{root:18,index:2}));let passes=pass_requirements();assert_eq!(passes.iter().find(|p|p.family==Family::GrassVisibility).unwrap().depth,DepthPolicy::LessEqualWrite);assert_eq!(passes.iter().find(|p|p.family==Family::GrassLighting).unwrap().depth,DepthPolicy::EqualReadOnly);assert_eq!(passes.iter().find(|p|p.family==Family::Foliage).unwrap().blend,BlendPolicy::OriginalFoliageAccumulationAndRevealage);}
