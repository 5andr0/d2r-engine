use super::super::{provider::*, time::*};
use super::*;
use crate::pvm::{
    bind::{EffectProgram, FunctionBinding, LayerProgram, Program},
    funcs,
    runtime::{EffectInstance, InstanceConfig, SeedPolicy, SlotRule, ViewInput},
    vm::{Ins, REG_VOID, Rv},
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
fn program() -> Arc<EffectProgram> {
    let symbols = [
        "xform_l2w_f_masked_float3_int_pCtxS",
        "xform_l2w_d_masked_float3_int_pCtxS",
        "effect.axisUp_pCtxI",
        "effect.orientation_pCtxI",
    ];
    let mut constants = vec![0; 96];
    for (i, v) in [1f32, 2., 3.].iter().enumerate() {
        constants[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    constants[32..36].copy_from_slice(&17u32.to_le_bytes());
    constants[64..68].copy_from_slice(&18u32.to_le_bytes());
    let init = Program {
        has_code: true,
        constants,
        functions: symbols
            .iter()
            .map(|s| FunctionBinding {
                symbol: s.to_string(),
                kind: funcs::resolve(s),
            })
            .collect(),
        instructions: vec![
            call(0, &[0x22000000, 0x1a000001, REG_VOID], 0x22010000),
            call(0, &[0x22000000, 0x1a000002, REG_VOID], 0x22010001),
            call(1, &[0x22000000, 0x1a000002, REG_VOID], 0x22010002),
            call(2, &[REG_VOID], 0x22010003),
            call(3, &[REG_VOID], 0x25010004),
        ],
        ..Program::default()
    };
    Arc::new(EffectProgram {
        probe_host_functions: Vec::new(),
        layers: vec![LayerProgram {
            id: 0,
            source_uid: "authored-transform".into(),
            init,
            external_count: 2,
            inv_life_slot: Some(1),
            life_ratio_slot: Some(0),
            registers_per_bank: [0, 8, 0, 0],
            ..LayerProgram::default()
        }],
        routes: vec![],
        child_rsm: Some(1203),
        max_tick_delta: Ok(Some(0.1)),
        max_tick_count: Ok(Some(10)),
        unresolved_functions: vec![],
        reference_stubs: vec![],
        model: crate::pvm::asset::Model {
            version: (2, 9, 5),
            revision: 8000,
            objects: vec![],
        },
    })
}
struct Fixture {
    runtime: EffectInstance,
    context: Arc<SourceContext>,
    update: Arc<SourceUpdate>,
}
fn setup() -> Fixture {
    setup_interval(0.08)
}
fn setup_interval(interval: f32) -> Fixture {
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
        program(),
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
        pose: crate::pvm::native_host::Pose {
            t: if sequence == 0 { [0.; 3] } else { [4., 5., 6.] },
            q,
        },
    };
    let frame = FrameContext::new(
        parent.clone(),
        clock,
        Some(OwnerFrame {
            owner: 42,
            previous: sample(0, 0., [0., 0., 0., 1.]),
            current: sample(1, clock.current_seconds, [0., 0., 1., 1.]),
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
    let update = engine.publish_update(clock, interval).unwrap();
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
            SourceScope::Init,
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

fn publish(t: &Fixture) {
    let source = t.runtime.source_provider().unwrap();
    let coordinates = t.context.coordinates_source_initialized();
    source
        .publish_owner_matrix(
            coordinates,
            [[0., -3., 0., 4.], [2., 0., 0., 5.], [0., 0., 4., 6.]],
        )
        .unwrap();
    let previous = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ];
    let current = [
        [0., 2., 0., 0.],
        [-3., 0., 0., 0.],
        [0., 0., 4., 0.],
        [4., 5., 6., 1.],
    ];
    source
        .publish_owner_matrices(previous, current)
        .unwrap();
}
fn vec3(row: &crate::pvm::runtime::Particle, slot: usize) -> [f32; 3] {
    [
        row.regs[1][slot].f(0),
        row.regs[1][slot].f(1),
        row.regs[1][slot].f(2),
    ]
}
fn near(a: [f32; 3], b: [f32; 3]) {
    for i in 0..3 {
        assert!((a[i] - b[i]).abs() < 3e-5, "{a:?} vs {b:?}");
    }
}
#[test]
fn transform_actual_vm_noninterp_current_unnormalized_q_and_matrix_custody() {
    let mut t = setup();
    publish(&t);
    t.runtime.tick_frame(0.1).unwrap();
    let row = &t.runtime.pools[0].particles[0];
    assert_eq!(vec3(row, 0), [5., 7., 9.]);
    assert_eq!(vec3(row, 1), [-5., 0., 3.]);
    assert_eq!(vec3(row, 2), [-5., 0., 3.]);
    assert_eq!(vec3(row, 3), [-3., 0., 0.]);
    let source = t.runtime.source_provider().unwrap().clone();
    assert!(
        source
            .publish_owner_matrices([[0.; 4]; 4], [[0.; 4]; 4])
            .is_err()
    );
    source.owner().retire();
    assert!(source.matrices().is_err());
    println!(
        "TRANSFORM actual f17 currentT/full64B matrices, f/d18 unnormalized currentQ, distinct scaled pCtxI matrix, retirement refusal PASS"
    );
}
#[test]
fn transform_actual_interp_phase_first_q_axes_and_two_q_mask18() {
    let mut t = setup();
    publish(&t);
    let f = t.runtime.context().unwrap().frame().clone();
    t.runtime.pools[0].particles[0].life_ratio = 1.06;
    t.runtime.pools[0].ext[0] = Rv::scalar(1.06);
    t.runtime.pools[0].ext[1] = Rv::scalar(2.);
    let scale = t
        .update
        .publish_time_scale(&t.runtime, &f, 0, Arc::from([0.75]))
        .unwrap();
    let phase = t
        .update
        .life_endpoint_first(&mut t.runtime, f, 0, SourceScope::Init, 0, 1, &scale)
        .unwrap();
    let c8 = phase.views().1.value();
    assert!(c8 > 0. && c8 < 0.08);
    t.runtime.install_phase(phase).unwrap();
    t.runtime.tick_frame(0.1).unwrap();
    let row = &t.runtime.pools[0].particles[0];
    let alpha = c8 / 0.08;
    near(
        vec3(row, 0),
        [
            1. + 4. * (1. - alpha),
            2. + 5. * (1. - alpha),
            3. + 6. * (1. - alpha),
        ],
    );
    // FIRST previousQ is identity, currentQ is deliberately distinct/nonunit:
    // source interpolated axis uses only previous, unlike effect.orientation/18.
    near(vec3(row, 3), [0., 1., 0.]);
    let z = 1. - alpha;
    let norm = (z * z + 1.).sqrt();
    let q = [0., 0., z / norm, 1. / norm];
    let v = [1., 2., 3.];
    let expected = [
        v[0] * (1. - 2. * q[2] * q[2]) - v[1] * 2. * q[2] * q[3],
        v[1] * (1. - 2. * q[2] * q[2]) + v[0] * 2. * q[2] * q[3],
        3.,
    ];
    near(vec3(row, 1), expected);
    near(vec3(row, 2), expected);
    assert!(row.regs[1][4].f(2) > 0.);
    println!(
        "TRANSFORM genuine endpoint C8 phase, source17 delta/enterzero and f/d18 normalize/inverse/product; firstQ-only axes distinguish current orientation PASS"
    );
}
#[test]
fn transform_partial_payload_missing_stream_and_invalid_handles() {
    let t = setup();
    let context = t.runtime.context().unwrap();
    let event = Arc::new(SpawnEvent {
        source_parent_identity: None,
        int_slots: Vec::new(),
        source_time: None,
        event_id: 3,
        parent_self_id: 1,
        parent_rng: 2,
        has_position: false,
        position: [0.; 3],
        position_payload_id: 0,
        has_orientation: true,
        orientation: [0., 0., 1., 1.],
        orientation_payload_id: 7,
        has_int: false,
        int_width: 0,
        int_payload: [0; 4],
        int_payload_id: 0,
        has_bool: false,
        bool_width: 0,
        bool_payload: [0; 4],
        bool_payload_id: 0,
        float_slots: vec![],
        lerped_time: 0.,
    });
    assert_eq!(
        context
            .point1718_at(17, [1., 2., 3.], Some(&event), (0, 0), None)
            .unwrap(),
        [1., 2., 3.]
    );
    assert_eq!(
        context
            .point1718_at(18, [1., 2., 3.], Some(&event), (0, 0), None)
            .unwrap(),
        [-5., 0., 3.]
    );
    assert!(
        context
            .point1718_at(17, [1.; 3], None, (0, 0), None)
            .is_err()
    );
    let copy = |owner_handles| {
        let i = context.inputs();
        SourceInputs {
            interval_seconds: i.interval_seconds,
            time_b8: i.time_b8.clone(),
            time_c8: i.time_c8.clone(),
            owner_handles,
            times: i.times,
            fp: i.fp,
        }
    };
    let inputs = copy(None);
    let missing = SourceTransformContext::new(context.frame().clone(), inputs).unwrap();
    assert_eq!(
        missing
            .point1718_at(17, [1., 2., 3.], None, (0, 0), None)
            .unwrap(),
        [1., 2., 3.]
    );
    let invalid = copy(Some(Arc::from([-1])));
    let invalid = SourceTransformContext::new(context.frame().clone(), invalid).unwrap();
    assert!(
        invalid
            .point1718_at(18, [1.; 3], None, (0, 0), None)
            .is_err()
    );
    println!(
        "TRANSFORM explicit authored actual-B0 scalar record: partial suppresses owner, missing stream copy distinct from invalid handle/missing64B matrix refusal PASS"
    );
}
#[test]
fn transform_tiny_interval_and_unclamped_translation_scalar_edges() {
    let mut tiny = setup_interval(1e-14);
    publish(&tiny);
    let frame = tiny.runtime.context().unwrap().frame().clone();
    tiny.runtime.pools[0].particles[0].life_ratio = 2.;
    tiny.runtime.pools[0].ext[0] = Rv::scalar(2.);
    tiny.runtime.pools[0].ext[1] = Rv::scalar(2.);
    let scale = tiny
        .update
        .publish_time_scale(&tiny.runtime, &frame, 0, Arc::from([0.75]))
        .unwrap();
    let phase = tiny
        .update
        .life_endpoint_first(
            &mut tiny.runtime,
            frame,
            0,
            SourceScope::Init,
            0,
            1,
            &scale,
        )
        .unwrap();
    tiny.runtime.install_phase(phase).unwrap();
    tiny.runtime.tick_frame(0.1).unwrap();
    near(vec3(&tiny.runtime.pools[0].particles[0], 0), [5., 7., 9.]);
    near(vec3(&tiny.runtime.pools[0].particles[0], 1), [-2., 1., 3.]);
    let t = setup();
    publish(&t);
    let ctx = t.runtime.context().unwrap();
    let matrices = t
        .runtime
        .source_provider()
        .unwrap()
        .matrices()
        .unwrap();
    let make = |interval, c8| {
        let i = ctx.inputs();
        SourceTransformContext::new(
            ctx.frame().clone(),
            SourceInputs {
                interval_seconds: interval,
                time_b8: ScalarTimeView::new(Arc::from([0.37]), 0, 1, 0).unwrap(),
                time_c8: ScalarTimeView::new(Arc::from([c8]), 0, 1, 4).unwrap(),
                owner_handles: Some(Arc::from([0])),
                times: i.times,
                fp: i.fp,
            },
        )
        .unwrap()
    };
    let extrap = make(0.08, 0.16);
    assert_eq!(
        extrap
            .point1718_at(17, [1., 2., 3.], None, (0, 0), Some(matrices))
            .unwrap(),
        [-3., -3., -3.]
    );
    let negative = make(-0.2, 0.16);
    assert_eq!(
        negative
            .point1718_at(17, [1., 2., 3.], None, (0, 0), Some(matrices))
            .unwrap(),
        [5., 7., 9.]
    );
    println!(
        "TRANSFORM actual tiny-D endpoint dispatch plus independently owned finite negative interval/raw time views: guarded reciprocal and no alpha clamp PASS"
    );
}
