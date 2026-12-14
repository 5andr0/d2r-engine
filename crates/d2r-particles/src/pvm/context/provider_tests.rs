use super::*;
use crate::pvm::{
    bind::{EffectProgram, FunctionBinding, LayerProgram, Program},
    funcs,
    runtime::EffectInstance,
    vm::{Ins, REG_VOID},
};

fn program() -> Arc<EffectProgram> {
    let symbols = [
        "effect.isRunning_pCtxI",
        "effect.isRenderingEnabled_pCtxI",
        "effect.isTeleporting_pCtxI",
    ];
    let call = |slot, args: &[u32], ret| Ins {
        sampler_index: None,
        op: 0x53,
        argc: 5,
        o: [0, u32::MAX, slot, args.len() as u32, ret],
        extra: args.iter().flat_map(|r| [0, *r]).collect(),
    };
    let functions: Vec<_> = symbols
        .iter()
        .map(|s| FunctionBinding {
            symbol: (*s).into(),
            kind: funcs::resolve(s),
        })
        .collect();
    let base: Vec<_> = (0..3)
        .map(|i| call(i, &[REG_VOID], 0x08010000 + i))
        .collect();
    let mut init = Program {
        has_code: true,
        instructions: base.clone(),
        functions: functions.clone(),
        ..Program::default()
    };
    init.functions.push(FunctionBinding {
        symbol: "_pksi_vvAllocateLight_SI_pCtxS".into(),
        kind: funcs::resolve("_pksi_vvAllocateLight_SI_pCtxS"),
    });
    init.instructions.push(call(3, &[REG_VOID], 0x09010003));
    let mut evolve = Program {
        has_code: true,
        instructions: base,
        functions,
        constants: vec![0; 32],
        ..Program::default()
    };
    evolve.functions.push(FunctionBinding {
        symbol: "_pksi_vvUpdateLight_SI_int2_bool_pCtxS".into(),
        kind: funcs::resolve("_pksi_vvUpdateLight_SI_int2_bool_pCtxS"),
    });
    evolve
        .instructions
        .push(call(3, &[0x09010003, 0x02000000, REG_VOID], REG_VOID));
    Arc::new(EffectProgram {
        probe_host_functions: Vec::new(),
        layers: vec![LayerProgram {
            id: 0,
            source_uid: "controlled-provider".into(),
            init,
            time_fixed: evolve,
            registers_per_bank: [0, 8, 0, 0],
            ..LayerProgram::default()
        }],
        routes: Vec::new(),
        child_rsm: Some(1155),
        max_tick_delta: Ok(Some(0.2)),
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
fn test_parent(id: i32, owned: bool) -> Arc<ActualAppInstanceConfig> {
    let mut cfg = InstanceConfig::default();
    cfg.seed = SeedPolicy::Native { root_word: 0x1155 };
    cfg.slot_rule = SlotRule::Native;
    cfg.effect_id = id;
    cfg.owner_q = if owned { Some([0., 0., 0., 1.]) } else { None };
    cfg.owner_velocity = [2., 3., 4.];
    cfg.camera_position = [3., 2., -8.];
    ActualAppInstanceConfig::new(
        program(),
        cfg,
        AppIdentity {
            application: 1155,
            instance: id as u64,
            generation: 3,
        },
        SourceEpoch {
            installation: 4,
            resource: 5,
        },
        owned.then_some(id as u64 + 100),
    )
    .unwrap()
}
fn test_transform(
    parent: Arc<ActualAppInstanceConfig>,
    step: u64,
    previous: [f32; 3],
    current: [f32; 3],
) -> Arc<SourceTransformContext> {
    let dt = 1.0f32 / 60.;
    let clock = ClockFrame {
        sequence: 10 + step,
        previous_seconds: step as f64 * dt as f64,
        current_seconds: (step + 1) as f64 * dt as f64,
        delta_seconds: dt,
    };
    let owner = parent.owner().map(|id| OwnerFrame {
        owner: id,
        previous: PoseSample {
            sequence: 9 + step,
            seconds: clock.previous_seconds,
            pose: Pose {
                t: previous,
                q: [0., 0., 0., 1.],
            },
        },
        current: PoseSample {
            sequence: 10 + step,
            seconds: clock.current_seconds,
            pose: Pose {
                t: current,
                q: [0., 0., 0., 1.],
            },
        },
        velocity: [2., 3., 4.],
    });
    let scene = SceneFrame {
        app: parent.app(),
        source: parent.source(),
        scene_generation: 7,
        view_generation: 9,
        scene_l2w: [
            [1., 0., 0., current[0]],
            [0., 1., 0., current[1]],
            [0., 0., 1., current[2]],
        ],
        view: ViewInput {
            view: [
                1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., -3., -2., 8., 1.,
            ],
        },
    };
    let frame = FrameContext::new(parent, clock, owner, scene).unwrap();
    SourceTransformContext::new(
        frame,
        SourceInputs {
            interval_seconds: dt,
            time_b8: ScalarTimeView::new(Arc::from([0.025]), 0, 1, 0).unwrap(),
            time_c8: ScalarTimeView::new(Arc::from([step as f32 * dt]), 0, 1, 0).unwrap(),
            owner_handles: Some(Arc::from([0])),
            times: TickTimes {
                scene_time: 20. + step as f32 * dt,
                effect_age: step as f32 * dt,
            },
            fp: FpPolicy::current_thread().unwrap(),
        },
    )
    .unwrap()
}
fn identity() -> [[f32; 4]; 4] {
    [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ]
}
fn actions() -> SourceActions {
    SourceActions {
        running: None,
        rendering: RenderingPolicy::Keep,
        update: TransformUpdate::Unchanged,
        discontinuity: Discontinuity::None,
    }
}
fn bounds() -> SourceBounds {
    SourceBounds::Present {
        min: [-0.5; 3],
        max: [0.5; 3],
    }
}
fn test_camera(
    scene: &Arc<SourceCullScene>,
    t: &Arc<SourceTransformContext>,
) -> Arc<SourceCameraFrame> {
    let s = t.frame().scene();
    scene
        .publish_camera(t.frame().clock(), s.view_generation, s.view, identity())
        .unwrap()
}
fn values(i: &EffectInstance) -> [i32; 3] {
    std::array::from_fn(|n| i.pools[0].particles[0].regs[1][n].i(0))
}

#[test]
fn provider_actual_runtime_persistent_lifecycle_and_source_teleport() {
    let parent = test_parent(1, true);
    let context = SourceContext::new_source_defaults(1155, parent.source(), 11);
    let owner = SourceOwner::admit(context.clone(), parent.clone(), 12).unwrap();
    let scene = SourceCullScene::new_source_defaults(context.clone(), 7);
    let mut pos = [10., 20., 30.];
    let mut instance = None;
    for n in 0..6 {
        let previous = pos;
        if n == 4 || n == 5 {
            pos[0] += 1.;
        }
        let transform = test_transform(parent.clone(), n, previous, pos);
        let camera = test_camera(&scene, &transform);
        let mut a = actions();
        if n == 1 {
            a.running = Some(false);
            a.rendering = RenderingPolicy::App(false);
        }
        if n == 2 {
            a.running = Some(true);
            a.update = TransformUpdate::Dirty;
            a.discontinuity = Discontinuity::Force;
        }
        if n == 4 {
            a.update = TransformUpdate::Dirty;
            a.discontinuity = Discontinuity::Suppress;
        }
        if n == 5 {
            a.update = TransformUpdate::Dirty;
            a.rendering = RenderingPolicy::App(true);
        }
        let step = owner
            .begin_step(transform, camera, bounds(), a)
            .unwrap();
        let flags = step.flags;
        if let Some(i) = &mut instance {
            let i: &mut EffectInstance = i;
            i.set_source_provider(step).unwrap();
        } else {
            instance = Some(EffectInstance::new_with_source_provider(step).unwrap());
        }
        let i = instance.as_mut().unwrap();
        i.tick_frame(1. / 60.).unwrap();
        let expected = match n {
            0 | 5 => [-1, -1, 0],
            1 => [0, 0, 0],
            2 | 3 => [-1, 0, -1],
            4 => [-1, 0, 0],
            _ => unreachable!(),
        };
        assert_eq!(values(i), expected);
        assert_eq!(flags & 0x18, 0);
        // Light host predicate is independent of running/render-enabled state.
        assert_eq!(
            context.live_lights(&owner).unwrap()[0].enabled(),
            Some(true)
        );
        println!(
            "PROVIDER step={n} cache={flags:02x} flags={expected:?} frame={}",
            i.frame
        );
    }
    let p = test_parent(2, true);
    let o = SourceOwner::admit(context, p.clone(), 13).unwrap();
    let t = test_transform(p, 6, [f32::MAX, 0., 0.], [-f32::MAX, 0., 0.]);
    let c = test_camera(&scene, &t);
    let mut a = actions();
    a.update = TransformUpdate::Dirty;
    let step = o.begin_step(t, c, bounds(), a).unwrap();
    assert!(step.lifecycle("effect.isTeleporting_pCtxI").unwrap());
    let mut i = EffectInstance::new_with_source_provider(step).unwrap();
    i.tick_frame(1. / 60.).unwrap();
    assert_eq!(values(&i), [-1, -1, -1]);
}

#[test]
fn provider_source_clip_planes_bounds_and_actual_camera_refusals() {
    let m = identity();
    assert!(clip_source(m, [-0.5; 3], [0.5; 3]).unwrap());
    // Source symmetric Z clipping accepts negative Z that generic D3D rejects.
    assert!(clip_source(m, [-0.2, -0.2, -0.9], [0.2, 0.2, -0.8]).unwrap());
    for axis in 0..3 {
        for sign in [-1., 1.] {
            let mut lo = [-0.1; 3];
            let mut hi = [0.1; 3];
            lo[axis] = sign * 2.;
            hi[axis] = sign * 2.1;
            if lo[axis] > hi[axis] {
                std::mem::swap(&mut lo[axis], &mut hi[axis]);
            }
            assert!(!clip_source(m, lo, hi).unwrap());
        }
    }
    let mut negative_w = m;
    negative_w[3][3] = -1.;
    assert!(!clip_source(negative_w, [-0.5; 3], [0.5; 3]).unwrap());
    // Degenerate signed-zero boundary exercises sign bits, not <= epsilon.
    let mut zero_w = m;
    zero_w[3][3] = 0.;
    assert!(!clip_source(zero_w, [0.; 3], [0.; 3]).unwrap());
    assert!(clip_source(m, [-f32::MAX; 3], [f32::MAX; 3]).is_err());
    let p = test_parent(4, true);
    let context = SourceContext::new_source_defaults(1155, p.source(), 10);
    let owner = SourceOwner::admit(context.clone(), p.clone(), 1).unwrap();
    let scene = SourceCullScene::new_source_defaults(context, 7);
    let t = test_transform(p.clone(), 0, [1.; 3], [1.; 3]);
    assert!(
        scene
            .publish_camera(t.frame().clock(), 9, t.frame().scene().view, [[0.; 4]; 4])
            .is_err()
    );
    let camera = test_camera(&scene, &t);
    let mut a = actions();
    a.rendering = RenderingPolicy::NativeSetter(false);
    assert!(
        owner
            .begin_step(t.clone(), camera.clone(), bounds(), a)
            .is_err()
    );
    assert!(
        owner
            .begin_step(
                t.clone(),
                camera.clone(),
                SourceBounds::PresentUnformed,
                actions()
            )
            .is_err()
    );
    assert!(
        owner
            .begin_step(
                t.clone(),
                camera.clone(),
                SourceBounds::MissingOwner,
                actions()
            )
            .is_err()
    );
    let step = owner
        .begin_step(
            t.clone(),
            camera,
            SourceBounds::Present {
                min: [1.; 3],
                max: [-1.; 3],
            },
            actions(),
        )
        .unwrap();
    assert_eq!(step.light_host_flag().unwrap(), 0);
    let t2 = test_transform(p, 1, [1.; 3], [1.; 3]);
    let next = test_camera(&scene, &t2);
    assert!(step.light_host_flag().is_err());
    drop(next);
    assert!(
        scene
            .publish_camera(t.frame().clock(), 9, t.frame().scene().view, m)
            .is_err()
    );
    let p = test_parent(5, false);
    let context = SourceContext::new_source_defaults(1155, p.source(), 10);
    let owner = SourceOwner::admit(context.clone(), p.clone(), 1).unwrap();
    let scene = SourceCullScene::new_source_defaults(context, 7);
    let t = test_transform(p, 0, [0.; 3], [0.; 3]);
    let c = test_camera(&scene, &t);
    let step = owner
        .begin_step(t, c, SourceBounds::MissingOwner, actions())
        .unwrap();
    assert_eq!(step.light_host_flag().unwrap(), 0);
}

#[test]
fn provider_shared_manager_generation_handles_and_final_retirement() {
    let p = test_parent(10, true);
    let q = test_parent(11, true);
    let context = SourceContext::new_source_defaults(1155, p.source(), 40);
    let scene = SourceCullScene::new_source_defaults(context.clone(), 7);
    let a = SourceOwner::admit(context.clone(), p.clone(), 1).unwrap();
    let b = SourceOwner::admit(context.clone(), q.clone(), 2).unwrap();
    assert!(SourceOwner::admit(context.clone(), p.clone(), 3).is_err());
    let t = test_transform(p, 0, [1.; 3], [1.; 3]);
    let camera = test_camera(&scene, &t);
    let sa = a
        .begin_step(t, camera.clone(), bounds(), actions())
        .unwrap();
    let tb = test_transform(q, 0, [1.; 3], [1.; 3]);
    let sb = b
        .begin_step(tb, camera, bounds(), actions())
        .unwrap();
    let mut ia = EffectInstance::new_with_source_provider(sa.clone()).unwrap();
    let mut ib = EffectInstance::new_with_source_provider(sb.clone()).unwrap();
    ia.tick_frame(1. / 60.).unwrap();
    ib.tick_frame(1. / 60.).unwrap();
    let la = context.live_lights(&a).unwrap().remove(0);
    let lb = context.live_lights(&b).unwrap().remove(0);
    assert_eq!(la.ids(), (0, 0));
    assert_eq!(lb.ids(), (1, 1));
    assert_eq!(sb.kill_light(la.uid, la.slot), 1);
    sb.update_light(la.uid, la.slot, true).unwrap();
    assert_eq!(la.enabled(), Some(true));
    // Shared capacity, not1024new slots independently for each instance.
    for _ in 2..1024 {
        assert!(sa.allocate_light().unwrap().0 >= 0);
    }
    let evicted=sb.allocate_light().unwrap();assert_eq!(evicted,(1024,0));assert_eq!(la.enabled(),None);
    let weak = Arc::downgrade(&a);
    drop(ia);
    drop(sa);
    drop(a);
    assert!(weak.upgrade().is_some());
    let retained = la.owner().clone();
    drop(la);
    assert!(weak.upgrade().is_some());
    retained.retire();
    assert!(context.live_lights(&retained).unwrap().is_empty());
    drop(retained);
    assert!(weak.upgrade().is_none());
    assert_eq!(lb.enabled(), Some(true));
    let h = sb.allocate_light().unwrap();
    assert!(h.0 >= 1025 && h.1 == 2);
    sb.update_light(h.0, h.1, true).unwrap();
    assert_eq!(sb.kill_light(h.0, h.1), 1);
    drop(ib);
    drop(sb);
    b.retire();
    assert_eq!(lb.enabled(), None);
}

#[test]
fn provider_actual_partial_failure_poison_and_foreign_owner_refusal() {
    let mut p = test_parent(20, true);
    let mut program = (**p.program()).clone();
    program.layers[0].time_fixed.functions[0].symbol = "foreignClass:effect.isRunning_pCtxI".into();
    p = ActualAppInstanceConfig::new(
        Arc::new(program),
        p.config().clone(),
        p.app(),
        p.source(),
        p.owner(),
    )
    .unwrap();
    let c = SourceContext::new_source_defaults(1155, p.source(), 1);
    let o = SourceOwner::admit(c.clone(), p.clone(), 1).unwrap();
    let scene = SourceCullScene::new_source_defaults(c.clone(), 7);
    let t = test_transform(p, 0, [1.; 3], [1.; 3]);
    let cam = test_camera(&scene, &t);
    let step = o.begin_step(t, cam, bounds(), actions()).unwrap();
    let mut i = EffectInstance::new_with_source_provider(step.clone()).unwrap();
    assert!(EffectInstance::new_with_source_provider(step.clone()).is_err());
    let err = i.tick_frame(1. / 60.).err().unwrap();
    assert!(err.0.contains("uncharacterized"));
    assert_eq!(i.frame, 0);
    assert_eq!(c.live_lights(&o).unwrap().len(), 1);
    assert!(i.tick_frame(1. / 60.).err().unwrap().0.contains("poisoned"));
    assert!(i.set_source_provider(step).is_err());
    let foreign = SourceContext::new_source_defaults(1155, o.parent.source(), 2);
    assert!(foreign.live_lights(&o).is_err());
}

#[test]
fn provider_actual_culling_callback_changes_shared_light_enable() {
    let p=test_parent(30,true);let context=SourceContext::new_source_defaults(1155,p.source(),3);
    let bad=SourceContext::new_source_defaults(999,p.source(),3);assert!(SourceOwner::admit(bad,p.clone(),1).is_err());
    let owner=SourceOwner::admit(context.clone(),p.clone(),1).unwrap();let scene=SourceCullScene::new_source_defaults(context.clone(),7);
    let t=test_transform(p.clone(),0,[10.;3],[10.;3]);let camera=test_camera(&scene,&t);
    let foreign_scene=SourceCullScene::new_source_defaults(context.clone(),8);let foreign_camera=test_camera(&foreign_scene,&t);
    assert!(owner.begin_step(t.clone(),foreign_camera,bounds(),actions()).is_err());
    let outside=SourceBounds::Present{min:[2.,-0.1,-0.1],max:[2.1,0.1,0.1]};
    let step=owner.begin_step(t,camera,outside,actions()).unwrap();assert_eq!(step.light_host_flag().unwrap(),1);
    let mut instance=EffectInstance::new_with_source_provider(step.clone()).unwrap();instance.tick_frame(1./60.).unwrap();
    let light=context.live_lights(&owner).unwrap().remove(0);assert_eq!(light.enabled(),Some(false));
    let t=test_transform(p,1,[10.;3],[10.;3]);let camera=test_camera(&scene,&t);let next=owner.begin_step(t,camera,bounds(),actions()).unwrap();assert_eq!(next.light_host_flag().unwrap(),0);
    assert!(step.light_host_flag().is_err());instance.set_source_provider(next).unwrap();instance.tick_frame(1./60.).unwrap();assert_eq!(light.enabled(),Some(true));
    println!("PROVIDER actual LightUpdate hostFlag1->0 changed enabled false->true for shared handle {:?}",light.ids());
}

#[test]
fn provider_force_over_suppress_and_ignored_lifecycle_result() {
    let mut p=test_parent(40,true);let mut program=(**p.program()).clone();program.layers[0].init.instructions[0].o[4]=REG_VOID;
    p=ActualAppInstanceConfig::new(Arc::new(program),p.config().clone(),p.app(),p.source(),p.owner()).unwrap();
    let context=SourceContext::new_source_defaults(1155,p.source(),1);let owner=SourceOwner::admit(context.clone(),p.clone(),1).unwrap();let scene=SourceCullScene::new_source_defaults(context,7);
    let t=test_transform(p,0,[1.;3],[1.;3]);let camera=test_camera(&scene,&t);let mut actions=actions();actions.update=TransformUpdate::Dirty;actions.discontinuity=Discontinuity::ForceAndSuppress;
    let step=owner.begin_step(t,camera,bounds(),actions).unwrap();assert_eq!(step.flags,0x85);
    let mut instance=EffectInstance::new_with_source_provider(step).unwrap();instance.tick_frame(1./60.).unwrap();assert_eq!(values(&instance),[-1,-1,-1]);
}
