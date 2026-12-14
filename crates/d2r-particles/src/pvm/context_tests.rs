use super::super::{
    EffectInstance,
    vm::{REG_VOID, decode_reg},
};
use super::*;
use crate::test_inputs::skull_programs;

fn config() -> InstanceConfig {
    InstanceConfig {
        seed: SeedPolicy::Native {
            root_word: 0x1125a53c,
        },
        slot_rule: SlotRule::Native,
        effect_id: 1125,
        owner_q: Some([0., 0.6, 0., 0.8]),
        owner_velocity: [12., -3., 7.],
        object_state: None,
        camera_position: [45., 27., -18.],
        color_variant: None,
        allow_reference_stubs: false,
        ..InstanceConfig::default()
    }
}
fn parent(program: Arc<EffectProgram>) -> Arc<ActualAppInstanceConfig> {
    ActualAppInstanceConfig::new(
        program,
        config(),
        AppIdentity {
            application: 27,
            instance: 1125,
            generation: 8,
        },
        SourceEpoch {
            installation: 4,
            resource: 19,
        },
        Some(333),
    )
    .unwrap()
}
fn inputs(p: &ActualAppInstanceConfig) -> (ClockFrame, OwnerFrame, SceneFrame) {
    let clock = ClockFrame {
        sequence: 71,
        previous_seconds: 7.75,
        current_seconds: 7.875,
        delta_seconds: 0.125,
    };
    let owner = OwnerFrame {
        owner: 333,
        previous: PoseSample {
            sequence: 70,
            seconds: 7.75,
            pose: Pose {
                t: [10., 20., 30.],
                q: [0., 0., 0.6, 0.8],
            },
        },
        current: PoseSample {
            sequence: 71,
            seconds: 7.875,
            pose: Pose {
                t: [14., 26., 38.],
                q: [0., 0.6, 0., 0.8],
            },
        },
        velocity: [12., -3., 7.],
    };
    // Explicit nonidentity scene/view parents; scene is independent of owner Q/T.
    let scene = SceneFrame {
        app: p.app(),
        source: p.source(),
        scene_generation: 9,
        view_generation: 44,
        scene_l2w: [[0., 0., 3., 81.], [0., 5., 0., -17.], [-7., 0., 0., 42.]],
        view: ViewInput {
            view: [
                0., 0., -1., 0., 0., 1., 0., 0., 1., 0., 0., 0., 18., -27., 45., 1.,
            ],
        },
    };
    (clock, owner, scene)
}
#[test]
fn context_actual_program_masks_and_real_unresolved_constructor() {
    let programs = skull_programs();
    assert_eq!(programs.len(), 4);
    let mut calls = 0;
    for (path, p) in programs {
        assert!(p.unresolved_functions.is_empty());
        assert!(p.reference_stubs.is_empty());
        let mut per_program = 0;
        for l in &p.layers {
            for s in l.scopes() {
                for ins in &s.instructions {
                    if ins.op != 0x53 {
                        continue;
                    }
                    let f = &s.functions[ins.o[2] as usize];
                    if !f.symbol.contains("w2l") {
                        continue;
                    }
                    assert_eq!(l.id, if path.contains("skull_unholy/") { 4 } else { 2 });
                    // Original vector, raw int mask, then actual pCtxS carrier.
                    assert_eq!(ins.o[3], 3);
                    assert_ne!(ins.o[4], REG_VOID);
                    let mask_reg = decode_reg(ins.extra[3]);
                    assert_eq!(mask_reg.scope, 0);
                    assert_eq!(mask_reg.bank, 0x1a);
                    let at = mask_reg.local as usize * 32;
                    let raw = u32::from_le_bytes(s.constants[at..at + 4].try_into().unwrap());
                    let m = TransformMask::from_signed(raw as i32)
                        .require_exact(107)
                        .unwrap();
                    assert_eq!([m.filter(), m.enter(), m.leave()], [3, 1, 3]);
                    per_program += 1;
                }
            }
        }
        assert_eq!(per_program, 6);
        calls += per_program;
        let e = EffectInstance::new(p.clone(), config())
            .err()
            .expect("legacy constructor cannot supply actual context parents");
        assert!(e.0.contains("need new_host"));
        assert!(e.0.contains("xform_w2l_f_masked_float3_int_pCtxS"));
        let app = parent(p.clone());
        assert!(Arc::ptr_eq(app.program(), &p));
        println!(
            "CENSUS {path}: {per_program} actual callsites, mask107, zero unresolved/reference stubs, legacy constructor requires actual context"
        );
    }
    assert_eq!(calls, 24);
}

