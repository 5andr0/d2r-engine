use super::super::provider::*;
use super::*;
use crate::pvm::{
    bind::{EffectProgram, FunctionBinding, LayerProgram, Program, Route},
    funcs,
    runtime::{InstanceConfig, SeedPolicy, SlotRule, ViewInput},
    vm::{Ins, REG_VOID, Rv},
};

#[test]
fn l2w_actual_queue_init_and_occupied_owner_dispatch() {
    use crate::pvm::runtime::scopes::{SourceCpuQuality, SourceScopePlan};
    // Explicit authored program, admitted before any runtime is constructed.
    // The real source Generate/Kick task path publishes every initializer time.
    let mut p = (*grown_diagnostic_program(19)).clone();
    let mut init = p.layers[1].time_varying.clone();
    let symbol = "xform_l2w_f_masked_float3_int_pCtxS";
    init.functions[0] = FunctionBinding { symbol: symbol.into(), kind: funcs::resolve(symbol) };
    init.instructions[0].o[4] = 0x22010001;
    p.layers[1].init = init;
    let mut t = setup_generate(Arc::new(p));
    let phase = t.first.transform().phase().unwrap();
    let f = phase.frame().clone(); let u = phase.update().clone();
    let scale = u.publish_owner_time_scale(&t.instance, f.clone(), 0.75).unwrap();
    let plan = SourceScopePlan::new_occupied(&t.instance, f.clone(), u.clone(), SourceCpuQuality::Full, scale).unwrap();
    t.instance.set_source_scope_plan(plan).unwrap();
    t.instance.tick_frame(0.1).unwrap();
    assert_eq!(t.instance.spawned_totals[1],40);
    assert_eq!(t.instance.frame,1);
    let mut event_weaks = Vec::new();
    for i in 0..40 {
        let event = t.instance.source_payload(1,i).unwrap();
        let init_phase = u.initializer_from_event(&t.instance,f.clone(),1,i,event).unwrap();
        assert_eq!(init_phase.views().0.stride_bytes(),4);
        assert_eq!(init_phase.views().1.stride_bytes(),4);
        assert!(Arc::ptr_eq(init_phase.views().0.backing(),init_phase.views().1.backing()));
        let time = event.source_time.as_ref().unwrap().value();
        assert_eq!(init_phase.lane(1,i).unwrap(),(time,time));
        let row = &t.instance.pools[1].particles[i];
        // Identity rotation, actual previousT10/currentT14, independent D.08:
        // interpolation of input3 gives17-50*eventTime, including extrapolation.
        assert!((row.regs[1][1].f(0)-(17.-50.*time)).abs()<0.0001);
        assert_eq!([row.regs[1][0].f(0),row.regs[1][0].f(1),row.regs[1][0].f(2)],[2.,0.,0.]);
        event_weaks.push(Arc::downgrade(event));
    }
    let snapshot = t.instance.committed_source_snapshot().unwrap();
    let transform = snapshot.transform().clone();
    assert_eq!(transform.point19_at(19,[3.,0.,0.],None,Some((1,0))).unwrap(),[17.,0.,0.]);
    let weak_owner = Arc::downgrade(&t.owner);
    t.owner.retire();
    assert!(transform.point19_at(19,[3.,0.,0.],None,Some((1,0))).is_err());
    drop(transform); drop(u); drop(f); drop(t);
    assert!(weak_owner.upgrade().is_none());
    assert!(event_weaks.iter().all(|w|w.upgrade().is_none()));
    println!("SOURCE actual Generate/Kick40 event-owned packed initializers, point19 real dispatch, current-owner/B0-clear derivative19, committed snapshot, retirement and final release0 PASS; authored CPU diagnostic only");
}

// Authored CPU diagnostic only: production source selection sees an explicit
// pre-admission model/backend fixture. This is not an original skull program.
fn grown_diagnostic_program(mask: u32) -> Arc<EffectProgram> {
    use crate::pvm::asset::{Field, Object};
    let mut p = (*controlled_generate(None, None)).clone();
    p.layers[0].time_fixed.constants[32..36].copy_from_slice(&40f32.to_le_bytes());
    p.layers[0].time_varying = p.layers[0].time_fixed.clone();
    let mut constants = vec![0u8; 64];
    constants[..4].copy_from_slice(&3f32.to_le_bytes());
    constants[32..36].copy_from_slice(&mask.to_le_bytes());
    let symbol = "dxformdt_l2w_f_masked_float3_int_pCtxS";
    p.layers[1].time_varying = Program {
        has_code: true, constants,
        functions: vec![FunctionBinding { symbol: symbol.into(), kind: funcs::resolve(symbol) }],
        instructions: vec![call(0, &[0x22000000, 0x1a000001, REG_VOID], 0x22010000)],
        ..Program::default()
    };
    p.layers[1].external_count = 2;
    p.layers[1].life_ratio_slot = Some(0);
    p.layers[1].inv_life_slot = Some(1);
    let field = |name, kind, words: &[u32]| Field { name, kind,
        bytes: words.iter().flat_map(|v| v.to_le_bytes()).collect(), string: String::new(), strings: Vec::new() };
    for (i, layer) in p.layers.iter_mut().enumerate() {
        let uid = 1 + i as u32 * 2;
        layer.source_uid = format!("${uid:08X}");
        p.model.objects.push(Object { uid, kind: "CLayerCompileCache".into(),
            fields: vec![field("BlobCache_Backends", "link[]", &[1, uid + 1])] });
        p.model.objects.push(Object { uid: uid + 1, kind: "CCompilerBlobCache".into(),
            fields: vec![field("Identifier", "uint", &[5])] });
    }
    Arc::new(p)
}

#[test]
fn grown_new_rows_owned_scale_b0_life_and_poison() {
    use crate::pvm::runtime::scopes::{SourceCpuQuality, SourceScopePlan};
    let p = grown_diagnostic_program(17);
    let mut t = setup_generate(p.clone());
    let first = t.first.transform().phase().unwrap();
    let f = first.frame().clone();
    let u = first.update().clone();
    let scale = u.publish_owner_time_scale(&t.instance, f.clone(), 0.75).unwrap();
    let weak_owner = Arc::downgrade(&t.owner);
    let weak_scale = Arc::downgrade(&scale);
    let plan = SourceScopePlan::new_occupied(&t.instance, f.clone(), u.clone(), SourceCpuQuality::Full, scale.clone()).unwrap();
    t.instance.set_source_scope_plan(plan.clone()).unwrap();
    t.instance.tick_frame(0.1).unwrap();
    assert_eq!(t.instance.spawned_totals[1], 40);
    assert_eq!(t.instance.alive(1), 40);
    let committed = t.instance.committed_source_snapshot().unwrap().transform().clone();
    let phase = committed.phase().unwrap().clone();
    assert_eq!(phase.selection(), (1, SourceScope::TimeVarying, 0, 40));
    assert_eq!(phase.views().0.count(), 40);
    assert_eq!(phase.views().0.stride_bytes(), 0);
    assert_eq!(phase.views().0.value().to_bits(), 0.08f32.to_bits());
    assert_eq!(phase.views().1.value().to_bits(), 0u32);
    assert_eq!(phase.time_scale_view().unwrap().stride_bytes(), 4);
    let mut event_weaks = Vec::new();
    for i in 0..40 {
        let ev = t.instance.source_payload(1, i).unwrap();
        event_weaks.push(Arc::downgrade(ev));
        assert!(ev.source_time.is_some());
        let output = t.instance.pools[1].particles[i].regs[1][0];
        assert_eq!([output.f(0), output.f(1), output.f(2)], [2., 0., 0.], "occupied B0 must be absent while the real birth remains owned");
    }
    let forwarded = phase.forward_common(&t.instance, SourceScope::TimeVarying, 10, 20).unwrap();
    let d8 = forwarded.time_scale_view().unwrap();
    assert!(Arc::ptr_eq(d8.backing(), phase.time_scale_view().unwrap().backing()));
    assert_eq!((d8.count(), d8.stride_bytes(), d8.value()), (20, 4, 0.75));

    // Different real owner and context, same diagnostic program: reject before
    // replacing the plan or touching the already committed actual runtime.
    let other = setup_generate(p);
    let op = other.first.transform().phase().unwrap();
    let foreign = op.update().publish_owner_time_scale(&other.instance, op.frame().clone(), 0.75).unwrap();
    assert!(SourceScopePlan::new_occupied(&t.instance, f.clone(), u.clone(), SourceCpuQuality::Full, foreign).is_err());
    assert!(Arc::ptr_eq(t.instance.committed_source_snapshot().unwrap().transform(), &committed));
    assert!(u.publish_owner_time_scale(&t.instance, f.clone(), f32::NAN).is_err());

    // Real new storage is used by the source endpoint publisher. Test values
    // are explicitly authored, not purported original effect parameters.
    let actual_scale = scale.for_layer(&t.instance, 1).unwrap();
    for i in 10..30 {
        t.instance.pools[1].ext[i * 2] = Rv::scalar(1.5);
        t.instance.pools[1].ext[i * 2 + 1] = Rv::scalar(10.);
        t.instance.pools[1].particles[i].life_ratio = 1.5;
    }
    let endpoint = u.life_endpoint_first(&mut t.instance, f.clone(), 1, SourceScope::TimeVarying, 10, 20, &actual_scale).unwrap();
    assert_eq!(endpoint.views().1.count(), 20);
    assert_eq!(endpoint.views().1.stride_bytes(), 4);
    assert!((endpoint.views().1.value() - (1. / 15.)).abs() < 1e-7);
    for i in 10..30 { assert_eq!(t.instance.pools[1].particles[i].life_ratio, 1.); }
    assert_eq!(t.instance.pools[1].particles[9].life_ratio, 0.);
    drop(actual_scale);
    drop(endpoint);
    drop(forwarded);
    drop(phase);
    drop(committed);
    drop(plan);
    drop(scale);
    drop(t);
    assert!(weak_owner.upgrade().is_none());
    assert!(weak_scale.upgrade().is_none());
    assert!(event_weaks.iter().all(|w| w.upgrade().is_none()));

    // Same actual birth/growth path with a deliberately unsupported kernel.
    // Failure keeps completed initializer mutations and permanently poisons.
    let mut bad = setup_generate(grown_diagnostic_program(18));
    let bp = bad.first.transform().phase().unwrap();
    let bf = bp.frame().clone(); let bu = bp.update().clone();
    let bs = bu.publish_owner_time_scale(&bad.instance, bf.clone(), 0.75).unwrap();
    let plan = SourceScopePlan::new_occupied(&bad.instance, bf, bu, SourceCpuQuality::Full, bs).unwrap();
    bad.instance.set_source_scope_plan(plan).unwrap();
    let err = bad.instance.tick_frame(0.1).unwrap_err();
    assert!(err.0.contains("mask 18"), "{}", err.0);
    assert_eq!(bad.instance.spawned_totals[1], 40);
    assert_eq!(bad.instance.frame, 0);
    assert!(bad.instance.committed_source_snapshot().is_err());
    assert!(bad.instance.tick_frame(0.1).unwrap_err().0.contains("poisoned"));

    // A public pool can be changed by a caller; a newly appended live row is
    // not an authenticated birth just because its old bytes look plausible.
    let mut missing = setup_generate(grown_diagnostic_program(17));
    let mp = missing.first.transform().phase().unwrap();
    let mf = mp.frame().clone(); let mu = mp.update().clone();
    let ms = mu.publish_owner_time_scale(&missing.instance, mf.clone(), 0.75).unwrap();
    let plan = SourceScopePlan::new_occupied(&missing.instance, mf, mu, SourceCpuQuality::Full, ms).unwrap();
    missing.instance.set_source_scope_plan(plan).unwrap();
    let copied_row = missing.instance.pools[0].particles[0].clone();
    missing.instance.pools[0].particles.push(copied_row);
    let ec = missing.instance.pools[0].ext_count;
    missing.instance.pools[0].ext.resize(ec * 2, Rv::default());
    let error = missing.instance.tick_frame(0.1).unwrap_err();
    assert!(error.0.contains("grown source layer 0 lane 1 has no actual birth owner"), "{}", error.0);
    assert_eq!(missing.instance.spawned_totals[1], 0);
    assert!(missing.instance.tick_frame(0.1).unwrap_err().0.contains("poisoned"));
    println!("GROWN DIAGNOSTIC: 40 genuine Generate/Kick births, lazy occupied B0clear, same-owner D8, endpoint20, foreign refusal, final weak owners/events0, partial40+poison; authored program, not four-skull qualification");
}

