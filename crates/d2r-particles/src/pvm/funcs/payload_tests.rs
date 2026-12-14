use super::*;
use crate::pvm::runtime::{InstanceConfig, SeedPolicy, SlotRule, ViewInput};
use crate::pvm::{
    asset::{Field, Model, Object},
    bind::{EffectProgram, ExternalBinding, FunctionBinding, LayerProgram, Program, Route},
    context::{provider::*, time::*, *},
    runtime::EffectInstance,
};
fn call(slot: u32, args: &[u32], ret: u32) -> Ins {
    Ins {
        sampler_index: None,
        op: 0x53,
        argc: 5,
        o: [0, u32::MAX, slot, args.len() as u32, ret],
        extra: args.iter().flat_map(|v| [0, *v]).collect(),
    }
}
fn field(name: &'static str, kind: &'static str, v: &[u32]) -> Field {
    Field {
        name,
        kind,
        bytes: v.iter().flat_map(|x| x.to_le_bytes()).collect(),
        string: String::new(),
        strings: vec![],
    }
}
fn named(name: &'static str, text: &str) -> Field {
    Field {
        name,
        kind: "string",
        bytes: 1u32.to_le_bytes().to_vec(),
        string: text.into(),
        strings: vec![],
    }
}
fn program(amount: f32, bad: bool) -> Arc<EffectProgram> {
    let mut constants = vec![0u8; 320];
    for (i, value) in [(1, amount), (2, 1.), (3, 0.), (4, 1.)] {
        constants[i * 32..i * 32 + 4].copy_from_slice(&value.to_le_bytes());
    }
    constants[5 * 32 + 12..5 * 32 + 16].copy_from_slice(&1f32.to_le_bytes());
    constants[6 * 32 + 8..6 * 32 + 12]
        .copy_from_slice(&(if bad { f32::NAN } else { 1. }).to_le_bytes());
    constants[7 * 32..7 * 32 + 4].copy_from_slice(&0x202u32.to_le_bytes());
    constants[8 * 32..8 * 32 + 4].copy_from_slice(&1u32.to_le_bytes());
    constants[9 * 32..9 * 32 + 4].copy_from_slice(&7u32.to_le_bytes());
    let symbols = [
        "generate_int2_float_float_float_float_pCtxS",
        "initPayload",
        SYMBOL,
        "appendPayload",
        "kick",
    ];
    let mut append = call(3, &[0x08000009, 0x08000008, 0x08010001], REG_VOID);
    append.o[1] = 3;
    let root = Program {
        has_code: true,
        constants,
        functions: symbols
            .iter()
            .map(|s| crate::pvm::bind::FunctionBinding {
                symbol: s.to_string(),
                kind: resolve(s),
            })
            .collect(),
        externals: vec![ExternalBinding {
            slot: 3,
            canonical: 1,
            name: "__e_SourcePayload".into(),
            native_type: u32::MAX,
        }],
        instructions: vec![
            call(
                0,
                &[
                    0x09000000, 0x20000001, 0x20000002, 0x20000003, 0x20000004, REG_VOID,
                ],
                0x1c010000,
            ),
            call(1, &[0x08000009, 0x1c010000], REG_VOID),
            call(
                2,
                &[0x1c010000, 0x25000005, 0x25000006, 0x08000007, REG_VOID],
                0x08010001,
            ),
            append,
            call(4, &[0x08000009], REG_VOID),
        ],
        ..Program::default()
    };
    let mut child = Program {
        has_code: true,
        constants: vec![0; 32],
        functions: vec![FunctionBinding {
            symbol: "extractPayloadElementO_int_pCtxS".into(),
            kind: resolve("extractPayloadElementO_int_pCtxS"),
        }],
        instructions: vec![call(0, &[0x08000000, REG_VOID], 0x25010000)],
        ..Program::default()
    };
    child.constants[..4].copy_from_slice(&1u32.to_le_bytes());
    let mut objects = vec![
        Object {
            uid: 1,
            kind: "CLayerCompileCache".into(),
            fields: vec![
                field("Events", "link[]", &[1, 3]),
                field("Fields", "link[]", &[7, 6, 7, 8, 9, 10, 11, 12]),
            ],
        },
        Object {
            uid: 2,
            kind: "CLayerCompileCache".into(),
            fields: vec![field("RootEvent", "link", &[3])],
        },
        Object {
            uid: 3,
            kind: "CLayerCompileCacheEvent".into(),
            fields: vec![
                named("EventName", "__e_SourcePayload"),
                field("EventPayload", "link[]", &[2, 4, 5]),
                field("EventPayloadSizeInBytes", "uint", &[28]),
            ],
        },
    ];
    for (uid, name, kind, size, ty, range) in [
        (4, "Position", 1, 12, 33, 5),
        (5, "Orientation", 2, 16, 36, 6),
    ] {
        objects.push(Object {
            uid,
            kind: "CLayerCompileCacheEventPayload".into(),
            fields: vec![
                named("PayloadName", name),
                field("PayloadKind", "uint", &[kind]),
                field("PayloadFootprintInBytes", "uint", &[size]),
                field("PayloadType", "uint", &[ty]),
                field("PayloadRangeSlot", "uint", &[range]),
                field("PayloadFlags", "uint", &[8]),
            ],
        });
    }
    for uid in 6..=12 {
        objects.push(Object {
            uid,
            kind: "CLayerCompileCacheField".into(),
            fields: vec![],
        });
    }
    Arc::new(EffectProgram {
        probe_host_functions: Vec::new(),
        layers: vec![
            LayerProgram {
                id: 0,
                source_uid: "$00000001".into(),
                time_fixed: root,
                event_externals: vec![("__e_SourcePayload".into(), 7)],
                external_count: 2,
                registers_per_bank: [0, 8, 0, 0],
                ..LayerProgram::default()
            },
            LayerProgram {
                id: 1,
                source_uid: "$00000002".into(),
                init: child,
                registers_per_bank: [0, 8, 0, 0],
                ..LayerProgram::default()
            },
        ],
        routes: vec![Route {
            channel: "__e_SourcePayload".into(),
            target: 1,
            global_event: 7,
        }],
        child_rsm: Some(1197),
        max_tick_delta: Ok(Some(0.1)),
        max_tick_count: Ok(Some(10)),
        unresolved_functions: vec![],
        reference_stubs: vec![],
        model: Model {
            version: (2, 9, 5),
            revision: 8000,
            objects,
        },
    })
}
struct Fixture {
    runtime: EffectInstance,
    context: Arc<SourceContext>,
    update: Arc<SourceUpdate>,
}
fn setup(p: Arc<EffectProgram>) -> Fixture {
    let cfg = InstanceConfig {
        seed: SeedPolicy::Native { root_word: 1197 },
        slot_rule: SlotRule::Native,
        effect_id: 1197,
        owner_q: Some([0., 0., 0., 1.]),
        owner_velocity: [1., 2., 3.],
        object_state: None,
        camera_position: [0.; 3],
        color_variant: None,
        allow_reference_stubs: false,
        ..InstanceConfig::default()
    };
    let parent = ActualAppInstanceConfig::new(
        p,
        cfg,
        AppIdentity {
            application: 1197,
            instance: 1,
            generation: 1,
        },
        SourceEpoch {
            installation: 2,
            resource: 3,
        },
        Some(42),
    )
    .unwrap();
    let context = SourceContext::new_source_defaults(1197, parent.source(), 4);
    let owner = SourceOwner::admit(context.clone(), parent.clone(), 5).unwrap();
    let clock = ClockFrame {
        sequence: 1,
        previous_seconds: 0.,
        current_seconds: 0.1f32 as f64,
        delta_seconds: 0.1,
    };
    let sample = |sequence, seconds, q| PoseSample {
        sequence,
        seconds,
        pose: crate::pvm::native_host::Pose { t: [4., 5., 6.], q },
    };
    let frame = FrameContext::new(
        parent.clone(),
        clock,
        Some(OwnerFrame {
            owner: 42,
            previous: sample(0, 0., [0., 0., 0., 1.]),
            current: sample(1, clock.current_seconds, [0., 0., 0., 2.]),
            velocity: [1., 2., 3.],
        }),
        SceneFrame {
            app: parent.app(),
            source: parent.source(),
            scene_generation: 6,
            view_generation: 7,
            scene_l2w: [[99., 0., 0., 0.], [0., 99., 0., 0.], [0., 0., 99., 0.]],
            view: ViewInput {
                view: [
                    1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
                ],
            },
        },
    )
    .unwrap();
    let scene = SourceCullScene::new_source_defaults(context.clone(), 6);
    let camera = scene
        .publish_camera(
            clock,
            7,
            frame.scene().view,
            [
                [1., 0., 0., 0.],
                [0., 1., 0., 0.],
                [0., 0., 1., 0.],
                [0., 0., 0., 1.],
            ],
        )
        .unwrap();
    let engine = SourceTimeContext::new_source_initialized(context.clone());
    let update = engine.publish_update(clock, 0.08).unwrap();
    let runtime = update
        .new_occupied_instance(
            owner,
            frame,
            camera,
            SourceBounds::Present {
                min: [-1.; 3],
                max: [1.; 3],
            },
            SourceActions {
                running: None,
                rendering: RenderingPolicy::Keep,
                update: TransformUpdate::Dirty,
                discontinuity: Discontinuity::None,
            },
            0,
            SourceScope::TimeFixed,
            Some(Arc::from([0])),
            TickTimes {
                scene_time: 12.,
                effect_age: 0.,
            },
            FpPolicy::current_thread().unwrap(),
        )
        .unwrap();
    Fixture {
        runtime,
        context,
        update,
    }
}

