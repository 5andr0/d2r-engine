use super::*;

fn parent() -> Arc<ActualAppInstanceConfig> {
    let source = crate::test_inputs::unholy_skull();
    let program = Arc::new(EffectProgram::bind(source.bytes()).unwrap());
    ActualAppInstanceConfig::new(program, InstanceConfig {
        seed: SeedPolicy::Native { root_word: 1192 }, slot_rule: SlotRule::Native,
        effect_id: 1192, owner_q: Some([0., 0., 1., 0.]), owner_velocity: [5., -2., 9.],
        object_state: None, camera_position: [2., 3., 4.], color_variant: None, allow_reference_stubs: false,
        ..InstanceConfig::default()
    }, AppIdentity { application: 1192, instance: 1, generation: 2 },
    SourceEpoch { installation: 4, resource: 5 }, Some(19)).unwrap()
}

#[test]
fn l2w_interpolation_direction_hemisphere_and_supported_domain() {
    let prev = Pose { t: [100., 200., 300.], q: [0., 0., 0., 1.] };
    let cur = Pose { t: [8., 12., 16.], q: [0., 0., 1., 0.] };
    let p = [1., 2., 3.];
    let guard = f32::from_bits(0x7f800000);
    let close = |got: [f32; 3], expected: [f32; 3]| {
        for (a,b) in got.into_iter().zip(expected) { assert!((a-b).abs() < 0.0002, "{got:?} != {expected:?}"); }
    };
    // Independently analytic 180Z -> 90Z -> identity, CURRENT toward PREVIOUS.
    // B8 deliberately differs: it is backed/read but does not select19.
    for (c8, expected) in [(0.,[7.,10.,19.]),(0.125,[52.,107.,161.]),(0.25,[101.,202.,303.])] {
        close(interpolation::point19(prev,cur,p,0.25,0.7,c8,guard).unwrap(),expected);
    }
    let negative_previous = Pose { q: [0.,0.,0.,-1.], ..prev };
    let quarter_turn = Pose { q: [0.,0.,std::f32::consts::FRAC_1_SQRT_2,std::f32::consts::FRAC_1_SQRT_2], ..cur };
    close(interpolation::point19(negative_previous,quarter_turn,p,0.25,0.7,0.125,guard).unwrap(),
        [54.-std::f32::consts::FRAC_1_SQRT_2,106.+3.*std::f32::consts::FRAC_1_SQRT_2,161.]);
    // The directly shared reverse107 body retains its opposite direction and
    // selects B8, not C8. These are three analytic controls, not an old suite.
    close(interpolation::point(prev,cur,[20.,12.,16.],0.25,0.,0.7,guard).unwrap(),[-12.,0.,0.]);
    close(interpolation::point(prev,cur,[54.,107.,158.],0.25,0.125,0.7,guard).unwrap(),[1.,0.,0.]);
    close(interpolation::point(prev,cur,[101.,202.,303.],0.25,0.25,0.7,guard).unwrap(),[1.,2.,3.]);
    let identity_cur = Pose { q: prev.q, ..cur };
    close(interpolation::point19(prev,identity_cur,[0.;3],0.25,0.7,0.5,guard).unwrap(),[192.,388.,584.]); // no clamp
    for dt in [0.,-1.,f32::from_bits(0x2b8cbccc)] {
        close(interpolation::point19(prev,cur,p,dt,0.7,0.1,guard).unwrap(),[7.,10.,19.]);
    }
    assert!(interpolation::point19(prev,cur,p,0.25,0.7,0.1,0.).is_err());
    assert!(interpolation::point19(prev,Pose{q:[0.;4],..cur},p,0.25,0.7,0.,guard).is_err());
    assert!(interpolation::point19(prev,cur,p,0.25,f32::MAX,0.1,guard).is_err());
    println!("SOURCE interpolation analytic endpoints/midpoint, negative hemisphere, no clamp, tiny/negative interval, guard/norm/time refusal; shared107 direction controls PASS; no native parity claim");
}
fn context(parent: Arc<ActualAppInstanceConfig>, interval: f32, c8: f32, stride: u32,
    handles: Option<Arc<[i32]>>, current_q: [f32; 4]) -> Arc<SourceTransformContext> {
    let clock = ClockFrame { sequence: 2, previous_seconds: 1., current_seconds: 1.25, delta_seconds: 0.25 };
    let owner = OwnerFrame { owner: 19,
        previous: PoseSample { sequence: 1, seconds: 1., pose: Pose { t: [100., 200., 300.], q: [0., 0., 0., 1.] } },
        current: PoseSample { sequence: 2, seconds: 1.25, pose: Pose { t: [7., 11., 13.], q: current_q } }, velocity: [5., -2., 9.] };
    let scene = SceneFrame { app: parent.app(), source: parent.source(), scene_generation: 3, view_generation: 4,
        scene_l2w: [[2., 0., 0., 900.], [0., 3., 0., 800.], [0., 0., 4., 700.]],
        view: ViewInput { view: [1.,0.,0.,0.,0.,1.,0.,0.,0.,0.,1.,0.,-2.,-3.,-4.,1.] } };
    let frame = FrameContext::new(parent, clock, Some(owner), scene).unwrap();
    SourceTransformContext::new(frame, SourceInputs { interval_seconds: interval,
        time_b8: ScalarTimeView::new(Arc::from([0.7]), 0, 1, 0).unwrap(),
        time_c8: ScalarTimeView::new(Arc::from([c8]), 0, 1, stride).unwrap(), owner_handles: handles,
        times: TickTimes { scene_time: 1.25, effect_age: 0.25 }, fp: FpPolicy::current_thread().unwrap() }).unwrap()
}
fn payload(position: Option<[f32; 3]>, orientation: Option<[f32; 4]>) -> Arc<SpawnEvent> {
    // Explicit scalar kernel fixture, not an admitted native event stream.
    Arc::new(SpawnEvent { source_parent_identity: None, int_slots: Vec::new(), source_time: None, event_id: 1, parent_self_id: 8, parent_rng: 1192,
        has_position: position.is_some(), position: position.unwrap_or([0.; 3]), position_payload_id: 1,
        has_orientation: orientation.is_some(), orientation: orientation.unwrap_or([0.,0.,0.,1.]), orientation_payload_id: 2,
        has_int: false, int_width: 0, int_payload: [0; 4], int_payload_id: 0,
        has_bool: false, bool_width: 0, bool_payload: [0; 4], bool_payload_id: 0, float_slots: Vec::new(), lerped_time: 0. } )
}