fn controlled_generate(event:Option<Vec<f32>>,symbol:Option<&str>)->Arc<EffectProgram> {
    use crate::pvm::bind::{ExternalBinding,Sampler,SamplerKind};
    let mut p=(*program(true,false)).clone();
    let mut constants=vec![0u8;192];
    let inputs=if event.is_some(){[0.,1.,0.,0.25]}else{[300.,1.,0.,1.]};
    for (i,x) in inputs.into_iter().enumerate(){constants[(i+1)*32..(i+1)*32+4].copy_from_slice(&f32::to_le_bytes(x));}
    constants[160..164].copy_from_slice(&7u32.to_le_bytes());
    let name=symbol.unwrap_or(if event.is_some(){"samplerEventStream:generate_int2_float_float_float_float_pCtxS"}else{"generate_int2_float_float_float_float_pCtxS"});
    let mut generate=call(0,&[0x09000000,0x20000001,0x20000002,0x20000003,0x20000004,REG_VOID],0x1c010000);
    if event.is_some(){generate.o[1]=3;}
    p.layers[0].time_fixed=Program{has_code:true,constants,functions:[name,"initPayload","kick"].iter().map(|s|FunctionBinding{symbol:(*s).into(),kind:funcs::resolve(s)}).collect(),
        externals:if event.is_some(){vec![ExternalBinding{slot:3,canonical:1,name:"ActualEventStream".into(),native_type:u32::MAX}]}else{vec![]},
        instructions:vec![generate,call(1,&[0x08000005,0x1c010000],REG_VOID),call(2,&[0x08000005],REG_VOID)],..Program::default()};
    p.layers[0].inv_life_slot=None;p.layers[0].life_ratio_slot=None;
    if let Some(times)=event{p.layers[0].samplers=vec![Sampler{name:"ActualEventStream".into(),kind:SamplerKind::EventStream(times)}];}
    Arc::new(p)
}
fn setup_generate(p:Arc<EffectProgram>)->TestOwner {
    let cfg=InstanceConfig{seed:SeedPolicy::Native{root_word:1158},slot_rule:SlotRule::Native,effect_id:1181,
        owner_q:Some([0.,0.,0.,1.]),owner_velocity:[2.,0.,0.],object_state:None,camera_position:[0.;3],color_variant:None,allow_reference_stubs:false,
        ..InstanceConfig::default()
    };
    let parent=ActualAppInstanceConfig::new(p,cfg,AppIdentity{application:1158,instance:1181,generation:3},SourceEpoch{installation:4,resource:5},Some(42)).unwrap();
    let context=SourceContext::new_source_defaults(1158,parent.source(),6);
    let owner=SourceOwner::admit(context.clone(),parent.clone(),7).unwrap();
    let scene=SourceCullScene::new_source_defaults(context.clone(),7);let f=frame(parent.clone(),0);
    let camera=scene.publish_camera(f.clock(),9,f.scene().view,matrix()).unwrap();
    let engine=SourceTimeContext::new_source_initialized(context);let update=engine.publish_update(f.clock(),0.08).unwrap();
    let instance=update.new_occupied_instance(owner.clone(),f,camera,bounds(),actions(),0,SourceScope::TimeFixed,Some(Arc::from([0])),TickTimes{scene_time:30.,effect_age:0.},FpPolicy::current_thread().unwrap()).unwrap();
    let first=instance.source_provider().unwrap().clone();TestOwner{parent,owner,scene,engine,instance,first}
}

#[test]
fn generate_real_span_compressed_queue_initializer_custody() {
    use crate::pvm::runtime::scopes::SourceScopePlan;
    let mut t=setup_generate(controlled_generate(None,None));
    let second=t.instance.pools[0].particles[0].clone();t.instance.pools[0].particles.push(second);
    let ec=t.instance.pools[0].ext_count;t.instance.pools[0].ext.resize(ec*2,Rv::default());
    let phase=t.first.transform().phase().unwrap();let f=phase.frame().clone();let update=phase.update().clone();
    let span=update.occupied_preliminary(&t.instance,f.clone(),0,SourceScope::TimeFixed,0,2).unwrap();
    let plan=SourceScopePlan::new(&t.instance,f,update,vec![span]).unwrap();t.instance.set_source_scope_plan(plan).unwrap();
    t.instance.tick_frame(0.1).unwrap();
    assert_eq!(t.instance.spawned_totals[1],600);
    assert_eq!(t.instance.committed_source_snapshot().unwrap().transform().phase().unwrap().kind(),SourcePhaseKind::InitializerGenerated);
    assert_eq!(t.instance.pools[0].particles[0].rng.0,1158+111);
    assert_eq!(t.instance.pools[0].particles[1].rng.0,1158+112);
    let ev0=t.instance.source_payload(1,0).unwrap().clone();
    let ev256=t.instance.source_payload(1,256).unwrap().clone();
    assert_eq!(ev0.parent_rng,ev256.parent_rng); // fresh copied seed at next compressed task
    assert_ne!(ev0.lerped_time.to_bits(),ev256.lerped_time.to_bits());
    assert!(t.instance.source_payload(1,599).is_some());
    let time=ev256.source_time.as_ref().unwrap();assert_eq!(time.source_lane(),0);
    let weak_owner=Arc::downgrade(&t.owner);let weak_context=Arc::downgrade(t.owner.context());
    let weak_program=Arc::downgrade(&t.instance.program);drop(t);
    assert!(weak_owner.upgrade().is_none());assert!(weak_context.upgrade().is_some());assert!(weak_program.upgrade().is_some());
    drop(ev0);drop(ev256);assert!(weak_context.upgrade().is_none());assert!(weak_program.upgrade().is_none());
    println!("GENERATE actual2-lane scalar-VM span -> compressed600 -> owned256/256/88 task times -> actual600 initializers; parent seeds unchanged; escaped event retains program/context; final release0");
}