fn scalar_view(value: f32, stride: u32) -> ScalarTimeView {
    ScalarTimeView::new(Arc::from([value]), 0, 1, stride).unwrap()
}
fn source_context(
    p: Arc<ActualAppInstanceConfig>,
    clock: ClockFrame,
    owner: OwnerFrame,
    scene: SceneFrame,
    interval: f32,
    b8: f32,
    stride: u32,
    handles: Option<Arc<[i32]>>,
    times: TickTimes,
) -> Arc<SourceTransformContext> {
    let frame = FrameContext::new(p, clock, Some(owner), scene).unwrap();
    SourceTransformContext::new(
        frame,
        SourceInputs {
            interval_seconds: interval,
            time_b8: scalar_view(b8, stride),
            time_c8: scalar_view(times.effect_age, 0),
            owner_handles: handles,
            times,
            fp: FpPolicy::current_thread().unwrap(),
        },
    )
    .unwrap()
}
fn owned_step(p: Arc<ActualAppInstanceConfig>, step: u64) -> Arc<SourceTransformContext> {
    let dt = 1.0f32 / 60.;
    let (mut clock, mut owner, mut scene) = inputs(&p);
    clock.sequence = 100 + step;
    clock.previous_seconds = step as f64 * dt as f64;
    clock.current_seconds = (step + 1) as f64 * dt as f64;
    clock.delta_seconds = dt;
    let pose = |n: u64| Pose {
        t: [
            10. + n as f32 * 0.125,
            20. + n as f32 * 0.25,
            30. - n as f32 * 0.5,
        ],
        q: if n % 2 == 0 {
            [0., 0., 0., 1.]
        } else {
            [0., 0., 0.6, 0.8]
        },
    };
    owner.previous = PoseSample {
        sequence: 99 + step,
        seconds: clock.previous_seconds,
        pose: pose(step),
    };
    owner.current = PoseSample {
        sequence: 100 + step,
        seconds: clock.current_seconds,
        pose: pose(step + 1),
    };
    scene.view_generation += step;
    scene.scene_generation += step;
    // This effect's actual application emitter is the owner, so the scene
    // matrix and quaternion pair describe the same actor, not two placements.
    let [x, y, z, w] = owner.current.pose.q;
    let t = owner.current.pose.t;
    scene.scene_l2w = [
        [
            1. - 2. * (y * y + z * z),
            2. * (x * y - w * z),
            2. * (x * z + w * y),
            t[0],
        ],
        [
            2. * (x * y + w * z),
            1. - 2. * (x * x + z * z),
            2. * (y * z - w * x),
            t[1],
        ],
        [
            2. * (x * z - w * y),
            2. * (y * z + w * x),
            1. - 2. * (x * x + y * y),
            t[2],
        ],
    ];
    // Owned Rust test application executes complete scalar substep windows.
    // Its real VM input publisher supplies these broadcast endpoints explicitly;
    // neither context constructor nor runtime repairs an ineligible endpoint.
    let vm_window_duration = dt;
    let vm_effect_age = step as f32 * dt;
    source_context(
        p,
        clock,
        owner,
        scene,
        vm_window_duration,
        vm_window_duration,
        0,
        Some(Arc::from([0])),
        TickTimes {
            scene_time: 41. + step as f32 * dt,
            effect_age: vm_effect_age,
        },
    )
}
fn empty_event() -> Arc<super::super::vm::SpawnEvent> {
    Arc::new(super::super::vm::SpawnEvent {
        source_parent_identity: None,
        int_slots: Vec::new(),
        source_time:None,
        event_id: 11,
        parent_self_id: 17,
        parent_rng: 31,
        has_position: false,
        position: [0.; 3],
        position_payload_id: 0,
        has_orientation: false,
        orientation: [0., 0., 0., 1.],
        orientation_payload_id: 0,
        has_int: false,
        int_width: 0,
        int_payload: [0; 4],
        int_payload_id: 0,
        has_bool: false,
        bool_width: 0,
        bool_payload: [0; 4],
        bool_payload_id: 0,
        float_slots: Vec::new(),
        lerped_time: 0.125,
    })
}
#[test]
fn context_source107_scalar_edges_and_nonunit_exact_cases() {
    let p = parent(skull_programs().remove(0).1);
    let (clock, mut owner, scene) = inputs(&p);
    owner.previous.pose = Pose {
        t: [10., 20., 30.],
        q: [0., 0., 0., 1.],
    };
    owner.current.pose = Pose {
        t: [900., -70., 80.],
        q: [0., 0., 1., 0.],
    };
    owner.velocity = [2., 3., 4.];
    let build = |o: OwnerFrame, interval: f32, handles: Option<Arc<[i32]>>| {
        source_context(
            p.clone(),
            clock,
            o,
            scene,
            interval,
            interval,
            0,
            handles,
            TickTimes {
                scene_time: 8.,
                effect_age: 0.5,
            },
        )
    };
    let ctx = build(owner, 0.5, Some(Arc::from([0])));
    assert_eq!(ctx.point107(107, [14., 26., 38.]).unwrap(), [4., 6., 8.]);
    assert_eq!(
        ctx.derivative107(107, [5., 7., 11.], None).unwrap(),
        [-18., -25., -4.]
    );
    for interval in [0., -0., -1., 1e-13, f32::from_bits(0x2b8cbccc)] {
        assert_eq!(
            build(owner, interval, Some(Arc::from([0])))
                .derivative107(107, [5., 7., 11.], None)
                .unwrap(),
            [2., 3., -4.]
        );
    }
    let mut nonunit = owner;
    nonunit.current.pose.q = [0., 0., 2., 0.];
    assert_eq!(
        build(nonunit, 0.5, Some(Arc::from([0])))
            .derivative107(107, [5., 7., 11.], None)
            .unwrap(),
        [-6., -8.5, -4.]
    );
    // Native previous-epoch point, with a previous90-degree rotation around Z.
    let h = 0.5f32.sqrt();
    let mut rotated = owner;
    rotated.previous.pose.q = [0., 0., h, h];
    let got = build(rotated, 0.5, Some(Arc::from([0])))
        .point107(107, [14., 26., 38.])
        .unwrap();
    for (a, b) in got.into_iter().zip([6., -4., 8.]) {
        assert!((a - b).abs() < 2e-5, "{got:?}");
    }
    for handles in [
        None,
        Some(Arc::<[i32]>::from([])),
        Some(Arc::<[i32]>::from([-9, 99])),
    ] {
        let c = build(owner, 0.5, handles);
        assert_eq!(c.point107(107, [5., 7., 11.]).unwrap(), [5., 7., 11.]);
        assert_eq!(c.derivative107(107, [5., 7., 11.], None).unwrap(), [0.; 3]);
    }
    for handle in [-1, 1, i32::MAX] {
        let c = build(owner, 0.5, Some(Arc::from([handle])));
        assert!(c.point107(107, [1.; 3]).is_err());
        assert!(c.derivative107(107, [1.; 3], None).is_err());
    }
    let payload = empty_event();
    assert_eq!(
        ctx.derivative107(107, [5., 7., 11.], Some(&payload))
            .unwrap(),
        [0.; 3]
    );
    let mut position = (*payload).clone();
    position.has_position = true;
    position.position_payload_id = 7;
    let position = Arc::new(position);
    assert_eq!(
        ctx.derivative107(107, [5., 7., 11.], Some(&position))
            .unwrap(),
        [0.; 3]
    );
    assert_eq!(ctx.point107(107, [14., 26., 38.]).unwrap(), [4., 6., 8.]);
    for mask in [0, 67, -1, 107 | 0x80] {
        assert!(ctx.point107(mask, [1.; 3]).is_err());
        assert!(ctx.derivative107(mask, [1.; 3], None).is_err());
    }
    assert!(ctx.point107(107, [f32::NAN, 1., 2.]).is_err());
}
#[test]
fn context_actual_four_programs_refuse_missing_owner_matrices() {
    for (path, program) in skull_programs() {
        assert!(program.unresolved_functions.is_empty() && program.reference_stubs.is_empty());
        let parent = parent(program);
        let first = owned_step(parent.clone(), 0);
        let mut instance = EffectInstance::new_with_context(parent.clone(), first.clone()).unwrap();
        assert!(Arc::ptr_eq(instance.context().unwrap(), &first));
        instance.tick_frame(first.frame().clock().delta_seconds).unwrap();

        let second = owned_step(parent, 1);
        instance.set_context(second.clone()).unwrap();
        let dt = second.frame().clock().delta_seconds;
        let failure = instance.tick_frame(dt).unwrap_err();
        assert!(failure.0.contains("source17 actual full owner matrices absent"), "{path}: {failure:?}");
        assert_eq!(instance.frame, 1);
        assert!(instance.tick_frame(dt).unwrap_err().0.contains("poisoned"));
        assert!(instance.set_context(second).unwrap_err().0.contains("poisoned"));
    }
}
#[test]
fn context_time_epoch_config_and_poison_controls() {
    let p = parent(skull_programs().remove(0).1);
    let good = owned_step(p.clone(), 0);
    let (clock, owner, scene) = inputs(&p);
    for (b8, stride) in [(0.25, 0), (0.125, 4)] {
        let wrong = source_context(
            p.clone(),
            clock,
            owner,
            scene,
            0.125,
            b8,
            stride,
            Some(Arc::from([0])),
            TickTimes {
                scene_time: 8.,
                effect_age: 0.5,
            },
        );
        assert!(
            wrong
                .point107(107, [1.; 3])
                .err()
                .unwrap()
                .0
                .contains("NeedInput")
        );
        let mut inst = EffectInstance::new_with_context(p.clone(), wrong).unwrap();
        assert!(inst.tick_frame(clock.delta_seconds).is_err());
        assert_eq!(inst.frame, 0);
        assert!(
            inst.set_context(good.clone())
                .err()
                .unwrap()
                .0
                .contains("poisoned")
        );
    }
    let mut inst = EffectInstance::new_with_context(p.clone(), good.clone()).unwrap();
    inst.tick_frame(good.frame().clock().delta_seconds).unwrap();
    assert!(
        inst.tick_frame(good.frame().clock().delta_seconds)
            .err()
            .unwrap()
            .0
            .contains("stale")
    );
    assert!(
        inst.tick_frame(good.frame().clock().delta_seconds)
            .err()
            .unwrap()
            .0
            .contains("poisoned")
    );
    let mut mutated = EffectInstance::new_with_context(p.clone(), good.clone()).unwrap();
    mutated.cfg.effect_id += 1;
    assert!(
        mutated
            .tick_frame(good.frame().clock().delta_seconds)
            .err()
            .unwrap()
            .0
            .contains("mutated")
    );
    assert_eq!(mutated.frame, 0);
    let mut wrong_dt = EffectInstance::new_with_context(p.clone(), good.clone()).unwrap();
    assert!(
        wrong_dt
            .tick_frame(0.125)
            .err()
            .unwrap()
            .0
            .contains("dt differs")
    );
    assert!(
        wrong_dt
            .tick_frame(good.frame().clock().delta_seconds)
            .err()
            .unwrap()
            .0
            .contains("poisoned")
    );
    drop(wrong_dt);
    let other = parent(p.program().clone());
    assert!(EffectInstance::new_with_context(other, good.clone()).is_err());
    assert!(ScalarTimeView::new(Arc::from([]), 0, 0, 0).is_err());
    let b8 = good.inputs().time_b8.backing().clone();
    let weak = Arc::downgrade(&b8);
    drop(inst);
    drop(mutated);
    drop(good);
    assert!(weak.upgrade().is_some());
    drop(b8);
    assert!(weak.upgrade().is_none());
}
#[test]
#[ignore = "requires an owner inverse JSON capture (PVM_OWNER_INVERSE_CAPTURE) and installed game files"]
fn context_retained_original_inverse_data_and_branch_extents() {
    let data = crate::test_inputs::capture("PVM_OWNER_INVERSE_CAPTURE");
    assert_eq!(
        data.sha256_hex(),
        "a715a0d41ecaf75a70a452b09aba33d73ef2d8ec72af4203003281dc733c18a3"
    );
    let report: serde_json::Value = serde_json::from_slice(data.bytes()).unwrap();
    let p = parent(skull_programs().remove(0).1);
    let (clock, mut owner, scene) = inputs(&p);
    let mut samples = 0;
    let mut max_error = 0.0f32;
    for case in report["cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| {
            c["configuration"]["name"]
                .as_str()
                .unwrap()
                .contains("translatedTrue")
        })
        .take(4)
    {
        for i in 0..3 {
            owner.previous.pose.t[i] = case["configuration"]["nowT"][i].as_f64().unwrap() as f32;
        }
        for i in 0..4 {
            owner.previous.pose.q[i] = case["configuration"]["nowQ"][i].as_f64().unwrap() as f32;
        }
        let ctx = source_context(
            p.clone(),
            clock,
            owner,
            scene,
            0.125,
            0.125,
            0,
            Some(Arc::from([0])),
            TickTimes {
                scene_time: 8.,
                effect_age: 0.5,
            },
        );
        let got = ctx.point107(107, [0.; 3]).unwrap();
        for i in 0..3 {
            let expected = case["translation"][i].as_f64().unwrap() as f32;
            let error = (got[i] - expected).abs();
            max_error = max_error.max(error);
            assert!(
                error <= 2e-5,
                "historical emulator DATA versus actual hardware RCPSS {got:?} {case}"
            );
        }
        samples += 1;
    }
    assert_eq!(samples, 4);
    println!(
        "RETAINED_DATA samples={samples} max_abs_error={max_error} source_sha={}",
        data.sha256_hex()
    );
    // A source empty/count-mismatched descriptor is distinct from a valid
    // descriptor whose single registry index is invalid.
    let cfg = p.config().clone();
    let absent =
        ActualAppInstanceConfig::new(p.program().clone(), cfg, p.app(), p.source(), None)
            .unwrap();
    let frame = FrameContext::new(absent, clock, None, scene).unwrap();
    let make = |handles| SourceInputs {
        interval_seconds: 0.125,
        time_b8: scalar_view(0.125, 0),
        time_c8: ScalarTimeView::new(Arc::from([9.]), 0, 0, 4).unwrap(),
        owner_handles: handles,
        times: TickTimes {
            scene_time: 8.,
            effect_age: 0.5,
        },
        fp: FpPolicy::current_thread().unwrap(),
    };
    let no_stream = SourceTransformContext::new(frame.clone(), make(None)).unwrap();
    assert_eq!(no_stream.point107(107, [1., 2., 3.]).unwrap(), [1., 2., 3.]);
    let missing = SourceTransformContext::new(frame, make(Some(Arc::from([0])))).unwrap();
    assert!(
        missing
            .point107(107, [1.; 3])
            .err()
            .unwrap()
            .0
            .contains("registry")
    );
    let event = empty_event();
    assert_eq!(
        missing
            .derivative107(107, [f32::NAN; 3], Some(&event))
            .unwrap(),
        [0.; 3]
    );
    let mut orientation = (*event).clone();
    orientation.has_orientation = true;
    orientation.orientation_payload_id = 5;
    assert_eq!(
        missing
            .derivative107(107, [1.; 3], Some(&Arc::new(orientation)))
            .unwrap(),
        [0.; 3]
    );
    let mut fp = make(None);
    fp.fp.control ^= 0x8000;
    assert!(SourceTransformContext::new(no_stream.frame().clone(), fp).is_err());
    assert!(ScalarTimeView::new(Arc::from([1.]), 1, 1, 0).is_err());
    assert!(ScalarTimeView::new(Arc::from([1.]), 0, 1, 2).is_err());
    assert!(ScalarTimeView::new(Arc::from([f32::INFINITY]), 0, 1, 0).is_err());
    // Finite components whose squared norm overflows are outside this finite
    // source domain; no unit normalization or source-value repair.
    owner.previous.pose.q = [f32::MAX; 4];
    owner.current.pose.q = [f32::MAX; 4];
    let bad = source_context(
        p,
        clock,
        owner,
        scene,
        0.125,
        0.125,
        0,
        Some(Arc::from([0])),
        TickTimes {
            scene_time: 8.,
            effect_age: 0.5,
        },
    );
    assert!(bad.point107(107, [1.; 3]).is_err());
    assert!(bad.derivative107(107, [1.; 3], None).is_err());
}
#[test]
fn context_explicit_context_association_and_last_owner_release() {
    let (_, program) = skull_programs().remove(0);
    let program_weak = Arc::downgrade(&program);
    let p = parent(program.clone());
    let weak = Arc::downgrade(&p);
    let (clock, owner, scene) = inputs(&p);
    let f = FrameContext::new(p.clone(), clock, Some(owner), scene).unwrap();
    assert_eq!(f.clock(), clock);
    assert_eq!(f.owner(), Some(owner));
    assert_eq!(f.scene(), scene);
    f.require_parent(&p).unwrap();
    assert_ne!(owner.current.pose, owner.previous.pose);
    assert_ne!(scene.scene_l2w[0][3], owner.current.pose.t[0]);
    let foreign = parent(program.clone());
    assert!(f.require_parent(&foreign).is_err());
    drop(foreign);
    drop(program);
    drop(p);
    assert!(weak.upgrade().is_some());
    assert!(program_weak.upgrade().is_some());
    drop(f);
    assert!(weak.upgrade().is_none());
    assert!(program_weak.upgrade().is_none());
}
#[test]
fn context_missing_foreign_nonfinite_and_signed_mask_refusals() {
    let (_, program) = skull_programs().remove(0);
    let p = parent(program.clone());
    let (clock, owner, scene) = inputs(&p);
    assert!(FrameContext::new(p.clone(), clock, None, scene).is_err());
    let mut bad = owner;
    bad.owner += 1;
    assert!(FrameContext::new(p.clone(), clock, Some(bad), scene).is_err());
    bad = owner;
    bad.previous = bad.current;
    assert!(FrameContext::new(p.clone(), clock, Some(bad), scene).is_err());
    bad = owner;
    bad.current.pose.t[0] = f32::NAN;
    assert!(FrameContext::new(p.clone(), clock, Some(bad), scene).is_err());
    bad = owner;
    bad.velocity[2] = f32::INFINITY;
    assert!(FrameContext::new(p.clone(), clock, Some(bad), scene).is_err());
    for dt in [0., -1., f32::NAN, f32::INFINITY] {
        let mut c = clock;
        c.delta_seconds = dt;
        assert!(FrameContext::new(p.clone(), c, Some(owner), scene).is_err());
    }
    let mut s = scene;
    s.app.generation += 1;
    assert!(FrameContext::new(p.clone(), clock, Some(owner), s).is_err());
    s = scene;
    s.source.resource += 1;
    assert!(FrameContext::new(p.clone(), clock, Some(owner), s).is_err());
    s = scene;
    s.view.view[0] = f32::NAN;
    assert!(FrameContext::new(p.clone(), clock, Some(owner), s).is_err());
    let mut cfg = config();
    cfg.allow_reference_stubs = true;
    assert!(
        ActualAppInstanceConfig::new(program.clone(), cfg, p.app(), p.source(), p.owner())
            .is_err()
    );
    cfg = config();
    cfg.seed = SeedPolicy::Reference;
    assert!(
        ActualAppInstanceConfig::new(program, cfg, p.app(), p.source(), p.owner()).is_err()
    );
    for raw in [0, 67, -1, i32::MIN, 107 | 0x80] {
        let m = TransformMask::from_signed(raw);
        assert_eq!(m.raw(), raw as u32);
        assert!(m.require_exact(107).is_err());
    }
    let negative = TransformMask::from_signed(-1);
    assert_eq!(
        [negative.filter(), negative.enter(), negative.leave()],
        [7, 3, 3]
    );
}

