use super::*;
use crate::pvm::context::{provider::*, time::*, *};
use crate::pvm::{
    asset::{Field, Model, Object},
    bind::{ExternalBinding, FunctionBinding, Route},
    funcs,
    vm::{Ins, REG_VOID},
};
use std::sync::atomic::{AtomicUsize, Ordering};
fn field(name: &'static str, kind: &'static str, values: &[u32]) -> Field {
    Field {
        name,
        kind,
        bytes: values.iter().flat_map(|v| v.to_le_bytes()).collect(),
        string: String::new(),
        strings: Vec::new(),
    }
}
fn call(index: u32, args: &[u32], ret: u32) -> Ins {
    Ins {
        sampler_index: None,
        op: 0x53,
        argc: 5,
        o: [0, u32::MAX, index, args.len() as u32, ret],
        extra: args.iter().flat_map(|v| [0, *v]).collect(),
    }
}
fn function(symbol: &str) -> FunctionBinding {
    FunctionBinding {
        symbol: symbol.into(),
        kind: funcs::resolve(symbol),
    }
}
fn program(endpoint: bool, kill: bool) -> Arc<EffectProgram> {
    let mut model = Model {
        version: (2, 9, 5),
        revision: 8000,
        objects: Vec::new(),
    };
    let mut layers = Vec::new();
    for layer in 0..2 {
        let uid = 1 + layer * 5;
        let mut e8 = field("NeedsEvolveOnDeath", "bool", &[]);
        e8.bytes.push(u8::from(endpoint && layer == 1));
        model.objects.push(Object {
            uid,
            kind: "CLayerCompileCache".into(),
            fields: vec![
                field("FeatureFlags", "uint", &[4]),
                field("ActiveEvaluatorMask", "uint", &[32]),
                e8,
                field(
                    "WaitingState_TimeVarying",
                    "uint",
                    &[if layer == 1 { 16 } else { 0 }],
                ),
                field("Fields", "link[]", &[2, uid + 1, uid + 2]),
                field("BlobCache_Backends", "link[]", &[2, uid + 3, uid + 4]),
            ],
        });
        for k in 0..2 {
            model.objects.push(Object {
                uid: uid + 1 + k,
                kind: "CLayerCompileCacheField".into(),
                fields: vec![
                    field("FieldNameID", "uint", &[0x80000000 + k]),
                    field("FieldType", "uint", &[31]),
                    field("FieldStorageSize", "uint", &[4]),
                    field("FieldFlags", "uint", &[1]),
                ],
            });
        }
        for k in 0..2 {
            model.objects.push(Object {
                uid: uid + 3 + k,
                kind: "CCompilerBlobCache".into(),
                fields: vec![field("Identifier", "uint", &[4 + k])],
            });
        }
        let ext = vec![
            ExternalBinding {
                slot: 0,
                canonical: 0,
                name: "self.lifeRatio".into(),
                native_type: 31,
            },
            ExternalBinding {
                slot: 1,
                canonical: 1,
                name: "self.invLife".into(),
                native_type: 31,
            },
        ];
        let mut init = Program {
            has_code: true,
            externals: ext.clone(),
            constants: vec![0; 32],
            instructions: vec![Ins {
                sampler_index: None,
                op: 0x44,
                argc: 2,
                o: [0x20000000, 1, 0, 0, 0],
                extra: vec![],
            }],
            ..Program::default()
        };
        init.constants[..4]
            .copy_from_slice(&(if layer == 0 { 0.25f32 } else { 0.5f32 }).to_le_bytes());
        let evolve = if layer == 0 {
            let mut constants = vec![0u8; 192];
            for (i, value) in [40f32, 1., 0., 1.].iter().enumerate() {
                constants[(i + 1) * 32..(i + 1) * 32 + 4].copy_from_slice(&value.to_le_bytes());
            }
            constants[160..164].copy_from_slice(&7u32.to_le_bytes());
            Program {
                has_code: true,
                constants,
                externals: ext.clone(),
                functions: vec![
                    function("generate_int2_float_float_float_float_pCtxS"),
                    function("initPayload"),
                    function("kick"),
                ],
                instructions: vec![
                    call(
                        0,
                        &[
                            0x09000000, 0x20000001, 0x20000002, 0x20000003, 0x20000004, REG_VOID,
                        ],
                        0x1c010000,
                    ),
                    call(1, &[0x08000005, 0x1c010000], REG_VOID),
                    call(2, &[0x08000005], REG_VOID),
                ],
                ..Program::default()
            }
        } else {
            let mut constants = vec![0u8; 64];
            constants[..4].copy_from_slice(&3f32.to_le_bytes());
            constants[32..36].copy_from_slice(&19u32.to_le_bytes());
            let mut p = Program {
                has_code: true,
                constants,
                externals: ext.clone(),
                functions: vec![function("dxformdt_l2w_f_masked_float3_int_pCtxS")],
                instructions: vec![call(0, &[0x22000000, 0x1a000001, REG_VOID], 0x22010000)],
                ..Program::default()
            };
            if kill {
                p.functions.push(function("self.kill_bool_pCtxS"));
                p.instructions
                    .push(call(1, &[0x08000001, REG_VOID], REG_VOID));
            }
            p
        };
        layers.push(LayerProgram {
            id: layer,
            source_uid: format!("${uid:08X}"),
            init,
            time_fixed: evolve.clone(),
            time_varying: evolve,
            external_count: 2,
            inv_life_slot: Some(1),
            life_ratio_slot: Some(0),
            registers_per_bank: [0, 8, 0, 0],
            ..LayerProgram::default()
        });
    }
    Arc::new(EffectProgram {
        probe_host_functions: Vec::new(),
        layers,
        routes: vec![Route {
            channel: "actual-diagnostic-birth".into(),
            target: 1,
            global_event: 7,
        }],
        child_rsm: Some(1193),
        max_tick_delta: Ok(Some(0.1)),
        max_tick_count: Ok(Some(10)),
        unresolved_functions: vec![],
        reference_stubs: vec![],
        model,
    })
}
struct Fixture {
    runtime: EffectInstance,
    owner: Arc<SourceEffectOwner>,
    cache: Arc<SourceLifecycle>,
    engine: Arc<SourceTimeContext>,
    scene: Arc<SourceCullScene>,
}
fn actual_frame(parent: Arc<ActualAppInstanceConfig>, n: u64) -> Arc<FrameContext> {
    let dt = 0.1f32;
    let clock = ClockFrame {
        sequence: n + 1,
        previous_seconds: n as f64 * f64::from(dt),
        current_seconds: (n + 1) as f64 * f64::from(dt),
        delta_seconds: dt,
    };
    let sample = |n: u64, seconds: f64| PoseSample {
        sequence: n,
        seconds,
        pose: crate::pvm::native_host::Pose {
            t: [n as f32 * 4., 0., 0.],
            q: [0., 0., 0., 1.],
        },
    };
    FrameContext::new(
        parent.clone(),
        clock,
        Some(OwnerFrame {
            owner: 42,
            previous: sample(n, clock.previous_seconds),
            current: sample(n + 1, clock.current_seconds),
            velocity: [2., 3., 4.],
        }),
        SceneFrame {
            app: parent.app(),
            source: parent.source(),
            scene_generation: 5,
            view_generation: 6,
            scene_l2w: [[1., 0., 0., 4.], [0., 1., 0., 0.], [0., 0., 1., 0.]],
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
        min: [-1.; 3],
        max: [1.; 3],
    }
}
fn schedule() -> SourceSchedule {
    SourceSchedule {
        storage_quality: 0.25,
        context_quality: 0.25,
        quality_table: None,
        cadence: 0,
        block_index: 0,
        task_dependencies: 16,
        context_dependencies: 0,
        work: vec![],
    }
}
fn setup(p: Arc<EffectProgram>) -> Fixture {
    let cfg = InstanceConfig {
        seed: SeedPolicy::Native { root_word: 0x1193 },
        slot_rule: SlotRule::Native,
        effect_id: 1193,
        owner_q: Some([0., 0., 0., 1.]),
        owner_velocity: [2., 3., 4.],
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
            application: 1193,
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
    let context = SourceContext::new_source_defaults(1193, parent.source(), 4);
    let source = SourceOwner::admit(context.clone(), parent.clone(), 7).unwrap();
    let cache = context
        .lifecycle(SourceLimits {
            owners: 16,
            wrappers: 16,
            banks: 2,
        })
        .unwrap();
    let owner = cache
        .admit_owner(
            source.clone(),
            AppOwnerDefinition {
                flags164: 4,
                birth_b5: true,
            },
        )
        .unwrap();
    owner.set_time_scale(0.75).unwrap();
    let frame = actual_frame(parent, 0);
    let scene = SourceCullScene::new_source_defaults(context.clone(), 5);
    let camera = scene
        .publish_camera(
            frame.clock(),
            6,
            frame.scene().view,
            [
                [1., 0., 0., 0.],
                [0., 1., 0., 0.],
                [0., 0., 1., 0.],
                [0., 0., 0., 1.],
            ],
        )
        .unwrap();
    let engine = SourceTimeContext::new_source_initialized(context);
    let update = engine.publish_update(frame.clock(), 0.08).unwrap();
    let mut runtime = update
        .new_occupied_instance(
            source,
            frame,
            camera,
            bounds(),
            actions(),
            0,
            SourceScope::TimeFixed,
            Some(Arc::from([0])),
            TickTimes {
                scene_time: 10.,
                effect_age: 0.,
            },
            FpPolicy::current_thread().unwrap(),
        )
        .unwrap();
    runtime
        .enable_source_lifecycle(
            owner.clone(),
            SourceRuntimeLimits {
                rows_per_layer: 256,
                fields_per_layer: 64,
                dependency_jobs: 8,
            },
        )
        .unwrap();
    runtime
        .set_source_lifecycle_step(cache.publish(update).unwrap(), schedule())
        .unwrap();
    Fixture {
        runtime,
        owner,
        cache,
        engine,
        scene,
    }
}
fn advance(t: &mut Fixture) {
    let frame = actual_frame(t.owner.owner().parent().clone(), 1);
    let update = t.engine.publish_update(frame.clock(), 0.06).unwrap();
    let phase = update
        .occupied_preliminary(
            &t.runtime,
            frame.clone(),
            0,
            SourceScope::TimeFixed,
            0,
            t.runtime.pools[0].particles.len(),
        )
        .unwrap();
    let transform = SourceTransformContext::from_phase(
        frame.clone(),
        phase,
        Some(Arc::from([0])),
        TickTimes {
            scene_time: 11.,
            effect_age: 0.1,
        },
        FpPolicy::current_thread().unwrap(),
    )
    .unwrap();
    let camera = t
        .scene
        .publish_camera(
            frame.clock(),
            6,
            frame.scene().view,
            [
                [1., 0., 0., 0.],
                [0., 1., 0., 0.],
                [0., 0., 1., 0.],
                [0., 0., 0., 1.],
            ],
        )
        .unwrap();
    let step = t
        .owner
        .owner()
        .begin_step(transform, camera, bounds(), actions())
        .unwrap();
    t.runtime.set_source_provider(step).unwrap();
    t.runtime
        .set_source_lifecycle_step(t.cache.publish(update).unwrap(), schedule())
        .unwrap();
}
#[test]
fn life_actual_grown_cache_publication_ids_and_owner_death() {
    let mut t = setup(program(false, false));
    let weak = Arc::downgrade(&t.owner);
    let cacheweak = Arc::downgrade(&t.cache);
    let frame = t.runtime.lifecycle_frame().unwrap();
    t.owner.set_time_scale(1.5).unwrap();
    assert_eq!(
        frame.gather(&[t.owner.clone()], true).unwrap(),
        (vec![0.75], true)
    );
    t.runtime.tick_frame(0.1).unwrap();
    assert_eq!(t.runtime.spawned_totals[1], 40);
    assert_eq!(t.owner.row_references(), 41);
    let snapshot = t.runtime.committed_source_snapshot().unwrap();
    let phase = snapshot.transform().phase().unwrap();
    assert_eq!(phase.kind(), SourcePhaseKind::OccupiedRegular);
    assert_eq!(phase.views().0.value(), 0.08);
    assert_eq!(phase.views().1.value().to_bits(), 0);
    assert_eq!(phase.time_scale_view().unwrap().stride_bytes(), 0);
    let events: Vec<_> = (0..40)
        .map(|i| Arc::downgrade(t.runtime.source_payload(1, i).unwrap()))
        .collect();
    for (i, row) in t.runtime.pools[1].particles.iter().enumerate() {
        assert_eq!(row.self_id, (1u64 << 32) | i as u64);
        assert_eq!(
            row.life_ratio.to_bits(),
            (0.5f32 * (0.75f32 * 0.08f32)).to_bits()
        );
        assert_eq!(
            [
                row.regs[1][0].f(0),
                row.regs[1][0].f(1),
                row.regs[1][0].f(2)
            ],
            [2., 3., 4.]
        );
    }
    t.owner.stop_and_mark_death().unwrap();
    advance(&mut t);
    let next = t.runtime.lifecycle_frame().unwrap();
    assert_eq!(next.gather(&[t.owner.clone()], true).unwrap().0, [1.5]);
    t.runtime.tick_frame(0.1).unwrap();
    assert_eq!(t.runtime.alive(0), 0);
    assert_eq!(t.runtime.alive(1), 0);
    assert_eq!(t.owner.row_references(), 0);
    assert!(events.iter().all(|w| w.upgrade().is_none()));
    assert_eq!(t.cache.retire_completed().unwrap(), 1);
    assert!(t.owner.owner().require_live().is_err());
    drop(next);
    drop(frame);
    drop(t);
    assert!(weak.upgrade().is_none());
    assert!(cacheweak.upgrade().is_none());
    println!(
        "LIFE actual Generate40 -> event-owned init -> ordinary D/.75/0, issued pair IDs, mutable1.5 vs published.75, source ownerInf E8false retirement, final refs0 PASS"
    );
}
#[test]
fn life_complete_unstable_partition_deferred_endpoint_and_callback() {
    let mut t = setup(program(true, false));
    t.runtime.tick_frame(0.1).unwrap();
    // These are explicitly authored current VM storage values, not reference output.
    for i in 0..40 {
        t.runtime.pools[1].particles[i].life_ratio = if i % 2 == 0 { 1.25 } else { 0.2 };
        t.runtime.pools[1].ext[i * 2 + 1] = Rv::scalar(0.);
        t.runtime.pools[1].particles[i].regs[1][7] = Rv::scalar_i(i as i32);
    }
    let mut expected: Vec<_> = (0..40).collect();
    let mut n = 40;
    for i in (0..40).rev() {
        if i % 2 == 0 {
            n -= 1;
            expected.swap(i, n);
        }
    }
    expected.truncate(n);
    let count = Arc::new(AtomicUsize::new(0));
    let witness = count.clone();
    let mut s = schedule();
    s.task_dependencies = 0;
    s.work.push(
        SourceDependencyWork::new(16, move || {
            witness.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
        .unwrap(),
    );
    let f = t.runtime.lifecycle_frame().unwrap();
    t.runtime.set_source_lifecycle_step(f, s).unwrap();
    let p = t.runtime.program.clone();
    let host = t.runtime.host(0., None);
    t.runtime.run_occupied(&p.layers[1], 1, &host).unwrap();
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert_eq!(t.runtime.pools[1].particles.len(), 20);
    assert_eq!(t.owner.row_references(), 21);
    for (i, old) in expected.iter().enumerate() {
        assert_eq!(t.runtime.pools[1].particles[i].regs[1][7].l[0], *old as u32);
        assert_eq!(
            t.runtime.pools[1].particles[i].self_id,
            (1u64 << 32) | *old as u64
        );
        assert_eq!(
            t.runtime.source_payload(1, i).unwrap().parent_self_id,
            t.runtime.pools[1].particles[i].parent_self_id
        );
    }
    drop(t);
    let mut callback = setup(program(true, true));
    callback.runtime.tick_frame(0.1).unwrap();
    assert_eq!(callback.runtime.spawned_totals[1], 40);
    assert_eq!(callback.runtime.pools[1].particles.len(), 0);
    assert_eq!(callback.owner.row_references(), 1);
    println!(
        "LIFE reverse whole-row/regs/payload/ID permutation, actual deferred job before endpoint, callback second partition and tail release PASS"
    );
}
#[test]
fn life_public_failure_poison_retains_partial_rows_and_cache_work() {
    let mut t = setup(program(true, true));
    let f = t.runtime.lifecycle_frame().unwrap();
    let mut s = schedule();
    s.task_dependencies = 0;
    s.work.push(
        SourceDependencyWork::new(16, || {
            Err(RuntimeError("actual dependency failed".into()))
        })
        .unwrap(),
    );
    t.runtime.set_source_lifecycle_step(f, s).unwrap();
    let error = t.runtime.tick_frame(0.1).unwrap_err();
    assert!(
        error.0.contains("actual dependency failed"),
        "{}",
        error.0
    );
    assert_eq!(t.owner.row_references(), 41);
    assert_eq!(t.runtime.pools[1].particles.len(), 40);
    assert!(
        t.runtime
            .tick_frame(0.1)
            .unwrap_err()
            .0
            .contains("poisoned")
    );
    assert!(t.runtime.committed_source_snapshot().is_err());
    let next = t
        .engine
        .publish_update(
            actual_frame(t.owner.owner().parent().clone(), 1).clock(),
            0.06,
        )
        .unwrap();
    assert!(t.cache.publish(next.clone()).is_err());
    let owner = t.owner.clone();
    let cache = t.cache.clone();
    drop(t);
    assert_eq!(owner.row_references(), 0);
    cache.publish(next).unwrap();
    assert_eq!(cache.retire_completed().unwrap(), 1);
    println!(
        "LIFE actual child failure poisons/no retry, preserves41 row owners and cache exclusion until runtime disposition PASS"
    );
}
#[test]
fn life_quality_missing_fields_foreign_owner_and_reservation_refusals() {
    let p = program(false, false);
    let mut t = setup(p.clone());
    let mut d = t.runtime.lifecycle.as_ref().unwrap().definitions[1].clone();
    d.backends.remove(&4);
    assert!(
        selected(&p.layers[1], &d, &schedule(), false)
            .unwrap()
            .is_none()
    );
    assert!(
        selected(&p.layers[1], &d, &schedule(), true)
            .unwrap()
            .is_some()
    );
    let mut missing = (*p).clone();
    missing.model.objects[0]
        .fields
        .retain(|f| f.name != "WaitingState_TimeVarying");
    let missing=Arc::new(missing);
    assert_eq!(definition(&missing, &missing.layers[0], 64).unwrap().waiting,0);
    let other = setup(program(false, false));
    let foreign = other.runtime.lifecycle_frame().unwrap();
    assert!(
        t.runtime
            .set_source_lifecycle_step(foreign, schedule())
            .is_err()
    );
    assert_eq!(t.runtime.frame, 0);
    let w = t.runtime.lifecycle.as_ref().unwrap().wrappers[1].clone();
    assert!(w.reserve(u32::MAX as usize).is_ok());
    assert!(w.reserve(1).is_err());
    let err = t.runtime.tick_frame(0.1).unwrap_err();
    assert!(err.0.contains("lowword exhausted"));
    assert_eq!(t.runtime.queues[1].len(), 40);
    assert_eq!(t.owner.row_references(), 1);
    assert!(t.runtime.tick_frame(0.1).is_err());
    println!(
        "LIFE no varying fallback, missing native defaults/foreign owner refuse before adoption, actual exhausted wrapper refuses birth without dropping queue PASS"
    );
}
#[test]
fn life_mixed_shared_registry_scalar_zero_and_whole_layout_refusal() {
    let t = setup(program(false, false));
    let parent = t.owner.owner().parent();
    let mut cfg = parent.config().clone();
    cfg.effect_id += 1;
    let other_parent = ActualAppInstanceConfig::new(
        parent.program().clone(),
        cfg,
        AppIdentity {
            instance: 2,
            ..parent.app()
        },
        parent.source(),
        Some(42),
    )
    .unwrap();
    let other_source =
        SourceOwner::admit(t.owner.owner().context().clone(), other_parent, 8).unwrap();
    let other = t
        .cache
        .admit_owner(
            other_source,
            AppOwnerDefinition {
                flags164: 4,
                birth_b5: false,
            },
        )
        .unwrap();
    other.set_time_scale(-0.5).unwrap();
    let first = t.runtime.lifecycle_frame().unwrap();
    assert!(first.gather(&[other.clone()], true).is_err());
    // New real publication exposes two actual owners; compare scalar-vs-packed
    // representation without substituting a caller-provided scale array.
    let update = t
        .engine
        .publish_update(actual_frame(parent.clone(), 1).clock(), 0.06)
        .unwrap();
    let frame = t.cache.publish(update).unwrap();
    assert_eq!(
        frame
            .gather(&[t.owner.clone(), other.clone(), t.owner.clone()], true)
            .unwrap(),
        (vec![0.75, -0.5, 0.75], false)
    );
    assert_eq!(
        frame.gather(&[other.clone(), other.clone()], true).unwrap(),
        (vec![-0.5, -0.5], true)
    );
    assert_eq!(
        frame.gather(&[other.clone()], false).unwrap(),
        (vec![1.], true)
    );
    let mut bad = (*program(false, false)).clone();
    bad.model.objects[1]
        .fields
        .iter_mut()
        .find(|f| f.name == "FieldStorageSize")
        .unwrap()
        .bytes = 5u32.to_le_bytes().to_vec();
    let bad=Arc::new(bad);
    assert!(
        definition(&bad, &bad.layers[0], 64)
            .err()
            .unwrap()
            .0
            .contains("unsupported complete source field")
    );
    drop(t);
    let mut zero = setup(program(false, false));
    zero.owner.set_time_scale(-0.0).unwrap();
    advance(&mut zero); // before initializer, next actual source update
    zero.runtime.tick_frame(0.1).unwrap();
    assert_eq!(zero.runtime.pools[0].particles[0].life_ratio.to_bits(), 0);
    assert_eq!(zero.runtime.pools[1].particles[0].life_ratio.to_bits(), 0);
    println!(
        "LIFE actual shared owner mixed negative scale gather vs scalar, unpublished ID rejection, unsupported whole layout and scalar signed-zero no-age-write PASS"
    );
}
#[test]
fn life_initializer_failure_keeps_actual_parent_work_and_no_retry() {
    let mut p = (*program(false, false)).clone();
    p.layers[0].init.instructions.push(Ins {
        sampler_index: None,
        op: 0xff,
        argc: 0,
        o: [0; 5],
        extra: vec![],
    });
    let mut t = setup(Arc::new(p));
    assert!(t.runtime.tick_frame(0.1).is_err());
    assert_eq!(t.owner.row_references(), 1);
    assert!(!t.runtime.initialized);
    assert!(
        t.runtime
            .tick_frame(0.1)
            .unwrap_err()
            .0
            .contains("poisoned")
    );
    let next = t
        .engine
        .publish_update(
            actual_frame(t.owner.owner().parent().clone(), 1).clock(),
            0.06,
        )
        .unwrap();
    assert!(t.cache.publish(next.clone()).is_err());
    let cache = t.cache.clone();
    let owner = t.owner.clone();
    drop(t);
    assert_eq!(owner.row_references(), 0);
    cache.publish(next).unwrap();
    println!(
        "LIFE actual first initializer failure retains owner/cache lease before any occupied loop; no retry, final row refs0 PASS"
    );
}
#[test]
fn life_late_vm_failure_preserves_actual_callback_metadata() {
    let mut p = (*program(true, true)).clone();
    p.layers[1].time_fixed.instructions.push(Ins {
        sampler_index: None,
        op: 0xff,
        argc: 0,
        o: [0; 5],
        extra: vec![],
    });
    let mut t = setup(Arc::new(p));
    assert!(t.runtime.tick_frame(0.1).is_err());
    assert_eq!(
        t.runtime.lifecycle.as_ref().unwrap().killed[1],
        vec![true; 40]
    );
    assert_eq!(t.owner.row_references(), 41);
    assert!(
        t.runtime
            .tick_frame(0.1)
            .unwrap_err()
            .0
            .contains("poisoned")
    );
    println!(
        "LIFE actual40 lane callbacks retained before later VM error; full source owners retained and no retry PASS"
    );
}
#[test]
fn defaults_authentic_presence_loader_and_strict_refusals() {
    let bytes = crate::test_inputs::unholy_skull();
    let p = Arc::new(EffectProgram::bind(bytes.bytes()).unwrap());
    let layer = p
        .layers
        .iter()
        .find(|l| l.source_uid == "$00000083")
        .unwrap();
    let cache = p
        .model
        .objects
        .iter()
        .find(|o| o.uid_is(&layer.source_uid))
        .unwrap();
    assert_eq!(uint(cache, "WaitingState_TimeVarying").unwrap(), 16);
    assert_eq!(uint(cache, "FeatureFlags").unwrap(), 14);
    assert_eq!(cache.field("NeedsEvolveOnDeath").unwrap().bytes, [1]);
    assert_eq!(bytes.bytes().len(), 176772);
    assert_eq!(bytes.sha256_hex(), "f4ef119d5a7b58642b2a9332e7834218d2899dcec74b418ca82cb3401031d35a");
    let metadata = definition(&p, layer, 256).unwrap();
    assert!(metadata.endpoint);
    assert_eq!(metadata.waiting,16);
    assert!(metadata.backends.contains(&0)); // native omitted Identifier -> spawn
    assert!(metadata.backends.contains(&4) && metadata.backends.contains(&5));
    let root = definition(&p, &p.layers[0], 256).unwrap();
    assert_eq!(root.waiting,0);
    for uid in [0x31,0x214,0x294] {
        let object=p.model.object(uid).unwrap();
        assert!(object.field("NeedsEvolveOnDeath").is_none());
        assert_eq!(SourceMetadata::read(&p,object,Rule::EvolveOnDeath).unwrap().value(),0);
    }
    let backend=p.model.object(0x210).unwrap();
    assert_eq!(backend.string("ClassName"),"CPU/CPU_VM");
    let omitted=SourceMetadata::read(&p,backend,Rule::BackendIdentifier).unwrap();
    assert_eq!(omitted.value(),0);
    omitted.require(&p).unwrap();
    assert!(omitted.require(&Arc::new((*p).clone())).is_err());
    assert!(SourceMetadata::read(&p,&backend.clone(),Rule::BackendIdentifier).is_err());
    assert!(SourceMetadata::read(&p,cache,Rule::BackendIdentifier).is_err());
    for mutation in 0..5 {
        let mut changed=(*p).clone();
        let object=changed.model.objects.iter_mut().find(|o|o.uid==0x210).unwrap();
        match mutation {
            0=>object.fields.push(field("Identifier","float",&[0])),
            1=>{let mut f=field("Identifier","uint",&[0]);f.bytes.pop();object.fields.push(f);},
            2=>{object.fields.push(field("Identifier","uint",&[0]));object.fields.push(field("Identifier","uint",&[4]));},
            3=>object.kind="CLayerCompileCache".into(),
            _=>{let duplicate=object.clone();changed.model.objects.push(duplicate);},
        }
        let changed=Arc::new(changed);
        assert!(SourceMetadata::read(&changed,changed.model.object(0x210).unwrap(),Rule::BackendIdentifier).is_err());
    }
    let mut unknown=cache.clone();unknown.fields.retain(|f|f.name!="FeatureFlags");
    assert!(uint(&unknown,"FeatureFlags").is_err());
    // No source byte/model rewrite occurred and escaped metadata retains exactly
    // its immutable program; a separately bound identical model is foreign.
    let weak=Arc::downgrade(&p);
    drop(root);drop(metadata);drop(p);
    assert!(weak.upgrade().is_some());drop(omitted);assert!(weak.upgrade().is_none());
    println!(
        "DEFAULTS authenticated {} sha={} HEX cache11/31/214/294 omissions and cache83 E8true/W16/Feature14 preserved; backend CPU/CPU_VM native0=spawn; wrong class/type/width/duplicates/foreign generation/unknown omission refused; final release0 PASS",
        bytes.original_path(),
        bytes.sha256_hex()
    );
}
#[test]
fn life_wrapper_registry_retains_counter_after_last_runtime() {
    let t = setup(program(false, false));
    let context=t.owner.owner().context().clone();
    let cache = t.cache.clone();
    let program = t.runtime.program.clone();
    let wrapper = cache.wrapper(program.clone(), 1).unwrap();
    let first = wrapper.reserve(7).unwrap();
    assert_eq!(first.at(6).unwrap(), (1u64 << 32) | 6);
    drop(first);
    drop(wrapper);
    drop(t);
    let wrapper = cache.wrapper(program, 1).unwrap();
    let next = wrapper.reserve(2).unwrap();
    assert_eq!(next.at(0).unwrap(), (1u64 << 32) | 7);
    let weak = Arc::downgrade(&cache);
    drop(wrapper);
    drop(cache);
    drop(context);
    assert!(weak.upgrade().is_some());
    drop(next);
    assert!(weak.upgrade().is_none());
    println!(
        "LIFE same intrinsic wrapper low counter persists after all runtimes drop; range retains cache, no strong cycle PASS"
    );
}

#[test]
fn lifetime_source_constant_infinity_partition_and_unknown_refusal() {
    let bytes = crate::test_inputs::unholy_skull();
    let actual=Arc::new(EffectProgram::bind(bytes.bytes()).unwrap());
    assert_eq!(actual.layers[3].source_uid,"$00000074");
    let definition=definition(&actual,&actual.layers[3],256).unwrap();
    assert!(matches!(definition.inv,InvLife::Slot(1,true)));
    assert!(definition.endpoint); // authentic cache74 requests its endpoint pass
    // Explicit authored program executes the SAME production constant-backed
    // lifetime/partition route; authentic source DATA above fixes the real leaf.
    let mut p=(*program(false,false)).clone();
    p.layers[0].init.constants[..4].copy_from_slice(&f32::INFINITY.to_le_bytes());
    p.model.objects[2].fields.iter_mut().find(|f|f.name=="FieldFlags").unwrap().bytes=5u32.to_le_bytes().to_vec();
    p.model.objects[2].fields.push(field("FieldConstantSlot","int",&[0]));
    let mut data=vec![2];data.extend([f32::INFINITY.to_bits();8]);
    p.model.objects[0].fields.push(field("ConstantData","uint4[]",&data));
    let mut t=setup(Arc::new(p));
    t.runtime.tick_frame(0.1).unwrap();
    assert!(t.runtime.pools[0].particles.is_empty());
    assert!(t.runtime.pools[0].ext.is_empty());
    assert_eq!(t.owner.row_references(),0);
    assert!(t.runtime.committed_source_snapshot().is_ok());
    let mut unknown=(*program(false,false)).clone();
    unknown.layers[0].init.constants[..4].copy_from_slice(&f32::INFINITY.to_le_bytes());
    let mut unknown=setup(Arc::new(unknown));
    assert!(unknown.runtime.tick_frame(0.1).unwrap_err().0.contains("finite life admission"));
    assert!(unknown.runtime.tick_frame(0.1).unwrap_err().0.contains("poisoned"));
    println!("LIFETIME authentic Unholy74 source constant +Inf; actual production separate age multiply/add -> native signed partition -> E8false complete tail retirement; uncharacterized nonfinite refused/poison PASS");
}

#[test]
fn host_strict_missing_current_providers_refuse_and_preserve_reference() {
    use crate::pvm::funcs::hostguard;
    hostguard::reset_evidence();
    for (symbol,reference_value) in [("_pksi_vvGetVfxAttenuation_SI_float3",1f32),("sim.lodQueryPoint_float3_pCtxS",0f32)] {
        for discard in [false,true] {
            let mut p=(*program(false,false)).clone();
            let mut constants=vec![0u8;64];
            constants[..12].copy_from_slice(&[3f32,4.,5.].iter().flat_map(|v|v.to_le_bytes()).collect::<Vec<_>>());
            constants[32..36].copy_from_slice(&42f32.to_le_bytes());
            let args=if symbol.starts_with("sim."){vec![0x22000000,REG_VOID]}else{vec![0x22000000]};
            p.layers[0].init=Program{has_code:true,constants,functions:vec![function(symbol)],instructions:vec![
                Ins{ sampler_index: None,op:0x4a,argc:2,o:[0x20010001,0x20000001,0,0,0],extra:vec![]},
                call(0,&args,if discard{REG_VOID}else{0x20010001}),
            ],..Program::default()};
            for layer in &mut p.layers {layer.physics=Program::default();layer.time_fixed=Program::default();layer.time_varying=Program::default();}
            let p=Arc::new(p);let mut source=setup(p.clone());
            let error=source.runtime.tick_frame(0.1).unwrap_err();
            assert!(error.0.contains("NeedInput: characterized current provider absent")&&error.0.contains(symbol)&&error.0.contains("PC=Some(1)"),"{}",error.0);
            assert_eq!(source.runtime.pools[0].particles[0].regs[1][1].f(0).to_bits(),42f32.to_bits());
            assert_eq!(source.runtime.frame,0);assert!(source.runtime.committed_source_snapshot().is_err());
            assert!(source.runtime.tick_frame(0.1).unwrap_err().0.contains("poisoned"));
            if !discard {
                let mut legacy=EffectInstance::new(p,source.runtime.cfg.clone()).unwrap();
                legacy.tick_frame(0.1).unwrap();
                assert_eq!(legacy.pools[0].particles[0].regs[1][1].f(0).to_bits(),reference_value.to_bits());
            }
        }
    }
    let evidence=hostguard::take_evidence();
    assert_eq!(evidence.iter().filter(|e|e["strict"]==true).count(),4);
    assert_eq!(evidence.iter().filter(|e|e["strict"]==false).count(),2);
    println!("HOST actual owned initializer reached both missing providers/including discarded return; sentinel preserved, no commit/retry; legacy1/0 retained. Evidence={evidence:?}");
}

#[test]
fn read_kill_bit_observes_lane_writes_and_survives_endpoint_reentry() {
    let mut p = program(true, false);
    let layer = &mut Arc::get_mut(&mut p).unwrap().layers[1];
    layer.external_count = 3;
    let load = Ins {
        sampler_index: None,
        op: 0x43,
        argc: 2,
        o: [0x00010001, 2, 0, 0, 0],
        extra: vec![],
    };
    let read = |ret| {
        let mut ins = call(0, &[0x00010001], ret);
        ins.o[0] = 6;
        ins.extra[0] = 8;
        ins
    };
    let mut kill = call(1, &[0x02010004, 0x00010001], REG_VOID);
    kill.o[0] = 6;
    kill.extra[0] = 24;
    kill.extra[2] = 8;
    for scope in [&mut layer.time_fixed, &mut layer.time_varying] {
        scope.externals.push(ExternalBinding {
            slot: 2,
            canonical: 2,
            name: "ParticleContextS".into(),
            native_type: u32::MAX,
        });
        scope.functions = vec![
            function("self.readKillBit_pCtxS"),
            function("self.kill_bool_pCtxS"),
        ];
        scope.instructions = vec![
            load.clone(),
            read(0x02010002),
            kill.clone(),
            read(0x02010003),
        ];
    }
    let mut t = setup(p.clone());
    let rt = &mut t.runtime;
    rt.tick_frame(0.1).unwrap();
    let lp = &p.layers[1];
    let host = rt.host(0., None);
    let frame = rt.lifecycle_frame().unwrap();
    let run = |rt: &mut EffectInstance, scope, prog: &Program, residual| {
        let phase = frame
            .update()
            .lifecycle_phase(
                rt,
                rt.context().unwrap().frame().clone(),
                1,
                scope,
                38,
                2,
                Arc::from([0.75; 2]),
                false,
                residual,
            )
            .unwrap();
        rt.install_phase(phase).unwrap();
        rt.run_source_span(lp, prog, 1, 38, 2, &host, true)
            .unwrap();
    };
    // Two adjacent rows, only one of which requests a kill.
    rt.pools[1].particles[38].regs[1][4] = Rv::scalar_i(-1);
    run(rt, SourceScope::TimeFixed, &lp.time_fixed, None);
    let masks = |rt: &EffectInstance, i: usize| {
        let regs = &rt.pools[1].particles[i].regs[1];
        assert_eq!(regs[2].b, crate::pvm::vm::bank::BOOL);
        [regs[2].i(0), regs[3].i(0)]
    };
    assert_eq!(masks(rt, 38), [0, -1]);
    assert_eq!(masks(rt, 39), [0, 0]);
    // Place a natural expiry beside the killed row and compact both to the tail.
    rt.pools[1].particles[37].life_ratio = 1.;
    rt.pools[1].particles[38].life_ratio = 1.;
    rt.pools[1].particles[38].regs[1][4] = Rv::scalar_i(0);
    rt.sync_life(lp, 1);
    assert_eq!(rt.partition(1, &mut [0.75; 40]), 38);
    run(
        rt,
        SourceScope::TimeVarying,
        &lp.time_varying,
        Some(Arc::from([0.; 2])),
    );
    assert_eq!(masks(rt, 38), [0, 0]);
    assert_eq!(masks(rt, 39), [-1, -1]);
    assert_eq!(
        &rt.lifecycle.as_ref().unwrap().killed[1][38..],
        &[false, true]
    );
}