#[test]
fn generate_eventstream_order_receiver_and_poison_boundaries() {
    use crate::pvm::bind::SamplerKind;
    for symbol in ["unsupportedClass:generate_int2_float_float_float_float_pCtxS","generate_int2_float_float_float_float_pCtxS"] {
        let mut t=setup_generate(controlled_generate(Some(vec![0.]),Some(symbol)));
        let err=t.instance.tick_frame(0.1).unwrap_err();assert!(err.0.contains("signature") || err.0.contains("period"),"{}",err.0);
        assert_eq!(t.instance.frame,0);assert!(t.instance.tick_frame(0.1).unwrap_err().0.contains("poisoned"));
    }
    for mode in 0..3 {
        let mut p=(*controlled_generate(Some(vec![0.]),None)).clone();
        match mode {0=>p.layers[0].samplers.clear(),1=>p.layers[0].samplers[0].kind=SamplerKind::None,_=>{let duplicate=p.layers[0].samplers[0].clone();p.layers[0].samplers.push(duplicate)}}
        let mut t=setup_generate(Arc::new(p));let err=t.instance.tick_frame(0.1).unwrap_err();
        assert!(err.0.contains("receiver") || err.0.contains("sampler"),"{}",err.0);
        assert!(t.instance.committed_source_snapshot().is_err());
    }
    let mut t=setup_generate(controlled_generate(Some(vec![0.,0.5,0.]),None));
    t.instance.tick_frame(0.1).unwrap();assert_eq!(t.instance.spawned_totals[1],3);
    let times:Vec<_>=(0..3).map(|i|t.instance.source_payload(1,i).unwrap().lerped_time).collect();
    assert_eq!(times,[0.25,0.125,0.25]); // stored order, no sort/Times-as-event-time substitution
    let mut empty=setup_generate(controlled_generate(Some(vec![]),None));empty.instance.tick_frame(0.1).unwrap();assert_eq!(empty.instance.spawned_totals[1],0);
    println!("GENERATE genuine runtime receiver missing/wrong/duplicate/wrongfamily refused before commit; no retry; nonmonotonic stored order preserved when counters coherent; empty distinct");
}

#[test]
fn generate_actual_four_refuse_missing_owner_matrices_without_commit() {
    use crate::pvm::runtime::scopes::SourceScopePlan;
    let mut report=Vec::new();
    for (name,program) in crate::test_inputs::skull_programs() {
        let mut t=setup_generate(program);
        for n in 0..2 {
            let (f,update)=if n==0 {let p=t.first.transform().phase().unwrap();(p.frame().clone(),p.update().clone())} else {
                let f=frame(t.parent.clone(),n);let u=t.engine.publish_update(f.clock(),0.08).unwrap();
                let p=u.occupied_preliminary(&t.instance,f.clone(),0,SourceScope::TimeFixed,0,1).unwrap();
                let transform=phase_context(f.clone(),p,n);
                let camera=t.scene.publish_camera(f.clock(),9,f.scene().view,matrix()).unwrap();
                let step=t.owner.begin_step(transform,camera,bounds(),actions()).unwrap();
                t.instance.set_source_provider(step).unwrap();(f,u)
            };
            let mut phases=Vec::new();
            for l in 0..t.instance.pools.len() {
                for scope in [SourceScope::Init,SourceScope::Physics,SourceScope::TimeFixed,SourceScope::TimeVarying] {
                    phases.push(update.occupied_preliminary(&t.instance,f.clone(),l,scope,0,t.instance.pools[l].particles.len()).unwrap());
                }
            }
            t.instance.set_source_scope_plan(SourceScopePlan::new(&t.instance,f,update,phases).unwrap()).unwrap();
            let result=t.instance.tick_frame(0.1);
            if n==0 {result.unwrap();continue;}
            let err = result.expect_err("occupied source requires full owner matrices");
            let spawned = t.instance.spawned_totals.clone();
            assert!(err.0.contains("source17 actual full owner matrices absent"), "{name}: {}", err.0);
            if name.contains("/skull_unholy/") {
                assert_eq!(spawned.iter().sum::<u64>(), 0, "{name}: {spawned:?}");
            }
            assert_eq!(t.instance.frame,1);assert!(t.instance.committed_source_snapshot().is_err());
            assert!(t.instance.tick_frame(0.1).unwrap_err().0.contains("poisoned"));
            println!("ACTUAL_SOURCE_FRONTIER {name} spawned={spawned:?} error={}",err.0);
            report.push(serde_json::json!({"source":name,"spawned":spawned,"error":err.0,"host_frames_committed":1,"scope":"new actual source first-birth attempt; explicit unresolved next-scope refusal, not full four-effect success"}));
        }
    }
    if let Ok(path)=std::env::var("PVM_CONTEXT_RUNTIME_REPORT") {std::fs::write(path,serde_json::to_vec_pretty(&report).unwrap()).unwrap();}
}


#[test]
fn generate_actual_four_root_cohort_and_event_boundary() {
    use crate::pvm::runtime::{cohort::tick_source_cohort,scopes::SourceScopePlan};
    use crate::pvm::funcs::generate;
    let programs=crate::test_inputs::skull_programs();assert_eq!(programs.len(),4);
    let source=SourceEpoch{installation:4,resource:5};
    let context=SourceContext::new_source_defaults(1158,source,1181);
    let engine=SourceTimeContext::new_source_initialized(context.clone());
    let scene=SourceCullScene::new_source_defaults(context.clone(),7);
    let mut instances=Vec::new();let mut samples=Vec::new();let mut names=Vec::new();
    let mut shared=None;let mut camera=None;
    for (index,(name,program)) in programs.into_iter().enumerate() {
        assert!(program.unresolved_functions.is_empty() && program.reference_stubs.is_empty());
        let cfg=InstanceConfig{seed:SeedPolicy::Native{root_word:0xa1181000+index as u32},slot_rule:SlotRule::Native,
            effect_id:11810+index as i32,owner_q:Some([0.,0.,0.,1.]),owner_velocity:[2.,0.,0.],
            object_state:None,camera_position:[0.;3],color_variant:None,allow_reference_stubs:false,
            ..InstanceConfig::default()
        };
        let parent=ActualAppInstanceConfig::new(program,cfg,AppIdentity{application:1158,instance:index as u64+1,generation:1181},source,Some(42)).unwrap();
        let f=frame(parent,0);
        let update=shared.get_or_insert_with(||engine.publish_update(f.clock(),0.08).unwrap()).clone();
        let cam=camera.get_or_insert_with(||scene.publish_camera(f.clock(),9,f.scene().view,matrix()).unwrap()).clone();
        let mut instance=update.new_occupied_instance(SourceOwner::admit(context.clone(),f.parent().clone(),index as u64+1).unwrap(),
            f.clone(),cam,bounds(),actions(),0,SourceScope::TimeFixed,Some(Arc::from([0])),
            TickTimes{scene_time:30.,effect_age:0.},FpPolicy::current_thread().unwrap()).unwrap();
        let root=instance.context().unwrap().phase().unwrap().clone();
        let init=update.occupied_preliminary(&instance,f.clone(),0,SourceScope::Init,0,1).unwrap();
        instance.set_source_scope_plan(SourceScopePlan::new(&instance,f,update.clone(),vec![root,init]).unwrap()).unwrap();
        let step=instance.source_provider().unwrap().clone();
        samples.push(SourceUpdateSample{update,transform:step.transform().clone(),provider:SourceStepPublication::Existing(step)});
        instances.push(instance);names.push(name);
    }
    let host=samples[0].transform.frame().clock();
    let mut borrowed:Vec<_>=instances.iter_mut().collect();
    let mut pending=Some(samples);
    tick_source_cohort(&mut borrowed,host,|k,_,_|{assert_eq!(k,0);Ok(pending.take().unwrap())}).unwrap();
    drop(borrowed);
    for (instance,name) in instances.iter().zip(names) {
        let snapshot=instance.committed_source_snapshot().unwrap();
        assert_eq!(instance.frame,1);assert_eq!(snapshot.spawned_totals().iter().sum::<u64>(),0);
        let lp=&instance.program.layers[0];let scope=&lp.time_fixed;
        let ins=&scope.instructions[15];
        let phase=snapshot.transform().phase().unwrap().clone();
        assert_eq!(instance.program.event_stream_generate(lp,scope,ins).unwrap().times(),[0.]);
        // This next-window call is the same immutable original instruction and
        // actual source phase, with explicit controlled VM operands. It is not
        // a claim that the outer second-frame/native span schedule is closed.
        let args=[Rv{l:[0,0,0,0],n:2,b:crate::pvm::vm::bank::INT2},Rv::scalar(0.),Rv::scalar(0.1),Rv::scalar(0.),Rv::scalar(0.1)];
        let cache=generate::build(instance.program.clone(),lp,scope,ins,phase,9,&[args]).unwrap();
        assert_eq!(cache.outputs[0].l,[0,1,9,0]);
        let events=cache.lane_events(0).unwrap();assert_eq!(events.len(),1);
        assert_eq!(events[0].value().to_bits(),0.1f32.to_bits()); // C8+f4, not stored Times0
        println!("FOUR_SOURCE {name}: actual new/tick committed first [0,0) empty; original bound next-window callback time0.1; outer later-span qualification remains explicit");
    }
}