// Diagnostic bound programs exercise the real runtime/dispatch;
// they are not whole original effects or a substitute host-provider approval.
#[test]
fn context_pvm_derivative_only_tick_admission() {
    use super::super::{bind::{FunctionBinding, LayerProgram, Program, Route}, funcs::FnKind, vm::Ins};
    let originals = skull_programs();
    let mut census = Vec::new();
    for (path, program) in &originals {
        let mut declarations = Vec::new();
        let mut calls = Vec::new();
        let mut inherited_host_calls = Vec::new();
        let mut functions = std::collections::BTreeMap::<String,serde_json::Value>::new();
        for layer in &program.layers {
            for (scope_index, scope) in layer.scopes().into_iter().enumerate() {
                for (index, binding) in scope.functions.iter().enumerate() {
                    functions.entry(binding.symbol.clone()).or_insert_with(||serde_json::json!({"symbol":binding.symbol,"kind":format!("{:?}",binding.kind)}));
                    if let FnKind::BetaHost(value) = binding.kind {
                        declarations.push(serde_json::json!({"layer":layer.id,"uid":layer.source_uid,"scope":scope_index,"function_index":index,"symbol":binding.symbol,"legacy_constant":value,"bits":value.to_bits()}));
                    }
                }
                for (pc, ins) in scope.instructions.iter().enumerate().filter(|(_,i)|i.op==0x53) {
                    let binding = &scope.functions[ins.o[2] as usize];
                    let beta=matches!(binding.kind, FnKind::BetaHost(_));
                    if !beta&&!matches!(binding.kind,FnKind::EffectIsRunning|FnKind::EffectIsRenderingEnabled|FnKind::EffectIsTeleporting|FnKind::Duration|FnKind::LightAlloc|FnKind::LightKill|FnKind::LightUpdate) {continue;}
                    let args:Vec<_>=(0..ins.o[3] as usize).map(|i| {
                        let reg=ins.extra[i*2+1];let d=decode_reg(reg);let at=d.local as usize*32;
                        let words=if d.scope==0 {scope.constants.get(at..at+16).map(|v|(0..4).map(|j|u32::from_le_bytes(v[j*4..j*4+4].try_into().unwrap())).collect::<Vec<_>>())} else {None};
                        serde_json::json!({"type_word":ins.extra[i*2],"reg":reg,"bank":d.bank,"scope":d.scope,"local":d.local,"constant_words":words})
                    }).collect();
                    let record=serde_json::json!({"layer":layer.id,"uid":layer.source_uid,"scope":scope_index,"pc":pc,"symbol":binding.symbol,"kind":format!("{:?}",binding.kind),"has_code":scope.has_code,"init_or_selected_evolve":scope_index==0||std::ptr::eq(scope,layer.evolve()),"kick_target":program.is_kick_target(layer.id),"args":args,"return":ins.o[4],"operands":ins.o,"extra":ins.extra,
                        "following_instructions":scope.instructions.iter().skip(pc+1).take(4).map(|i|serde_json::json!({"op":i.op,"o":i.o,"extra":i.extra})).collect::<Vec<_>>() });
                    if beta {calls.push(record.clone());}inherited_host_calls.push(record);
                }
            }
        }
        println!("BETAHOST {path}: declarations={} static_calls={} init_or_selected_calls={}",declarations.len(),calls.len(),calls.iter().filter(|c|c["init_or_selected_evolve"]==true).count());
        census.push(serde_json::json!({"path":path,"layers":program.layers.len(),"all_bound_functions":functions.values().collect::<Vec<_>>(),"declarations":declarations,"calls":calls,"inherited_host_calls":inherited_host_calls,"unresolved":program.unresolved_functions,"reference_stubs":program.reference_stubs}));
    }
    if let Ok(path)=std::env::var("PVM_CENSUS") {std::fs::write(path,serde_json::to_vec_pretty(&census).unwrap()).unwrap();}
    let original = &originals[0].1;
    let binding = |kind:FnKind| original.layers.iter().flat_map(|l|l.scopes()).flat_map(|s|&s.functions).find(|f|f.kind==kind).cloned().unwrap_or_else(|| {
        // A diagnostic event emitter needs trigger even if this original
        // family uses generate. Resolve the real existing dispatcher kind.
        let symbol=match kind {FnKind::Trigger=>"trigger",FnKind::InitPayload=>"initPayload",FnKind::Kick=>"kick",_=>panic!("missing actual transform binding")};
        let resolved=super::super::funcs::resolve(symbol);assert_eq!(resolved,kind);
        FunctionBinding{symbol:symbol.into(),kind:resolved}
    });
    let make_call = |slot:u32,args:&[u32],ret:u32| Ins { sampler_index: None,op:0x53,argc:5,o:[0,u32::MAX,slot,args.len() as u32,ret],extra:args.iter().flat_map(|&r|[0,r]).collect()};
    let transform = |kind:FnKind,mask:u32| {
        let mut constants=vec![0u8;64];
        for (i,v) in [5.0f32,7.,11.].into_iter().enumerate() {constants[i*4..i*4+4].copy_from_slice(&v.to_le_bytes());}
        constants[32..36].copy_from_slice(&mask.to_le_bytes());
        Program {has_code:true,constants,functions:vec![binding(kind)],instructions:vec![make_call(0,&[0x22000000,0x1a000001,REG_VOID],0x22010000)],..Program::default()}
    };
    let diagnostic = |point:bool,payload:bool,mask:u32| {
        let mut program=(**original).clone();
        let kind=if point {FnKind::XformW2L { point: true }} else {FnKind::DxformdtW2L};
        let child=LayerProgram {id:if payload {1} else {0},source_uid:"diagnostic-transform".into(),init:transform(kind,mask),registers_per_bank:[0,1,0,0],..LayerProgram::default()};
        program.layers=vec![child];program.routes.clear();
        if payload {
            // Existing runtime emits/routes/drains this real empty event;
            // no event owner, Ready flag or function result is injected.
            let mut constants=vec![0u8;96];constants[0..4].copy_from_slice(&(-1i32).to_le_bytes());constants[32..36].copy_from_slice(&0.5f32.to_le_bytes());constants[64..68].copy_from_slice(&7u32.to_le_bytes());
            let key=0x1c010000;
            let functions:Vec<FunctionBinding>=[FnKind::Trigger,FnKind::InitPayload,FnKind::Kick].into_iter().map(binding).collect();
            let stream=Program{has_code:true,constants,functions,instructions:vec![make_call(0,&[0x08000000,0x20000001],key),make_call(1,&[0x08000002,key],REG_VOID),make_call(2,&[0x08000002],REG_VOID)],..Program::default()};
            program.layers.insert(0,LayerProgram{id:0,source_uid:"diagnostic-emitter".into(),time_fixed:stream,registers_per_bank:[0,1,0,0],..LayerProgram::default()});
            program.routes.push(Route{channel:"diagnostic-event".into(),target:1,global_event:7});
        }
        Arc::new(program)
    };
    for (b8,stride) in [(0.25,0),(0.125,4)] {
        for payload in [false,true] {
            let p=parent(diagnostic(false,payload,107));let (clock,mut owner,scene)=inputs(&p);
            owner.previous.pose.q=[0.,0.,0.,1.];owner.current.pose.q=[0.,0.,1.,0.];owner.velocity=[2.,3.,4.];
            let ctx=source_context(p.clone(),clock,owner,scene,0.125,b8,stride,Some(Arc::from([0])),TickTimes{scene_time:8.,effect_age:0.5});
            assert!(ctx.point107(107,[5.,7.,11.]).err().unwrap().0.contains("NeedInput"));
            assert!(EffectInstance::new(p.program().clone(),p.config().clone()).is_err());
            let mut instance=EffectInstance::new_with_context(p,ctx.clone()).unwrap();
            instance.tick_frame(clock.delta_seconds).unwrap_or_else(|e|panic!("derivative-only b8={b8} stride={stride} real_B0={payload}: {}",e.0));
            let layer=if payload {1} else {0};let out=instance.pools[layer].particles[0].regs[1][0];
            let got=[out.f(0),out.f(1),out.f(2)];let expected=if payload {[0.;3]}else{[-78.,-109.,-4.]};
            assert_eq!(got,expected);assert_eq!(ctx.counts().point,0);assert_eq!(ctx.counts().derivative,1);assert_eq!(ctx.counts().source_payload_zero,u64::from(payload));assert_eq!(instance.frame,1);
            if payload {let event=instance.source_payload(layer,0).unwrap();assert!(!event.has_position&&!event.has_orientation);}
            println!("DERIVATIVE b8={b8} stride={stride} real_B0={payload} output={got:?} frame={}",instance.frame);
        }
        let p=parent(diagnostic(true,false,107));let (clock,owner,scene)=inputs(&p);
        let ctx=source_context(p.clone(),clock,owner,scene,0.125,b8,stride,Some(Arc::from([0])),TickTimes{scene_time:8.,effect_age:0.5});
        let mut instance=EffectInstance::new_with_context(p,ctx.clone()).unwrap();
        assert!(instance.tick_frame(clock.delta_seconds).err().unwrap().0.contains("NeedInput"));assert_eq!(instance.frame,0);
        assert!(instance.tick_frame(clock.delta_seconds).err().unwrap().0.contains("poisoned"));assert!(instance.set_context(ctx).err().unwrap().0.contains("poisoned"));
    }
    let p=parent(diagnostic(false,false,235));let (clock,owner,scene)=inputs(&p);
    let ctx=source_context(p.clone(),clock,owner,scene,0.125,0.25,0,Some(Arc::from([0])),TickTimes{scene_time:8.,effect_age:0.5});
    let mut instance=EffectInstance::new_with_context(p,ctx.clone()).unwrap();
    assert!(instance.tick_frame(clock.delta_seconds).err().unwrap().0.contains("unsupported raw mask"));assert_eq!(instance.frame,0);
    assert!(instance.tick_frame(clock.delta_seconds).err().unwrap().0.contains("poisoned"));assert!(instance.set_context(ctx).err().unwrap().0.contains("poisoned"));
}