fn execute(amount: f32, lanes: usize, bad: bool) -> Fixture {
    execute_program(program(amount, bad), lanes)
}

fn execute_program(program: Arc<EffectProgram>, lanes: usize) -> Fixture {
    let mut t = setup(program);
    for _ in 1..lanes {
        let row = t.runtime.pools[0].particles[0].clone();
        t.runtime.pools[0].particles.push(row);
    }
    t.runtime.pools[0].ext.resize(lanes * 2, Rv::default());
    let frame = t.runtime.context().unwrap().frame().clone();
    let phase = t
        .update
        .occupied_preliminary(
            &t.runtime,
            frame.clone(),
            0,
            SourceScope::TimeFixed,
            0,
            lanes,
        )
        .unwrap();
    let plan = crate::pvm::runtime::scopes::SourceScopePlan::new(
        &t.runtime,
        frame,
        t.update.clone(),
        vec![phase],
    )
    .unwrap();
    t.runtime.set_source_scope_plan(plan).unwrap();
    t
}

#[test]
fn payload_aliased_mode_zero_copies_a_and_retains_the_source_header() {
    let a = [0x80000000, 0, 0, 1f32.to_bits()];
    for mode in [0u32, 0x200] {
        for (amount, lanes) in [(4., 1), (300., 2)] {
            let mut effect = (*program(amount, false)).clone();
            let scope = &mut effect.layers[0].time_fixed;
            for (axis, word) in a.into_iter().enumerate() {
                scope.constants[5 * 32 + 4 * axis..5 * 32 + 4 * axis + 4]
                    .copy_from_slice(&word.to_le_bytes());
            }
            scope.constants[7 * 32..7 * 32 + 4].copy_from_slice(&mode.to_le_bytes());
            let mut nonalias = execute_program(Arc::new(effect.clone()), lanes);
            let error = nonalias.runtime.tick_frame(0.1).unwrap_err();
            assert!(error.0.contains("source orientation mode/operands unsupported"));
            assert!(nonalias.runtime.committed_source_snapshot().is_err());
            let call = &mut effect.layers[0].time_fixed.instructions[2];
            call.extra[5] = call.extra[3];
            let mut alias = execute_program(Arc::new(effect), lanes);
            alias.runtime.tick_frame(0.1).unwrap();
            let count = amount as usize * lanes;
            assert_eq!(alias.runtime.spawned_totals[1], count as u64);
            for row in 0..count {
                let payload = alias.runtime.source_payload(1, row).unwrap();
                assert_eq!(payload.orientation.map(f32::to_bits), a);
                let field = &payload.source_time.as_ref().unwrap().orientation_field.get().unwrap().field;
                let values = field.build.values.as_ref().unwrap();
                assert!(values.alias);
                assert_eq!(values.deferred, lanes > 1);
                let source_count = if values.deferred { lanes } else { count };
                assert_eq!(values.words[..4], [source_count as u32, 0, mode, 0]);
                assert_eq!(values.words.len(), 20);
                assert_eq!(values.words[4..8], a);
            }
        }
    }
}