fn call(slot: u32, args: &[u32], ret: u32) -> Ins {
    Ins {
        sampler_index: None,
        op: 0x53,
        argc: 5,
        o: [0, u32::MAX, slot, args.len() as u32, ret],
        extra: args.iter().flat_map(|r| [0, *r]).collect(),
    }
}
fn point_program() -> Program {
    let mut constants = vec![0u8; 64];
    constants[..4].copy_from_slice(&20f32.to_le_bytes());
    constants[32..36].copy_from_slice(&107u32.to_le_bytes());
    Program {
        has_code: true,
        constants,
        functions: vec![FunctionBinding {
            symbol: "xform_w2l_f_masked_float3_int_pCtxS".into(),
            kind: funcs::resolve("xform_w2l_f_masked_float3_int_pCtxS"),
        }],
        instructions: vec![call(0, &[0x22000000, 0x1a000001, REG_VOID], 0x22010000)],
        ..Program::default()
    }
}
fn program(event: bool, bad_second: bool) -> Arc<EffectProgram> {
    let point = point_program();
    let mut layers = vec![LayerProgram {
        id: 0,
        source_uid: "controlled-time".into(),
        time_fixed: point.clone(),
        external_count: 2,
        inv_life_slot: Some(1),
        life_ratio_slot: Some(0),
        registers_per_bank: [0, 4, 0, 0],
        ..LayerProgram::default()
    }];
    let mut routes = Vec::new();
    if event {
        let mut constants = vec![0; 96];
        constants[..4].copy_from_slice(&(-1i32).to_le_bytes());
        constants[32..36].copy_from_slice(&0.5f32.to_le_bytes());
        constants[64..68].copy_from_slice(&7u32.to_le_bytes());
        layers[0].time_fixed = Program {
            has_code: true,
            constants,
            functions: ["trigger", "initPayload", "kick"]
                .iter()
                .map(|s| FunctionBinding {
                    symbol: (*s).into(),
                    kind: funcs::resolve(s),
                })
                .collect(),
            instructions: vec![
                call(0, &[0x08000000, 0x20000001], 0x1c010000),
                call(1, &[0x08000002, 0x1c010000], REG_VOID),
                call(2, &[0x08000002], REG_VOID),
            ],
            ..Program::default()
        };
        layers.push(LayerProgram {
            id: 1,
            source_uid: "actual-trigger-child".into(),
            init: point,
            registers_per_bank: [0, 4, 0, 0],
            ..LayerProgram::default()
        });
        routes.push(Route {
            channel: "actual-trigger".into(),
            target: 1,
            global_event: 7,
        });
    }
    let _ = bad_second;
    Arc::new(EffectProgram {
        probe_host_functions: Vec::new(),
        layers,
        routes,
        child_rsm: Some(1158),
        max_tick_delta: Ok(Some(0.1)),
        max_tick_count: Ok(Some(10)),
        unresolved_functions: Vec::new(),
        reference_stubs: Vec::new(),
        model: crate::pvm::asset::Model {
            version: (2, 9, 5),
            revision: 8000,
            objects: Vec::new(),
        },
    })
}
fn frame(parent: Arc<ActualAppInstanceConfig>, n: u64) -> Arc<FrameContext> {
    let d = 0.1f32;
    let c = ClockFrame {
        sequence: 10 + n,
        previous_seconds: n as f64 * f64::from(d),
        current_seconds: (n + 1) as f64 * f64::from(d),
        delta_seconds: d,
    };
    let pose = |i: u64| Pose {
        t: [10. + 4. * i as f32, 0., 0.],
        q: [0., 0., 0., 1.],
    };
    let o = OwnerFrame {
        owner: 42,
        previous: PoseSample {
            sequence: 9 + n,
            seconds: c.previous_seconds,
            pose: pose(n),
        },
        current: PoseSample {
            sequence: 10 + n,
            seconds: c.current_seconds,
            pose: pose(n + 1),
        },
        velocity: [2., 0., 0.],
    };
    FrameContext::new(
        parent.clone(),
        c,
        Some(o),
        SceneFrame {
            app: parent.app(),
            source: parent.source(),
            scene_generation: 7,
            view_generation: 9,
            scene_l2w: [
                [1., 0., 0., o.current.pose.t[0]],
                [0., 1., 0., 0.],
                [0., 0., 1., 0.],
            ],
            view: ViewInput {
                view: [
                    1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
                ],
            },
        },
    )
    .unwrap()
}
fn actions() -> SourceActions {
    SourceActions {
        running: None,
        rendering: RenderingPolicy::Keep,
        update: TransformUpdate::Dirty,
        discontinuity: Discontinuity::None,
    }
}
fn bounds() -> SourceBounds {
    SourceBounds::Present {
        min: [-0.5; 3],
        max: [0.5; 3],
    }
}
fn matrix() -> [[f32; 4]; 4] {
    [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ]
}
struct TestOwner {
    parent: Arc<ActualAppInstanceConfig>,
    owner: Arc<SourceOwner>,
    scene: Arc<SourceCullScene>,
    engine: Arc<SourceTimeContext>,
    instance: EffectInstance,
    first: Arc<SourceStep>,
}
fn setup(event: bool) -> TestOwner {
    let mut cfg = InstanceConfig::default();
    cfg.seed = SeedPolicy::Native { root_word: 1158 };
    cfg.slot_rule = SlotRule::Native;
    cfg.effect_id = 1158;
    cfg.owner_q = Some([0., 0., 0., 1.]);
    cfg.owner_velocity = [2., 0., 0.];
    let parent = ActualAppInstanceConfig::new(
        program(event, false),
        cfg,
        AppIdentity {
            application: 1158,
            instance: 1,
            generation: 3,
        },
        SourceEpoch {
            installation: 4,
            resource: 5,
        },
        Some(42),
    )
    .unwrap();
    let context = SourceContext::new_source_defaults(1158, parent.source(), 6);
    let owner = SourceOwner::admit(context.clone(), parent.clone(), 7).unwrap();
    let scene = SourceCullScene::new_source_defaults(context.clone(), 7);
    let f = frame(parent.clone(), 0);
    let camera = scene
        .publish_camera(f.clock(), 9, f.scene().view, matrix())
        .unwrap();
    let engine = SourceTimeContext::new_source_initialized(context);
    let update = engine.publish_update(f.clock(), 0.08).unwrap();
    let instance = update
        .new_occupied_instance(
            owner.clone(),
            f,
            camera,
            bounds(),
            actions(),
            0,
            SourceScope::TimeFixed,
            Some(Arc::from([0])),
            TickTimes {
                scene_time: 30.,
                effect_age: 0.,
            },
            FpPolicy::current_thread().unwrap(),
        )
        .unwrap();
    let first = instance.source_provider().unwrap().clone();
    TestOwner {
        parent,
        owner,
        scene,
        engine,
        instance,
        first,
    }
}

fn phase_context(
    f: Arc<FrameContext>,
    p: Arc<SourcePhase>,
    n: u64,
) -> Arc<SourceTransformContext> {
    SourceTransformContext::from_phase(
        f,
        p,
        Some(Arc::from([0])),
        TickTimes {
            scene_time: 30. + n as f32 * 0.1,
            effect_age: n as f32 * 0.1,
        },
        FpPolicy::current_thread().unwrap(),
    )
    .unwrap()
}
fn batch(test: &TestOwner, bad_second: bool) -> Arc<SourceSubstepBatch> {
    batch_at(test, bad_second, 0)
}
fn batch_at(test: &TestOwner, bad_second: bool, start: u64) -> Arc<SourceSubstepBatch> {
    let mut samples = Vec::new();
    for n in start..start + 2 {
        let f = if n == 0 {
            test.first.transform().frame().clone()
        } else {
            frame(test.parent.clone(), n)
        };
        let update = if n == 0 {
            test.first.transform().phase().unwrap().update().clone()
        } else {
            test.engine.publish_update(f.clock(), 0.08).unwrap()
        };
        let phase = update
            .occupied_preliminary(
                &test.instance,
                f.clone(),
                0,
                if bad_second && n == 1 {
                    SourceScope::Init
                } else {
                    SourceScope::TimeFixed
                },
                0,
                1,
            )
            .unwrap();
        let context = phase_context(f, phase, n);
        samples.push(SourceUpdateSample {
            transform: context,
            update,
            provider: if n == 0 {
                SourceStepPublication::Existing(test.first.clone())
            } else {
                SourceStepPublication::Advance {
                    scene: test.scene.clone(),
                    clip_columns: matrix(),
                    bounds: bounds(),
                    actions: actions(),
                }
            },
        });
    }
    SourceSubstepBatch::new(
        test.owner.clone(),
        ClockFrame {
            sequence: 100 + start / 2,
            previous_seconds: f64::from(0.1f32) * start as f64,
            current_seconds: f64::from(0.1f32) * (start + 2) as f64,
            delta_seconds: 0.2,
        },
        samples,
    )
    .unwrap()
}