#[test]
fn l2w_current_owner_derivative_and_b0_source_clauses() {
    let parent = parent();
    let q = [0., 0., 1., 0.];
    let ctx = context(parent.clone(), 0.25, 0., 0, Some(Arc::from([0])), q);
    let input = [1., 2., 3.];
    assert_eq!(ctx.point19_at(19, input, None, None).unwrap(), [6., 9., 16.]);
    // Analytical 180-degree Z rotation minus identity /0.25, then independent
    // velocity. Translation history and the unrelated scene matrix are unused.
    assert_eq!(ctx.derivative19(19, input, None).unwrap(), [-3., -18., 9.]);
    assert_eq!(context(parent.clone(),0.25,0.,0,Some(Arc::from([0])),[0.,0.,2.,0.])
        .derivative19(19,input,None).unwrap(),[-27.,-66.,9.]);
    for dt in [0., -0.25, f32::from_bits(0x2b8cbccc)] {
        assert_eq!(context(parent.clone(),dt,0.,0,Some(Arc::from([0])),q).derivative19(19,input,None).unwrap(),[5.,-2.,9.]);
    }
    let empty = payload(None,None);
    assert_eq!(ctx.derivative19(19,input,Some(&empty)).unwrap(),[0.;3]);
    assert_eq!(ctx.point19_at(19,input,Some(&empty),None).unwrap(),[6.,9.,16.]);
    let translation = payload(Some([10.,20.,30.]),None);
    assert_eq!(ctx.point19_at(19,input,Some(&translation),None).unwrap(),[11.,22.,33.]);
    let rotation = payload(None,Some(q));
    assert_eq!(ctx.point19_at(19,input,Some(&rotation),None).unwrap(),[-1.,-2.,3.]);
    assert_eq!(ctx.point19_at(19,input,Some(&payload(Some([10.,20.,30.]),Some(q))),None).unwrap(),[9.,18.,33.]);
    let invalid = context(parent.clone(),0.25,0.,0,Some(Arc::from([-1])),q);
    assert!(invalid.derivative19(19,input,None).is_err());
    assert!(invalid.point19_at(19,input,Some(&empty),None).is_err());
    assert_eq!(invalid.derivative19(19,[f32::NAN;3],Some(&empty)).unwrap(),[0.;3]);
    for handles in [None,Some(Arc::from([])),Some(Arc::from([0,0]))] {
        let missing=context(parent.clone(),0.25,0.,0,handles,q);
        assert_eq!(missing.derivative19(19,input,None).unwrap(),[0.;3]);
        assert_eq!(missing.point19_at(19,input,None,None).unwrap(),input);
    }
    assert!(ctx.derivative19(-19,input,None).is_err());
    assert!(ctx.point19_at(17,input,None,None).is_err());
    let missing_phase = "mask 19 point interpolation requires an initialized phase";
    assert!(context(parent.clone(), 0.25, 0., 4, Some(Arc::from([0])), q)
        .point19_at(19, input, None, None)
        .unwrap_err().0.contains(missing_phase));
    assert!(context(parent, 0.25, 0.1, 0, Some(Arc::from([0])), q)
        .point19_at(19, input, None, None)
        .unwrap_err().0.contains(missing_phase));
    println!("SOURCE finite non-interpolated points, current owner not scene, independentvelocity, nonunitQ, guardedinterval, B0zero/empty/partial, invalid-vs-missinghandle and exactmask controls PASS; scalar diagnostic, no native execution");
}