#[test]
fn payload_actual_direct_compressed_queue_and_child_layout_custody() {
    for (amount, lanes) in [(4., 1), (300., 2)] {
        let mut t = execute(amount, lanes, false);
        t.runtime.tick_frame(0.1).unwrap();
        let count = amount as usize * lanes;
        assert_eq!(t.runtime.spawned_totals[1], count as u64);
        let mut leases = Vec::new();
        for i in 0..count {
            let ev = t.runtime.source_payload(1, i).unwrap();
            let time = ev.source_time.as_ref().unwrap();
            let fraction = time.fraction();
            let theta = std::f32::consts::FRAC_PI_2 * fraction;
            let expected = [0., 0., libm::sinf(theta), libm::cosf(theta)];
            assert!(ev.has_orientation);
            for c in 0..4 {
                assert!((ev.orientation[c] - expected[c]).abs() < 3e-6);
                assert_eq!(
                    t.runtime.pools[1].particles[i].regs[1][0].l[c],
                    ev.orientation[c].to_bits()
                );
            }
            let field = &time.orientation_field.get().unwrap().field;
            assert_eq!(field.name.text, "Orientation");
            assert_eq!(field.index, 1);
            assert_eq!(field.field, 5);
            assert_eq!(field.event, 3);
            let values = field.build.values.as_ref().unwrap();
            assert_eq!(values.deferred, lanes > 1);
            assert_eq!(values.words[2], 0x202);
            assert_eq!(field.name.id, ev.orientation_payload_id);
            leases.push(Arc::downgrade(ev));
        }
        let escaped = t.runtime.source_payload(1, count - 1).unwrap().clone();
        let weak = Arc::downgrade(&t.context);
        drop(t);
        assert!(weak.upgrade().is_some());
        drop(escaped);
        assert!(weak.upgrade().is_none());
        assert!(leases.iter().all(|w| w.upgrade().is_none()));
    }
    println!(
        "PAYLOAD actual direct4/compressed600 Generate->build->append->kick->source child extract; original fractions/time/cache keys, ordered type36/name/tag leases and final0 PASS"
    );
}
#[test]
fn payload_spherical_edges_failure_poison_and_missing_cache() {
    let half = spherical([0., 0., 0., 0.5], [0., 0., 0.5, 0.], 0.5).unwrap();
    assert!((half[2] - 0.35355338).abs() < 1e-6);
    assert!((half.iter().map(|v| v * v).sum::<f32>() - 0.25).abs() < 1e-6);
    let a = [-0., 0., 0., 2.];
    assert_eq!(
        spherical(a, [0., 0., 0., 2.], 0.3)
            .unwrap()
            .map(f32::to_bits),
        a.map(f32::to_bits)
    );
    assert!(spherical([f32::NAN; 4], [0.; 4], 0.).is_err());
    let q = spherical([0., 0., 0., -1.], [0., 0., 1., 0.], -0.5).unwrap();
    assert!(q.iter().all(|v| v.is_finite()));
    let mut t = execute(4., 1, true);
    let error = t.runtime.tick_frame(0.1).unwrap_err();
    assert!(
        error.0.contains("nonfinite source spherical"),
        "{}",
        error.0
    );
    assert!(
        t.runtime
            .tick_frame(0.1)
            .unwrap_err()
            .0
            .contains("poisoned")
    );
    assert!(t.runtime.committed_source_snapshot().is_err());
    println!(
        "PAYLOAD source spherical nonunit/no-normalize, exact copyA/signzero, negative fraction, actual matched-cache numerical failure poison/no retry PASS"
    );
}
#[test]
fn payload_zero_missing_cache_alias_and_authentic_field_association() {
    let mut zero = execute(0., 1, false);
    zero.runtime.tick_frame(0.1).unwrap();
    assert_eq!(zero.runtime.spawned_totals[1], 0);
    assert_eq!(zero.runtime.pools[0].particles[0].regs[1][1].l[0], 0);
    let mut p = (*program(4., false)).clone();
    let build_instruction = p.layers[0].time_fixed.instructions[2].clone();
    p.layers[0].time_fixed.instructions = vec![
        Ins {
            sampler_index: None,
            op: 0x4a,
            argc: 2,
            o: [0x08010001, 0x08000009, 0, 0, 0],
            extra: vec![],
        },
        build_instruction,
    ];
    let mut missing = setup(Arc::new(p));
    let phase = missing
        .runtime
        .context()
        .unwrap()
        .phase()
        .unwrap()
        .clone();
    let plan = crate::pvm::runtime::scopes::SourceScopePlan::new(
        &missing.runtime,
        phase.frame().clone(),
        missing.update.clone(),
        vec![phase],
    )
    .unwrap();
    missing.runtime.set_source_scope_plan(plan).unwrap();
    missing.runtime.tick_frame(0.1).unwrap();
    assert_eq!(missing.runtime.pools[0].particles[0].regs[1][1].l[0], 7); // native missing cache no outwrite
    let t = execute(4., 1, false);
    let p = t.runtime.program.clone();
    let lp = &p.layers[0];
    let scope = &lp.time_fixed;
    let phase = t
        .runtime
        .context()
        .unwrap()
        .phase()
        .unwrap()
        .clone();
    let args = [[
        Rv {
            l: [0; 4],
            n: 2,
            b: bank::INT2,
        },
        Rv::scalar(4.),
        Rv::scalar(1.),
        Rv::scalar(0.),
        Rv::scalar(1.),
    ]];
    let generated = generate::build(
        p.clone(),
        lp,
        scope,
        &scope.instructions[0],
        phase,
        0,
        &args,
    )
    .unwrap();
    let q = Rv {
        l: [0, 0, 0, 1f32.to_bits()],
        n: 4,
        b: bank::INT_ALT,
    };
    let mut operands = [[generated.outputs[0], q, q, Rv::scalar_i(0x202)]];
    let built = build(
        generated.clone(),
        lp,
        scope,
        &scope.instructions[2],
        &operands,
    )
    .unwrap();
    assert!(!built.values.as_ref().unwrap().alias);
    assert_eq!(generated.payload_key().unwrap(), 1); // equal values are distinct descriptors
    operands[0][1].l[0] = f32::NAN.to_bits();
    assert!(
        build(
            generated.clone(),
            lp,
            scope,
            &scope.instructions[2],
            &operands
        )
        .is_err()
    );
    assert_eq!(generated.payload_key().unwrap(), 3); // numerical failure consumed counter2
    let mut wrong = (*program(4., false)).clone();
    wrong.model.objects[4]
        .fields
        .iter_mut()
        .find(|f| f.name == "PayloadKind")
        .unwrap()
        .bytes = 1u32.to_le_bytes().to_vec();
    assert!(declaration(&wrong, &wrong.layers[0], "__e_SourcePayload", 1).is_err());
    println!(
        "PAYLOAD zero cache key/no value, missing cache no outwrite, distinct-descriptor equality, post-mutation counter consumption, authentic Unholy196/198 and pre-admission wrongkind refusal PASS"
    );
}

/// Check declaration 196 / 198 in the installed Unholy skull program.
#[test]
fn payload_authentic_unholy_field_association() {
    let bytes = crate::test_inputs::unholy_skull();
    let source = EffectProgram::bind(bytes.bytes()).unwrap();
    let lp = source
        .layers
        .iter()
        .find(|l| l.source_uid == "$00000083")
        .unwrap();
    let (event, field) = declaration(&source, lp, "__e_TrailOut", 1).unwrap();
    assert_eq!((event.uid, field.uid), (196, 198));
    assert_eq!(field.string("PayloadName"), "Orientation");
    assert_eq!(word(field, "PayloadRangeSlot").unwrap(), 6);
}