#[test]
fn time_actual_source_update_and_batch_continuity() {
    let mut test = setup(false);
    assert_eq!(test.engine.guard.to_bits(), 0x7f800000);
    let other = SourceTimeContext::new_source_initialized(test.owner.context().clone());
    assert!(Arc::ptr_eq(&other, &test.engine));
    assert!(
        SourceSubstepBatch::new(
            test.owner.clone(),
            ClockFrame {
                sequence: 100,
                previous_seconds: 0.,
                current_seconds: 0.2,
                delta_seconds: 0.2
            },
            Vec::new()
        )
        .is_err()
    );
    let b = batch(&test, false);
    assert_eq!(b.step_seconds().to_bits(), 0.1f32.to_bits());
    assert_eq!(b.samples()[0].update.interval(), 0.08);
    assert_eq!(b.samples()[0].update.accumulated(), f64::from(0.08f32));
    assert_eq!(b.samples()[1].update.accumulated(), f64::from(0.08f32) * 2.);
    assert_eq!(
        b.samples()[0]
            .transform
            .phase()
            .unwrap()
            .views()
            .0
            .stride_bytes(),
        0
    );
    test.instance
        .tick_frame_with_source_batch(b.clone())
        .unwrap();
    assert_eq!(test.instance.frame, 1);
    assert!((test.instance.pools[0].particles[0].regs[1][0].f(0) - 6.).abs() < 1e-5);
    let continuation = batch_at(&test, false, 2);
    test.instance
        .tick_frame_with_source_batch(continuation)
        .unwrap();
    assert_eq!(test.instance.frame, 2);
    assert!((test.instance.pools[0].particles[0].regs[1][0].f(0) + 2.).abs() < 1e-5);
    assert!(test.instance.tick_frame_with_source_batch(b).is_err());
    assert!(
        test.instance
            .tick_frame(0.1)
            .err()
            .unwrap()
            .0
            .contains("poisoned")
    );
    println!(
        "TIME two consecutive batches N2 actual dt=.2 step=.1 sourceD=.08 frameCommit2; distinct actual source clocks/poses and replay refused"
    );
}

#[test]
fn time_actual_trigger_retained_initializer_interpolates() {
    let mut test = setup(true);
    let b = batch(&test, false);
    test.instance.tick_frame_with_source_batch(b).unwrap();
    let first = &test.instance.pools[1].particles[0].regs[1][0];
    let second = &test.instance.pools[1].particles[1].regs[1][0];
    assert!((first.f(0) - 8.).abs() < 2e-5);
    assert!((second.f(0) - 4.).abs() < 2e-5);
    let event = test.instance.source_payload(1, 1).unwrap().clone();
    assert_eq!(event.lerped_time.to_bits(), 0.04f32.to_bits());
    assert_eq!(
        event.source_time.as_ref().unwrap().value().to_bits(),
        0.04f32.to_bits()
    );
    let phase = test.instance.context().unwrap().phase().unwrap();
    let (b, c) = phase.views();
    assert_eq!((b.count(), b.stride_bytes(), c.stride_bytes()), (1, 4, 4));
    assert!(Arc::ptr_eq(b.backing(), c.backing()));
    assert_eq!(b.value().to_bits(), 0.04f32.to_bits());
    println!(
        "TIME actual Trigger->InitPayload->Kick->route/drain->packed equal B8/C8 .04, alpha .5, actual init outputs8/4"
    );
}

#[test]
fn time_life_fields_real_storage_side_effect_and_missing_refusal() {
    let mut test = setup(false);
    let f = test.first.transform().frame().clone();
    let u = test.first.transform().phase().unwrap().update().clone();
    assert!(
        u.publish_time_scale(&test.instance, &f, 0, Arc::from([]))
            .is_err()
    );
    let scales = u
        .publish_time_scale(&test.instance, &f, 0, Arc::from([1.]))
        .unwrap();
    test.instance.pools[0].ext[0] = Rv::scalar(1.5);
    test.instance.pools[0].ext[1] = Rv::scalar(2.);
    test.instance.pools[0].particles[0].life_ratio = 1.5;
    let p = u
        .life_endpoint_first(
            &mut test.instance,
            f.clone(),
            0,
            SourceScope::TimeFixed,
            0,
            1,
            &scales,
        )
        .unwrap();
    assert_eq!(p.views().1.value().to_bits(), 0.08f32.to_bits());
    assert_eq!(p.views().1.stride_bytes(), 4);
    assert_eq!(test.instance.pools[0].ext[0].f(0), 1.);
    assert_eq!(test.instance.pools[0].particles[0].life_ratio, 1.);
    test.instance.pools[0].ext[0] = Rv::scalar(0.5);
    test.instance.pools[0].ext[1] = Rv::scalar(0.);
    let p = u
        .life_endpoint_first(
            &mut test.instance,
            f.clone(),
            0,
            SourceScope::TimeFixed,
            0,
            1,
            &scales,
        )
        .unwrap();
    assert_eq!(p.views().1.value(), 0.08);
    assert!(
        u.conditional_second_span()
            .err()
            .unwrap()
            .0
            .contains("second span requires the compaction caller and the original incoming time view")
    );
    assert!(
        u.occupied_preliminary(&test.instance, f, 0, SourceScope::TimeFixed, 0, 2)
            .is_err()
    );
    assert!(
        ScalarTimeView::new(Arc::from([1.]), 0, 2, 4)
            .unwrap()
            .checked_extent()
            .is_err()
    );
}

#[test]
fn time_packed_endpoints_guard_and_partial_poison() {
    let test = setup(false);
    let f = test.first.transform().frame().clone();
    let u = test.first.transform().phase().unwrap().update().clone();
    let occupied = u
        .occupied_preliminary(
            &test.instance,
            f.clone(),
            0,
            SourceScope::TimeFixed,
            0,
            1,
        )
        .unwrap();
    let event = occupied.trigger(0, 0, 1., 7).unwrap();
    assert_eq!(event.value(), 0.);
    let packed = ScalarTimeView::new(event.time.clone(), 0, 1, 4).unwrap();
    let phase = SourcePhase::build(
            &test.owner,
        u.clone(),
        f.clone(),
        0,
        SourceScope::TimeFixed,
        0,
        1,
        SourcePhaseKind::InitializerTrigger,
        packed.clone(),
        packed,
    )
    .unwrap();
    let context = phase_context(f.clone(), phase, 0);
    assert!((context.point107(107, [20., 0., 0.]).unwrap()[0] - 6.).abs() < 2e-5); // packed0 chooses CURRENT, not previous10
    let packed = ScalarTimeView::new(Arc::from([0.08]), 0, 1, 4).unwrap();
    let phase = SourcePhase::build(
            &test.owner,
        u,
        f.clone(),
        0,
        SourceScope::TimeFixed,
        0,
        1,
        SourcePhaseKind::InitializerTrigger,
        packed.clone(),
        packed,
    )
    .unwrap();
    assert!(
        (phase_context(f, phase, 0)
            .point107(107, [20., 0., 0.])
            .unwrap()[0]
            - 10.)
            .abs()
            < 2e-5
    );
    let mut test = setup(false);
    let b = batch(&test, true);
    let e = test
        .instance
        .tick_frame_with_source_batch(b)
        .err()
        .unwrap();
    assert!(e.0.contains("selected scope/phase"), "{}", e.0);
    assert_eq!(test.instance.frame, 0);
    assert!((test.instance.pools[0].particles[0].regs[1][0].f(0) - 10.).abs() < 1e-5);
    assert!(
        test.instance
            .tick_frame(0.1)
            .err()
            .unwrap()
            .0
            .contains("poisoned")
    );
}

#[test]
fn time_rotated_interpolation_hemisphere_and_domain() {
    // Analytic endpoint/midpoint controls, not native execution/bit-exact vectors.
    // A 180-degree Z endpoint is deliberately different from the previous pose.
    let test = setup(false);
    let f = test.first.transform().frame().clone();
    let mut owner = f.owner().unwrap();
    owner.current.pose.q = [0., 0., 1., 0.];
    let rotated =
        FrameContext::new(test.parent.clone(), f.clock(), Some(owner), f.scene()).unwrap();
    let u = test.first.transform().phase().unwrap().update().clone();
    for (b8, expected) in [
        (0., [-6., 0., 0.]),
        (0.04, [0., -8., 0.]),
        (0.08, [10., 0., 0.]),
    ] {
        let view = ScalarTimeView::new(Arc::from([b8]), 0, 1, 4).unwrap();
        let p = SourcePhase::build(
            &test.owner,
            u.clone(),
            rotated.clone(),
            0,
            SourceScope::TimeFixed,
            0,
            1,
            SourcePhaseKind::InitializerTrigger,
            view.clone(),
            view,
        )
        .unwrap();
        let context = phase_context(rotated.clone(), p, 0);
        let actual = context.point107(107, [20., 0., 0.]).unwrap();
        for i in 0..3 {
            assert!(
                (actual[i] - expected[i]).abs() < 1e-4,
                "b8={b8} got={actual:?} expected={expected:?}"
            );
        }
    }
    let previous = Pose {
        q: [0., 0., 0., -1.],
        t: [10., 0., 0.],
    };
    let current = Pose {
        q: [0., 0., 0., 1.],
        t: [14., 0., 0.],
    };
    let value = super::super::interpolation::point(
        previous,
        current,
        [20., 0., 0.],
        0.08,
        0.04,
        0.04,
        f32::INFINITY,
    )
    .unwrap();
    assert!((value[0] - 8.).abs() < 1e-5);
    let zero = Pose {
        q: [0.; 4],
        t: [0.; 3],
    };
    assert!(
        super::super::interpolation::point(zero, zero, [1.; 3], 0.08, 0., 0., f32::INFINITY)
            .is_err()
    );
    assert!(
        super::super::interpolation::point(previous, current, [1.; 3], 0.08, 0., 0., 0.)
            .is_err()
    );
    assert!(
        super::super::interpolation::point(
            previous,
            current,
            [1.; 3],
            0.08,
            f32::MAX,
            0.,
            f32::INFINITY
        )
        .is_err()
    );
}

