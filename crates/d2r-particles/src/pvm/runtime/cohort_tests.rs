//! One integrated original-input successor, with explicit owned APP simulation.
use super::*;
use crate::pvm::context::{*,provider::*,time::*};
use crate::pvm::runtime::cohort::{source_substep_count,tick_source_cohort};
fn identity()->[[f32;4];4] { [[1.,0.,0.,0.],[0.,1.,0.,0.],[0.,0.,1.,0.],[0.,0.,0.,1.]] }
fn frame(parent:Arc<ActualAppInstanceConfig>, clock:ClockFrame)->Arc<FrameContext> {
    let sample=|sequence,seconds:f64|PoseSample{sequence,seconds,pose:crate::pvm::native_host::Pose{
        t:[4.+2.*seconds as f32,5.,6.],q:[0.,0.,0.,1.]}};
    FrameContext::new(parent.clone(),clock,Some(OwnerFrame{owner:42,
        previous:sample(clock.sequence-1,clock.previous_seconds),current:sample(clock.sequence,clock.current_seconds),velocity:[2.,0.,0.]}),
        SceneFrame{app:parent.app(),source:parent.source(),scene_generation:5,view_generation:6,
            scene_l2w:[[1.,0.,0.,0.],[0.,1.,0.,0.],[0.,0.,1.,0.]],view:ViewInput{view:identity().concat().try_into().unwrap()}}).unwrap()
}
fn actions()->SourceActions {SourceActions{running:Some(true),rendering:RenderingPolicy::App(true),
    update:TransformUpdate::Dirty,discontinuity:Discontinuity::None}}
fn bounds()->SourceBounds {SourceBounds::Present{min:[-100.;3],max:[100.;3]}}
fn publish(step:&Arc<SourceStep>, coordinates:Arc<crate::pvm::context::orientation_field::SourceCoordinates>,
    fields:Arc<crate::pvm::context::vectorfield::SourceVectorFields>,
    clock:Arc<crate::pvm::context::vectorfield::SourceSceneClockFrame>) {
    let owner=step.transform().frame().owner().unwrap();
    let mut previous=identity();previous[3][..3].copy_from_slice(&owner.previous.pose.t);
    let mut current=identity();current[3][..3].copy_from_slice(&owner.current.pose.t);
    let t=owner.current.pose.t;
    step.publish_owner_matrix(coordinates,[[1.,0.,0.,t[0]],[0.,1.,0.,t[1]],[0.,0.,1.,t[2]]]).unwrap();
    step.publish_owner_matrices(previous,current).unwrap();
    step.publish_vector_fields(fields,clock).unwrap();
}
fn schedule(cadence:u32)->SourceSchedule {SourceSchedule{storage_quality:0.25,context_quality:0.25,
    quality_table:None,cadence,block_index:0,task_dependencies:0,context_dependencies:0,
    work:vec![SourceDependencyWork::new(16,||Ok(())).unwrap()]}}
