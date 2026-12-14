use super::super::provider::*;
use super::super::time::*;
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
        "effect.axisUp_pCtxI",
        "effect.axisForward_pCtxI",
        "effect.orientation_pCtxI",
        "scene.orientation_f_norm_float3",
        "scene.orientation_fu_norm_float3_float3",
    ];
    let mut constants = vec![0u8; 96];
    constants[8..12].copy_from_slice(&(-1f32).to_le_bytes());
    constants[32 + 8..32 + 12].copy_from_slice(&1f32.to_le_bytes());
    constants[64 + 4..64 + 8].copy_from_slice(&1f32.to_le_bytes());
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
            call(0, &[REG_VOID], 0x22010000),
            call(1, &[REG_VOID], 0x22010001),
            call(2, &[REG_VOID], 0x25010002),
            call(3, &[0x22000000], 0x25010003),
            call(4, &[0x22000001, 0x22000002], 0x25010004),
        ],
        ..Program::default()
    };
    Arc::new(EffectProgram {
        probe_host_functions: Vec::new(),
        layers: vec![LayerProgram {
            id: 0,
            source_uid: "authored-orientation".into(),
            init,
            external_count: 2,
            life_ratio_slot: Some(0),
            inv_life_slot: Some(1),
            registers_per_bank: [0, 8, 0, 0],
            ..LayerProgram::default()
        }],
        routes: vec![],
        child_rsm: Some(1197),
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
fn matrix() -> [[f32; 4]; 3] {
    [[0., -3., 0., 4.], [2., 0., 0., 5.], [0., 0., 4., 6.]]
}
fn near(a: [f32; 4], b: [f32; 4]) {
    for i in 0..4 {
        assert!((a[i] - b[i]).abs() < 2e-6, "{a:?} vs {b:?}");
    }
}
#[test]
fn orientation_actual_dispatch_two_operands_scaled_matrix_and_custody() {
    let mut t = setup();
    let coordinates = t.context.coordinates_source_initialized();
    let source = t.runtime.source_provider().unwrap().clone();
    source
        .publish_owner_matrix(coordinates.clone(), matrix())
        .unwrap();
    assert!(
        source
            .publish_owner_matrix(coordinates.clone(), matrix())
            .is_err()
    );
    t.runtime.tick_frame(0.1).unwrap();
    let p = &t.runtime.pools[0].particles[0];
    assert_eq!(
        [p.regs[1][0].f(0), p.regs[1][0].f(1), p.regs[1][0].f(2)],
        [-3., 0., 0.]
    );
    assert_eq!(
        [p.regs[1][1].f(0), p.regs[1][1].f(1), p.regs[1][1].f(2)].map(f32::to_bits),
        [-0f32, -0., -4.].map(f32::to_bits)
    );
    assert_eq!(p.regs[1][2].l, [0, 0, 0, 2f32.to_bits()]);
    near(p.regs[1][3].l.map(f32::from_bits), [-0., -0., 0., 1.]);
    near(p.regs[1][4].l.map(f32::from_bits), [0., 0., 0., 1.]);
    let q = coordinates.forward_up([0., 0., 1.], [1., 0., 0.]).unwrap();
    near(
        q,
        [
            0.,
            0.,
            -std::f32::consts::FRAC_1_SQRT_2,
            std::f32::consts::FRAC_1_SQRT_2,
        ],
    );
    let first = t.runtime.context().unwrap().phase().unwrap();
    let rephase = first
        .forward_common(&t.runtime, SourceScope::Init, 0, 1)
        .unwrap();
    t.runtime.install_phase(rephase).unwrap();
    assert_eq!(
        t.runtime
            .source_provider()
            .unwrap()
            .axis("effect.axisUp_pCtxI", 0, 0)
            .unwrap(),
        [-3., 0., 0.]
    );
    let weak = Arc::downgrade(&coordinates);
    let owner = source.owner().clone();
    owner.retire();
    assert!(
        t.runtime
            .source_provider()
            .unwrap()
            .axis("effect.axisUp_pCtxI", 0, 0)
            .is_err()
    );
    drop(owner);
    drop(source);
    drop(coordinates);
    drop(t);
    assert!(weak.upgrade().is_none());
    println!(
        "ORIENTATION actual VM F/FU/both args, pCtxI scaled current matrix and pair+16, same-frame rephase custody, retired refusal/final0 PASS"
    );
}
#[test]
fn orientation_missing_foreign_nonfinite_and_interpolation_refusals() {
    let mut missing = setup();
    let e = missing.runtime.tick_frame(0.1).unwrap_err();
    assert!(e.0.contains("initializer absent"), "{}", e.0);
    assert!(
        missing
            .runtime
            .tick_frame(0.1)
            .unwrap_err()
            .0
            .contains("poisoned")
    );
    let mut t = setup();
    let coords = t.context.coordinates_source_initialized();
    let other = setup();
    let foreign = other.context.coordinates_source_initialized();
    let step = t.runtime.source_provider().unwrap().clone();
    assert!(step.publish_owner_matrix(foreign, matrix()).is_err());
    let mut bad = matrix();
    bad[1][2] = f32::NAN;
    assert!(step.publish_owner_matrix(coords.clone(), bad).is_err());
    step.publish_owner_matrix(coords.clone(), matrix())
        .unwrap();
    assert!(coords.forward([f32::MAX; 3]).is_err());
    assert!(coords.forward_up([0., 0., 1.], [f32::NAN; 3]).is_err());
    near(coords.forward([0.; 3]).unwrap(), [-0., -0., 0., 1.]);
    t.runtime.pools[0].ext[0] = Rv::scalar(1.25);
    t.runtime.pools[0].particles[0].life_ratio = 1.25;
    t.runtime.pools[0].ext[1] = Rv::scalar(2.);
    let base = t.runtime.context().unwrap().frame().clone();
    let scale = t
        .update
        .publish_time_scale(&t.runtime, &base, 0, Arc::from([0.75]))
        .unwrap();
    let phase = t
        .update
        .life_endpoint_first(&mut t.runtime, base, 0, SourceScope::Init, 0, 1, &scale)
        .unwrap();
    t.runtime.install_phase(phase).unwrap();
    let source = t.runtime.source_provider().unwrap();
    assert_eq!(source.axis("effect.axisUp_pCtxI",0,0).unwrap(),[0.,1.,0.]);
    let q = source.orientation_field(0, 0).unwrap();
    near(q, [0., 0., 0., 1.]);
    println!(
        "ORIENTATION missing/foreign/nonfinite parents and unclosed axis basis refuse; actual phase C8 interpolation orientation independently positive PASS"
    );
}

#[test]
fn forward_orientation_preserves_coordinate_selectors() {
    // The standalone native emitter chooses selector zero. Source-owned contexts keep their selected basis.
    let profiles = [
        ([0., 0., -1.], [0., -1., 0.]),
        ([0., 1., 0.], [0., 0., -1.]),
        ([0., 0., 1.], [0., -1., 0.]),
        ([0., -1., 0.], [0., 0., -1.]),
        ([0., 0., -1.], [0., -1., 0.]),
        ([0., 0., -1.], [0., -1., 0.]),
    ];
    let t = setup();
    let initialized = t.context.coordinates_source_initialized();
    for (selector, (forward, antiparallel_axis)) in profiles.into_iter().enumerate() {
        let coords = SourceCoordinates {
            context: initialized.context.clone(),
            generation: initialized.generation,
            basis: initialized.basis,
            selector,
        };
        let identity = coords.forward(forward).unwrap();
        let opposite = coords.forward(forward.map(|v| -v)).unwrap();
        // The source SSE reciprocal-square-root refinement is approximate even at unit length.
        assert!(identity[..3].iter().all(|v| v.abs() < 0.001) && identity[3] > 0.999);
        for i in 0..3 { assert!((opposite[i] - antiparallel_axis[i]).abs() < 0.001); }
        assert!(opposite[3].abs() < 0.001);
        if selector == 0 {
            let v = [-0.6, 0., 0.8];
            assert_eq!(coords.forward(v).unwrap(), initialized_forward(v).unwrap());
        }
    }
}