#[test]
fn time_source_views_foreign_epochs_storage_and_release() {
    let mut test = setup(false);
    let weak_owner = Arc::downgrade(&test.owner);
    let weak_engine = Arc::downgrade(&test.engine);
    let weak_context = Arc::downgrade(test.owner.context());
    let f = test.first.transform().frame().clone();
    let u = test.first.transform().phase().unwrap().update().clone();
    assert!(test.engine.publish_update(f.clock(), 0.08).is_err());
    let foreign = setup(false);
    assert!(
        u.occupied_preliminary(
            &foreign.instance,
            f.clone(),
            0,
            SourceScope::TimeFixed,
            0,
            1
        )
        .is_err()
    );
    let foreign_context = SourceContext::new_source_defaults(1158, test.parent.source(), 6);
    let foreign_engine = SourceTimeContext::new_source_initialized(foreign_context.clone());
    let foreign_update = foreign_engine.publish_update(f.clock(), 0.08).unwrap();
    assert!(
        foreign_update
            .occupied_preliminary(
                &test.instance,
                f.clone(),
                0,
                SourceScope::TimeFixed,
                0,
                1
            )
            .is_err()
    );
    assert!(
        u.occupied_preliminary(
            &test.instance,
            f.clone(),
            0,
            SourceScope::TimeFixed,
            0,
            0
        )
        .is_err()
    );
    let scales = u
        .publish_time_scale(&test.instance, &f, 0, Arc::from([1.]))
        .unwrap();
    // Actual mutable diagnostic pool storage: adding a lane invalidates an old
    // full TimeScale view. The strict helper refuses before indexing/mutation.
    let copy = test.instance.pools[0].particles[0].clone();
    test.instance.pools[0].particles.push(copy);
    test.instance.pools[0].ext.resize(4, Rv::default());
    assert!(
        u.life_endpoint_first(
            &mut test.instance,
            f.clone(),
            0,
            SourceScope::TimeFixed,
            0,
            2,
            &scales
        )
        .is_err()
    );
    assert_eq!(test.instance.pools[0].particles[0].life_ratio, 0.);
    let scales2 = u
        .publish_time_scale(&test.instance, &f, 0, Arc::from([1., 1.]))
        .unwrap();
    test.instance.pools[0].ext[0] = Rv::scalar(0.5);
    test.instance.pools[0].ext[1] = Rv::scalar(10.);
    test.instance.pools[0].ext[2] = Rv::scalar(1.5);
    test.instance.pools[0].ext[3] = Rv::scalar(10.);
    let phase = u
        .life_endpoint_first(
            &mut test.instance,
            f.clone(),
            0,
            SourceScope::TimeFixed,
            0,
            2,
            &scales2,
        )
        .unwrap();
    let forwarded = phase
        .forward_common(&test.instance, SourceScope::TimeVarying, 1, 1)
        .unwrap();
    assert_eq!(forwarded.kind(), SourcePhaseKind::ForwardedCommon);
    assert!(Arc::ptr_eq(
        phase.views().1.backing(),
        forwarded.views().1.backing()
    ));
    assert_eq!(forwarded.views().1.stride_bytes(), 4);
    assert_eq!(forwarded.views().1.count(), 1);
    assert_eq!(forwarded.views().1.value().to_bits(), 0.05f32.to_bits());
    assert!(
        phase
            .forward_common(&test.instance, SourceScope::TimeFixed, 1, 2)
            .is_err()
    );
    assert!(
        SourceTransformContext::from_phase(
            frame(test.parent.clone(), 0),
            phase.clone(),
            Some(Arc::from([0])),
            TickTimes {
                scene_time: 1.,
                effect_age: 0.
            },
            FpPolicy::current_thread().unwrap()
        )
        .is_err()
    );
    let w = Arc::downgrade(phase.views().1.backing());
    drop(scales);
    drop(scales2);
    drop(u);
    drop(phase);
    drop(f);
    drop(test);
    assert!(weak_owner.upgrade().is_none());
    assert!(w.upgrade().is_some());
    assert!(weak_engine.upgrade().is_some());
    assert!(weak_context.upgrade().is_some());
    drop(forwarded);
    assert!(w.upgrade().is_none());
    assert!(weak_engine.upgrade().is_none());
    assert!(weak_context.upgrade().is_none());
}

// 1179 regression controls use only genuine public production constructors and
// retained phases. No private SourcePhase::build or invented phase token.
fn owner_peer(
    parent:Arc<ActualAppInstanceConfig>,frame:Arc<FrameContext>,context:Arc<SourceContext>,
    update:Option<Arc<SourceUpdate>>,generation:u64,
)->TestOwner {
    let owner=SourceOwner::admit(context.clone(),parent.clone(),generation).unwrap();
    let scene=SourceCullScene::new_source_defaults(context.clone(),7);
    let camera=scene.publish_camera(frame.clock(),9,frame.scene().view,matrix()).unwrap();
    let engine=SourceTimeContext::new_source_initialized(context);
    let update=update.unwrap_or_else(||engine.publish_update(frame.clock(),0.125).unwrap());
    let instance=update.new_occupied_instance(owner.clone(),frame,camera,bounds(),actions(),0,SourceScope::TimeFixed,Some(Arc::from([0])),TickTimes{scene_time:30.,effect_age:0.},FpPolicy::current_thread().unwrap()).unwrap();
    let first=instance.source_provider().unwrap().clone();TestOwner{parent,owner,scene,engine,instance,first}
}
fn owner_record(value:serde_json::Value) {
    println!("OWNER BEFORE_ASSERT {value}");
    if let Ok(path)=std::env::var("PVM_OWNER_REPORT") {
        use std::io::Write;let mut f=std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();writeln!(f,"{value}").unwrap();
    }
}
#[test]
fn owner_cross_context_same_parent_frame_public_install() {
    let mut a=setup(false);let frame=a.first.transform().frame().clone();
    let context_b=SourceContext::new_source_defaults(1158,a.parent.source(),6);
    let b=owner_peer(a.parent.clone(),frame,context_b,None,77);
    let phase=b.first.transform().phase().unwrap().clone();let before=a.instance.source_provider().unwrap().clone();let clock=a.engine.clone();
    let accepted=a.instance.install_phase(phase).is_ok();
    owner_record(serde_json::json!({"case":"foreign-context SAME actual parent/frame","install_accepted":accepted,"provider_changed":!Arc::ptr_eq(&before,a.instance.source_provider().unwrap()),"frame":a.instance.frame}));
    assert!(!accepted,"valid foreign-context phase was installed on another actual owner");
    assert!(Arc::ptr_eq(&before,a.instance.source_provider().unwrap()));assert!(before.light_host_flag().is_ok());assert_eq!(a.instance.frame,0);assert_eq!(a.instance.pools[0].particles[0].regs[1][0].f(0),0.);assert!(a.owner.context().live_lights(&a.owner).unwrap().is_empty());assert!(Arc::ptr_eq(&clock,&a.engine));
}
#[test]
fn owner_retired_owner_same_context_public_install_forward_batch() {
    let a=setup(false);let frame=a.first.transform().frame().clone();let old_transform=a.first.transform().clone();let old_phase=old_transform.phase().unwrap().clone();let update=old_phase.update().clone();let context=a.owner.context().clone();
    assert!(SourceOwner::admit(context.clone(),a.parent.clone(),78).is_err()); // same active EffectID cannot coexist
    a.owner.retire();let mut b=owner_peer(a.parent.clone(),frame.clone(),context,Some(update.clone()),79);let before=b.first.clone();
    let installed=b.instance.install_phase(old_phase.clone()).is_ok();
    let forwarded=old_phase.forward_common(&b.instance,SourceScope::TimeFixed,0,1).is_ok();
    let rebuilt=SourceTransformContext::from_phase(frame.clone(),old_phase,Some(Arc::from([0])),TickTimes{scene_time:30.,effect_age:0.},FpPolicy::current_thread().unwrap()).is_ok();
    let batched=SourceSubstepBatch::new(b.owner.clone(),frame.clock(),vec![SourceUpdateSample{transform:old_transform,update,provider:SourceStepPublication::Existing(before.clone())}]).is_ok();
    owner_record(serde_json::json!({"case":"retired owner replaced SAME context/parent/frame","install_accepted":installed,"forward_accepted":forwarded,"from_phase_accepted":rebuilt,"batch_accepted":batched,"provider_changed":!Arc::ptr_eq(&before,b.instance.source_provider().unwrap()),"frame":b.instance.frame}));
    assert!(!installed&&!forwarded&&!rebuilt&&!batched,"retired owner timing was rebound to replacement owner");
    assert!(Arc::ptr_eq(&before,b.instance.source_provider().unwrap()));assert!(before.light_host_flag().is_ok());assert_eq!(b.instance.frame,0);assert_eq!(b.instance.pools[0].particles[0].regs[1][0].f(0),0.);assert!(b.owner.context().live_lights(&b.owner).unwrap().is_empty());
}