#[test]
fn cohort_actual_four_original_lifecycle_current_parents() {
    crate::pvm::funcs::hostguard::reset_evidence();
    let source_epoch=SourceEpoch{installation:2,resource:3};
    let context=SourceContext::new_source_defaults(1206,source_epoch,4);
    let cache=context.lifecycle(SourceLimits{owners:8,wrappers:128,banks:2}).unwrap();
    let coordinates=context.coordinates_source_initialized();
    let scene_clock=context.scene_clock_from_app(30.,1206).unwrap();
    let time=SourceTimeContext::new_source_initialized(context.clone());
    let scene=SourceCullScene::new_source_defaults(context.clone(),5);
    let mut programs=Vec::new();let mut names=Vec::new();
    for bytes in crate::test_inputs::skull_assets() {
        let name = bytes.original_path();
        let program=Arc::new(EffectProgram::bind(bytes.bytes()).unwrap());
        assert!(program.unresolved_functions.is_empty()&&program.reference_stubs.is_empty());
        println!("COHORT SOURCE {name} bytes={} sha={} layers={}",bytes.bytes().len(),bytes.sha256_hex(),program.layers.len());
        names.push(name.to_owned());programs.push(program);
    }
    assert_eq!(programs.len(),4);
    let host_dt=0.1f32;let n=source_substep_count(&programs[0],host_dt).unwrap();
    assert!(programs.iter().all(|p|source_substep_count(p,host_dt).unwrap()==n));
    let step=host_dt*(1./n as f32);
    println!("COHORT actual policy N={n} hostD={host_dt} sourceD={step}; no forced count or timing views");
    let first_clock=ClockFrame{sequence:1,previous_seconds:0.,current_seconds:f64::from(step),delta_seconds:step};
    let update=time.publish_update(first_clock,step).unwrap();
    let clock_frame=scene_clock.publish(update.clone()).unwrap();
    let mut instances=Vec::new();let mut owners=Vec::new();let mut fields=Vec::new();let mut pending=Vec::new();let mut camera=None;
    for (i,program) in programs.into_iter().enumerate() {
        let cfg=InstanceConfig{seed:SeedPolicy::Native{root_word:0xc0120600+i as u32},slot_rule:SlotRule::Native,effect_id:12060+i as i32,
            owner_q:Some([0.,0.,0.,1.]),owner_velocity:[2.,0.,0.],object_state:None,camera_position:[0.;3],color_variant:None,allow_reference_stubs:false,
            ..InstanceConfig::default()
        };
        let parent=ActualAppInstanceConfig::new(program.clone(),cfg,AppIdentity{application:1206,instance:i as u64+1,generation:1206},source_epoch,Some(42)).unwrap();
        let f=frame(parent.clone(),first_clock);
        let cam=camera.get_or_insert_with(||scene.publish_camera(first_clock,6,f.scene().view,identity()).unwrap()).clone();
        let owner=SourceOwner::admit(context.clone(),parent,i as u64+1).unwrap();
        let effect=cache.admit_owner(owner.clone(),AppOwnerDefinition{flags164:4,birth_b5:true}).unwrap();
        let set=context.default_vector_fields(program,64).unwrap();
        let mut runtime=update.new_occupied_instance(owner,f,cam,bounds(),actions(),0,SourceScope::TimeFixed,Some(Arc::from([0])),
            TickTimes{scene_time:30.,effect_age:0.},FpPolicy::current_thread().unwrap()).unwrap();
        runtime.enable_source_lifecycle(effect.clone(),SourceRuntimeLimits{rows_per_layer:8192,fields_per_layer:256,dependency_jobs:8}).unwrap();
        let source=runtime.source_provider().unwrap().clone();
        publish(&source,coordinates.clone(),set.clone(),clock_frame.clone());
        pending.push(SourceUpdateSample{update:update.clone(),transform:source.transform().clone(),provider:SourceStepPublication::Existing(source)});
        instances.push(runtime);owners.push(effect);fields.push(set);
    }
    let cache_frame=cache.publish(update.clone()).unwrap();
    for runtime in &mut instances {runtime.set_source_lifecycle_step(cache_frame.clone(),schedule(0)).unwrap();}
    let weak_context=Arc::downgrade(&context);let weak_owners:Vec<_>=owners.iter().map(Arc::downgrade).collect();
    let mut sequence=1;let mut seconds=f64::from(step);let mut pending=Some(pending);let mut outcomes=Vec::new();
    for host_index in 0..3u64 {
        let start=host_index as f64*f64::from(host_dt);
        let host=ClockFrame{sequence:host_index+1,previous_seconds:start,current_seconds:start+f64::from(host_dt),delta_seconds:host_dt};
        let mut borrowed:Vec<_>=instances.iter_mut().collect();
        let result=tick_source_cohort(&mut borrowed,host,|k,d,runtimes| {
            if host_index==0&&k==0{return Ok(pending.take().unwrap());}
            sequence+=1;let previous=seconds;seconds+=f64::from(d);
            let clock=ClockFrame{sequence,previous_seconds:previous,current_seconds:seconds,delta_seconds:d};
            let update=time.publish_update(clock,d).map_err(ctx)?;
            let scene_frame=scene_clock.publish(update.clone()).map_err(ctx)?;
            let cache_frame=cache.publish(update.clone()).map_err(ctx)?;
            let mut samples=Vec::new();let mut camera=None;
            for (i,runtime) in runtimes.iter_mut().enumerate() {
                let owner=owners[i].owner();let f=frame(owner.parent().clone(),clock);
                let cam=camera.get_or_insert_with(||scene.publish_camera(clock,6,f.scene().view,identity()).unwrap()).clone();
                let phase=update.occupied_preliminary(runtime,f.clone(),0,SourceScope::TimeFixed,0,runtime.pools[0].particles.len()).map_err(ctx)?;
                let transform=SourceTransformContext::from_phase(f,phase,Some(Arc::from([0])),TickTimes{scene_time:30.+previous as f32,effect_age:previous as f32},FpPolicy::current_thread().map_err(ctx)?).map_err(ctx)?;
                let source=owner.begin_step(transform.clone(),cam,bounds(),actions()).map_err(ctx)?;
                publish(&source,coordinates.clone(),fields[i].clone(),scene_frame.clone());
                runtime.set_source_lifecycle_step(cache_frame.clone(),schedule(sequence as u32))?;
                samples.push(SourceUpdateSample{update:update.clone(),transform,provider:SourceStepPublication::Existing(source)});
            }
            Ok(samples)
        });
        drop(borrowed);
        let error=result.err().map(|e|e.0);
        for (i,runtime) in instances.iter().enumerate() {
            let entry=serde_json::json!({"source":names[i],"host_index":host_index,"N":n,"source_D":step,"committed":runtime.committed_source_snapshot().is_ok(),"frames":runtime.frame,"spawned":runtime.spawned_totals,"rows":runtime.pools.iter().map(|p|p.particles.len()).collect::<Vec<_>>(),"error":error});
            println!("COHORT {entry}");outcomes.push(entry);
        }
        if error.is_some(){break;}
        if host_index==0 { for owner in &owners {owner.set_time_scale(0.75).unwrap();} }
    }
    if let Ok(path)=std::env::var("PVM_CONTEXT_RUNTIME_REPORT") {std::fs::write(path,serde_json::to_vec_pretty(&outcomes).unwrap()).unwrap();}
    let invocations=crate::pvm::funcs::hostguard::take_evidence();
    let attenuation=invocations.iter().filter(|v|v["symbol"]=="_pksi_vvGetVfxAttenuation_SI_float3").count();
    let lod=invocations.iter().filter(|v|v["symbol"]=="sim.lodQueryPoint_float3_pCtxS").count();
    println!("STRICT_HOST reached attenuation={attenuation} LOD={lod} invocations={invocations:?}");
    if let Ok(path)=std::env::var("PVM_HOST_REPORT") {std::fs::write(path,serde_json::to_vec_pretty(&serde_json::json!({"attenuation_count":attenuation,"lod_count":lod,"invocations":invocations})).unwrap()).unwrap();}
    let success=instances.iter().all(|r|r.frame==3&&r.committed_source_snapshot().is_ok()
        &&r.program.layers.iter().enumerate().any(|(i,layer)|!layer.renderers.is_empty()
            &&r.spawned_totals[i]>0&&!r.pools[i].particles.is_empty()));
    drop(pending);drop(instances);drop(owners);drop(fields);drop(camera);drop(cache_frame);drop(clock_frame);drop(update);
    drop(time);drop(scene);drop(scene_clock);drop(coordinates);drop(cache);drop(context);
    assert!(weak_owners.iter().all(|o|o.upgrade().is_none()));assert!(weak_context.upgrade().is_none());
    assert!(success,"COHORT actual successor failed; precise phase/call error and partial state retained in report");
    println!("COHORT FOUR original new/tick lifecycle/current parents committed3; actual generated births/packed bank update/shared-camera lockstep; no reference stubs; final owners/context0 PASS");
}