#[test]
fn owner_provider_admission_before_state_and_same_owner_execution() {
    let b=setup(false);let frame=b.first.transform().frame().clone();let context=SourceContext::new_source_defaults(1158,b.parent.source(),6);
    let owner=SourceOwner::admit(context.clone(),b.parent.clone(),81).unwrap();let scene=SourceCullScene::new_source_defaults(context.clone(),7);let camera=scene.publish_camera(frame.clock(),9,frame.scene().view,matrix()).unwrap();let engine=SourceTimeContext::new_source_initialized(context.clone());let update=engine.publish_update(frame.clock(),0.125).unwrap();
    let rejected=owner.begin_step(b.first.transform().clone(),camera.clone(),bounds(),actions()).is_err();owner_record(serde_json::json!({"case":"begin_step foreign phase BEFORE receiving state publication","rejected":rejected}));assert!(rejected);
    // SAME original camera/clock can still perform first real admission. A bad
    // begin_step publishing last/current or flags would make this fail stale.
    let mut runtime=update.new_occupied_instance(owner.clone(),frame.clone(),camera,bounds(),actions(),0,SourceScope::TimeFixed,Some(Arc::from([0])),TickTimes{scene_time:30.,effect_age:0.},FpPolicy::current_thread().unwrap()).unwrap();
    let phase=runtime.context().unwrap().phase().unwrap().clone();let forwarded=phase.forward_common(&runtime,SourceScope::TimeFixed,0,1).unwrap();runtime.install_phase(forwarded.clone()).unwrap();runtime.tick_frame(0.1).unwrap();assert_eq!(runtime.frame,1);assert!((runtime.pools[0].particles[0].regs[1][0].f(0)-10.).abs()<1e-5);
    let weak_owner=Arc::downgrade(&owner);let weak_context=Arc::downgrade(&context);let weak_engine=Arc::downgrade(&engine);drop(runtime);drop(owner);assert!(weak_owner.upgrade().is_none());
    assert!(SourceTransformContext::from_phase(frame,phase.clone(),Some(Arc::from([0])),TickTimes{scene_time:30.,effect_age:0.},FpPolicy::current_thread().unwrap()).is_err());
    drop(phase);drop(scene);drop(context);drop(engine);drop(update);assert!(weak_context.upgrade().is_some());drop(forwarded);assert!(weak_context.upgrade().is_none());assert!(weak_engine.upgrade().is_none());
}
#[test]
fn owner_actual_event_initializer_propagation_and_final_release() {
    let mut a=setup(true);let weak_owner=Arc::downgrade(&a.owner);let weak_context=Arc::downgrade(a.owner.context());let batch=batch(&a,false);
    a.instance.tick_frame_with_source_batch(batch).unwrap();assert_eq!(a.instance.frame,1);
    assert!((a.instance.pools[1].particles[0].regs[1][0].f(0)-8.).abs()<2e-5);assert!((a.instance.pools[1].particles[1].regs[1][0].f(0)-4.).abs()<2e-5);
    let payload=a.instance.source_payload(1,1).unwrap().clone();assert_eq!(payload.source_time.as_ref().unwrap().value(),0.04);let child=a.instance.context().unwrap().clone();let forwarded=child.phase().unwrap().forward_common(&a.instance,SourceScope::Init,1,1).unwrap();
    drop(a);assert!(weak_owner.upgrade().is_none());assert!(weak_context.upgrade().is_some());assert!(child.point107(107,[20.,0.,0.]).is_err());drop(child);drop(forwarded);assert!(weak_context.upgrade().is_some());drop(payload);assert!(weak_context.upgrade().is_none());
}
#[test]
fn owner_retired_prebuilt_batch_refuses_before_partial_advance() {
    let mut a=setup(false);let b=batch(&a,false);let phase=a.first.transform().phase().unwrap().clone();let before=a.instance.source_provider().unwrap().clone();
    let time_before=*a.engine.state.lock().unwrap();let ext_before:Vec<_>=a.instance.pools[0].ext.iter().map(|v|v.l).collect();a.owner.retire();
    let result=a.instance.tick_frame_with_source_batch(b);assert!(result.is_err());assert_eq!(a.instance.frame,0);assert_eq!(a.instance.context().unwrap().inputs().times.effect_age,0.);assert!(Arc::ptr_eq(&before,a.instance.source_provider().unwrap()));assert_eq!(*a.engine.state.lock().unwrap(),time_before);assert_eq!(a.instance.pools[0].ext.iter().map(|v|v.l).collect::<Vec<_>>(),ext_before);assert_eq!(a.instance.pools[0].particles[0].regs[1][0].f(0),0.);assert!(a.owner.context().live_lights(&a.owner).unwrap().is_empty());assert!(a.instance.install_phase(phase).err().unwrap().0.contains("poisoned"));assert!(a.instance.tick_frame(0.1).err().unwrap().0.contains("poisoned"));
}

// New cohort controls use the actual public source factories and VM above;
// they do not replay the prior single-instance time/provider control groups.
fn cohort_second(first: &TestOwner) -> EffectInstance {
    let mut cfg = first.parent.config().clone();
    cfg.effect_id += 1;
    let parent = ActualAppInstanceConfig::new(first.parent.program().clone(), cfg,
        AppIdentity { application: 1158, instance: 2, generation: 3 }, first.parent.source(), Some(42)).unwrap();
    let owner = SourceOwner::admit(first.owner.context().clone(), parent.clone(), 8).unwrap();
    let f = frame(parent, 0);
    let update = first.first.transform().phase().unwrap().update();
    update.new_occupied_instance(owner, f, first.first.camera().clone(), bounds(), actions(), 0,
        SourceScope::TimeFixed, Some(Arc::from([0])), TickTimes { scene_time: 30., effect_age: 0. },
        FpPolicy::current_thread().unwrap()).unwrap()
}
fn cohort_host(start: u64) -> ClockFrame {
    ClockFrame { sequence: 100 + start / 2, previous_seconds: f64::from(0.1f32) * start as f64,
        current_seconds: f64::from(0.1f32) * (start + 2) as f64, delta_seconds: 0.2 }
}
fn cohort_samples(instances: &mut [&mut EffectInstance], engine: &Arc<SourceTimeContext>,
    scene: &Arc<SourceCullScene>, n: u64, bad_second: bool) -> Vec<SourceUpdateSample> {
    let frames = instances.iter().map(|i| if n == 0 { i.context().unwrap().frame().clone() }
        else { frame(i.context().unwrap().frame().parent().clone(), n) }).collect::<Vec<_>>();
    let (update, camera) = if n == 0 {
        let first = instances[0].source_provider().unwrap();
        (first.transform().phase().unwrap().update().clone(), first.camera().clone())
    } else {
        (engine.publish_update(frames[0].clock(), 0.08).unwrap(),
         scene.publish_camera(frames[0].clock(), 9, frames[0].scene().view, matrix()).unwrap())
    };
    instances.iter().enumerate().map(|(i, instance)| {
        let phase = update.occupied_preliminary(instance, frames[i].clone(), 0,
            if bad_second && i == 1 { SourceScope::Init } else { SourceScope::TimeFixed }, 0, 1).unwrap();
        SourceUpdateSample { transform: phase_context(frames[i].clone(), phase, n), update: update.clone(),
            provider: if n == 0 { SourceStepPublication::Existing(instance.source_provider().unwrap().clone()) }
                else { SourceStepPublication::AdvancePublished { camera: camera.clone(), bounds: bounds(), actions: actions() } } }
    }).collect()
}

#[test]
fn cohort_lockstep_shared_camera_committed_borrow_continuity() {
    use crate::pvm::runtime::cohort::tick_source_cohort;
    let mut first = setup(false);
    let mut second = cohort_second(&first);
    assert!(first.instance.committed_source_snapshot().is_err());
    let mut calls = Vec::new();
    for start in [0, 2] {
        tick_source_cohort(&mut [&mut first.instance, &mut second], cohort_host(start), |k, step, instances| {
            assert_eq!(step.to_bits(), 0.1f32.to_bits());
            assert!(instances.iter().all(|i| i.committed_source_snapshot().is_err()));
            assert!(instances[0].tick_frame(step).unwrap_err().0.contains("pending"));
            if k > 0 { // BOTH completed the preceding step before camera k exists.
                for i in instances.iter() {
                    assert_eq!(i.context().unwrap().frame().clock().sequence, 10 + start);
                    assert!((i.pools[0].particles[0].regs[1][0].f(0) - (10. - 4. * start as f32)).abs() < 1e-5);
                }
            }
            calls.push(start + k as u64);
            Ok(cohort_samples(instances, &first.engine, &first.scene, start + k as u64, false))
        }).unwrap();
        for i in [&first.instance, &second] {
            let s = i.committed_source_snapshot().unwrap();
            assert!(i.committed_source_snapshot_for(s.source_step()).is_ok());
            assert!(i.committed_source_snapshot_for(&first.first).is_err());
            assert!(Arc::ptr_eq(s.program(), &i.program));
            assert!(std::ptr::eq(s.pools().as_ptr(), i.pools.as_ptr()));
            assert!(Arc::ptr_eq(s.transform(), i.context().unwrap()));
            assert_eq!(s.transform().phase().unwrap().update().interval(), 0.08);
            assert_eq!(s.config().effect_id, i.cfg.effect_id);
            assert_eq!(i.frame, 1 + start / 2);
        }
        assert!(Arc::ptr_eq(first.instance.committed_source_snapshot().unwrap().source_step().camera(),
            second.committed_source_snapshot().unwrap().source_step().camera()));
    }
    assert_eq!(calls, [0, 1, 2, 3]);
    second.cfg.effect_id += 100;
    assert!(second.committed_source_snapshot().is_err());
    println!("COHORT two actual owners, SAME camera/update k, N2 twice, sourceD .08 != step .1, committed borrowed pools; pending/config substitution refused");
}

#[test]
fn cohort_partial_execution_poison_no_host_commit_or_retry() {
    use crate::pvm::runtime::cohort::tick_source_cohort;
    let mut first = setup(false);
    let mut second = cohort_second(&first);
    let err = tick_source_cohort(&mut [&mut first.instance, &mut second], cohort_host(0), |k, _, instances|
        Ok(cohort_samples(instances, &first.engine, &first.scene, k as u64, k == 1))).unwrap_err();
    assert!(err.0.contains("scope"), "{}", err.0);
    assert!((first.instance.pools[0].particles[0].regs[1][0].f(0) - 6.).abs() < 1e-5);
    assert!((second.pools[0].particles[0].regs[1][0].f(0) - 10.).abs() < 1e-5);
    for i in [&mut first.instance, &mut second] {
        assert_eq!(i.frame, 0);
        assert!(i.committed_source_snapshot().is_err());
        assert!(i.tick_frame(0.1).unwrap_err().0.contains("poisoned"));
    }
    assert!(tick_source_cohort(&mut [&mut first.instance, &mut second], cohort_host(0), |_,_,_| panic!("no retry publisher")).is_err());
    println!("COHORT actual second-owner step1 failure preserves first-owner write6/second10, no host commits, entire reserved cohort poisoned");
}

#[test]
fn cohort_split_camera_refuses_before_vm_and_unwind_poison() {
    use crate::pvm::runtime::cohort::tick_source_cohort;
    let mut first = setup(false);
    let mut second = cohort_second(&first);
    let other_scene = SourceCullScene::new_source_defaults(first.owner.context().clone(), 7);
    let f = first.first.transform().frame();
    let other_camera = other_scene.publish_camera(f.clock(), 9, f.scene().view, matrix()).unwrap();
    let err = tick_source_cohort(&mut [&mut first.instance, &mut second], cohort_host(0), |k,_,instances| {
        let mut samples = cohort_samples(instances, &first.engine, &first.scene, k as u64, false);
        samples[1].provider = SourceStepPublication::AdvancePublished { camera: other_camera.clone(), bounds: bounds(), actions: actions() };
        Ok(samples)
    }).unwrap_err();
    assert!(err.0.contains("split"));
    for i in [&mut first.instance, &mut second] {
        assert_eq!(i.pools[0].particles[0].rng.0, 0); // actual init never reached
        assert_eq!(i.frame, 0);
        assert!(i.tick_frame(0.1).unwrap_err().0.contains("poisoned"));
    }
    let mut fresh = setup(false);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(||
        tick_source_cohort(&mut [&mut fresh.instance], cohort_host(0), |_,_,_| panic!("controlled actual publisher unwind"))));
    assert!(result.is_err());
    assert!(fresh.instance.tick_frame(0.1).unwrap_err().0.contains("poisoned"));
    assert!(fresh.instance.committed_source_snapshot().is_err());
    println!("COHORT split actual camera allocation refused before VM init; publisher unwind poisons pending owner");
}

fn cohort_planned_setup() -> TestOwner {
    let p = program(false, false);
    let mut second = p.layers[0].clone();
    second.id = 1;
    second.source_uid = "controlled-plan-second".into();
    second.time_fixed.constants[..4].copy_from_slice(&40f32.to_le_bytes());
    let mut p = Arc::try_unwrap(p).ok().unwrap();
    p.layers.push(second);
    let mut cfg = InstanceConfig::default();
    cfg.seed = SeedPolicy::Native { root_word: 1175 };
    cfg.effect_id = 1175;
    cfg.owner_q = Some([0., 0., 0., 1.]);
    cfg.owner_velocity = [2., 0., 0.];
    let parent = ActualAppInstanceConfig::new(Arc::new(p), cfg,
        AppIdentity { application: 1158, instance: 1, generation: 3 },
        SourceEpoch { installation: 4, resource: 5 }, Some(42)).unwrap();
    let context = SourceContext::new_source_defaults(1158, parent.source(), 6);
    let owner = SourceOwner::admit(context.clone(), parent.clone(), 7).unwrap();
    let scene = SourceCullScene::new_source_defaults(context.clone(), 7);
    let engine = SourceTimeContext::new_source_initialized(context);
    let f = frame(parent.clone(), 0);
    let camera = scene.publish_camera(f.clock(), 9, f.scene().view, matrix()).unwrap();
    let update = engine.publish_update(f.clock(), 0.08).unwrap();
    let instance = update.new_occupied_instance(owner.clone(), f, camera, bounds(), actions(), 0,
        SourceScope::TimeFixed, Some(Arc::from([0])), TickTimes { scene_time: 30., effect_age: 0. },
        FpPolicy::current_thread().unwrap()).unwrap();
    let first = instance.source_provider().unwrap().clone();
    TestOwner { parent, owner, scene, engine, instance, first }
}

#[test]
fn cohort_scope_plan_selects_each_bound_layer_and_returns_next_step() {
    use crate::pvm::runtime::{cohort::tick_source_cohort, scopes::SourceScopePlan};
    let mut t = cohort_planned_setup();
    let mut foreign = cohort_second(&t);
    let mut sequences = Vec::new();
    tick_source_cohort(&mut [&mut t.instance], cohort_host(0), |k,_,instances| {
        if k == 1 {
            assert_eq!(instances[0].context().unwrap().phase().unwrap().first_lane().0, 1);
        }
        let samples = cohort_samples(instances, &t.engine, &t.scene, k as u64, false);
        let sample = &samples[0];
        let phase0 = sample.transform.phase().unwrap().clone();
        let phase1 = sample.update.occupied_preliminary(instances[0], sample.transform.frame().clone(), 1,
            SourceScope::TimeFixed, 0, 1).unwrap();
        assert!(SourceScopePlan::new(instances[0], sample.transform.frame().clone(), sample.update.clone(),
            vec![phase0.clone(), phase0.clone()]).is_err());
        let plan = SourceScopePlan::new(instances[0], sample.transform.frame().clone(), sample.update.clone(),
            vec![phase0, phase1]).unwrap();
        assert!(foreign.set_source_scope_plan(plan.clone()).unwrap_err().0.contains("foreign"));
        instances[0].set_source_scope_plan(plan).unwrap();
        sequences.push(k);
        Ok(samples)
    }).unwrap();
    assert_eq!(sequences, [0, 1]);
    let snapshot = t.instance.committed_source_snapshot().unwrap();
    assert!((snapshot.pools()[0].particles[0].regs[1][0].f(0) - 6.).abs() < 1e-5);
    assert!((snapshot.pools()[1].particles[0].regs[1][0].f(0) - 26.).abs() < 1e-5);
    assert_eq!(snapshot.transform().phase().unwrap().first_lane().0, 1);
    assert!(Arc::ptr_eq(snapshot.source_step().transform(), snapshot.transform()));
    println!("COHORT actual run_scope selection L0/L1 then L0/L1, distinct original controlled inputs20/40, outputs6/26; duplicate descriptor refused");
}

#[test]
fn cohort_scope_plan_missing_refuses_in_actual_vm_and_direct_commit() {
    use crate::pvm::runtime::scopes::SourceScopePlan;
    let mut t = cohort_planned_setup();
    let phase = t.first.transform().phase().unwrap().clone();
    let plan = SourceScopePlan::new(&t.instance, phase.frame().clone(), phase.update().clone(), vec![phase]).unwrap();
    t.instance.set_source_scope_plan(plan).unwrap();
    let err = t.instance.tick_frame(0.1).unwrap_err();
    assert!(err.0.contains("layer 1 scope TimeFixed lane 0 missing"), "{}", err.0);
    assert!((t.instance.pools[0].particles[0].regs[1][0].f(0) - 10.).abs() < 1e-5);
    assert_eq!(t.instance.frame, 0);
    assert!(t.instance.committed_source_snapshot().is_err());
    assert!(t.instance.tick_frame(0.1).unwrap_err().0.contains("poisoned"));
    let mut good = cohort_planned_setup();
    let phase = good.first.transform().phase().unwrap().clone();
    let other = phase.update().occupied_preliminary(&good.instance, phase.frame().clone(), 1, SourceScope::TimeFixed, 0, 1).unwrap();
    let plan = SourceScopePlan::new(&good.instance, phase.frame().clone(), phase.update().clone(), vec![phase, other]).unwrap();
    good.instance.set_source_scope_plan(plan.clone()).unwrap();
    good.instance.tick_frame(0.1).unwrap();
    assert_eq!(good.instance.committed_source_snapshot().unwrap().transform().phase().unwrap().first_lane().0, 1);
    let weak_owner = Arc::downgrade(&good.owner);
    let weak_context = Arc::downgrade(good.owner.context());
    drop(good);
    assert!(weak_owner.upgrade().is_none()); // escaped plan has no strong owner cycle
    assert!(weak_context.upgrade().is_some()); // actual update/backing retained
    drop(plan);
    assert!(weak_context.upgrade().is_none());
    println!("COHORT missing actual layer scope poisons after preserved L0 mutation; valid direct tick commits actual last selected transform/provider");
}
