use super::*;
use crate::map_particles::castapi::{EffectUnit, Straight};
use d2r_particles::pvm::EffectProgram;

/// The registries are process-wide.
static ONE: Mutex<()> = Mutex::new(());

struct Reset(std::sync::MutexGuard<'static, ()>);
impl Reset {
    fn take() -> Self {
        let g = Self(ONE.lock().unwrap_or_else(|p| p.into_inner()));
        retire();
        g
    }
}
impl Drop for Reset {
    fn drop(&mut self) {
        retire();
    }
}

fn expect(program: &str, urgent: bool) {
    owner().expect(program, urgent);
}

const VIEW: M4 = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.];

fn unit(program: &str, speed: f32) -> EffectUnit {
    EffectUnit {
        program: program.into(), anchor: [0.; 3], delay_s: 0., life_s: 0.5, offset: [0.; 3], track: None,
        missile_frames: None, motion: Arc::new(Straight { dir: [0., 0., 1.], speed, range_s: 0.5 }), running_for_life: true,
        hide_at_end: false, light: false, label: "late test".into(), host_ints: Vec::new(), seed: None, policies: Vec::new(),
    }
}

fn late(program: &str, speed: f32) -> (Arc<Ticket>, CastFx) {
    late_unit(unit(program, speed))
}

fn late_unit(unit: EffectUnit) -> (Arc<Ticket>, CastFx) {
    let ticket = Arc::new(Ticket { program: unit.program.clone(), out: Mutex::new(None), done: Condvar::new() });
    expect(&unit.program, true);
    let release = Release { time: 0., bone: String::new(), offset: [0.; 3] };
    let fx = CastFx::from_unit(Bound::Late(ticket.clone()), unit, &release, None, 0, 1, true).unwrap();
    (ticket, fx)
}

fn bound() -> Bind {
    let mut n = NativeEffect::pending();
    let mut program = EffectProgram::empty();
    program.child_rsm = Some(0);
    n.program = Arc::new(program);
    Ok(Arc::new(n))
}

#[test]
fn a_standing_effect_starts_whole_when_it_can_be_drawn() {
    let _one = Reset::take();
    let (ticket, mut fx) = late("late/standing", 0.);
    fx.step_at(&VIEW, 10.0).unwrap();
    fx.step_at(&VIEW, 10.1).unwrap();
    assert!(fx.late.is_some() && fx.report.live_ticks == 0 && !fx.report.finished);
    ticket.set(bound());
    fx.step_at(&VIEW, 10.2).unwrap();
    assert!(fx.late.is_none() && fx.report.live_ticks == 0, "bound, but its records are not on the GPU");
    settled("late/standing");
    fx.step_at(&VIEW, 10.3).unwrap();
    assert!((1..=7).contains(&fx.report.live_ticks), "begins now, not 0.3 s into its life: {}", fx.report.live_ticks);
}

#[test]
fn a_moving_effect_stays_on_its_path() {
    let _one = Reset::take();
    let (ticket, mut fx) = late("late/moving", 10.);
    fx.step_at(&VIEW, 10.0).unwrap();
    ticket.set(bound());
    fx.step_at(&VIEW, 10.05).unwrap();
    assert_eq!(fx.report.live_ticks, 4, "it does not wait for the GPU");
    assert!((fx.position[2] - 0.5).abs() < 0.02, "{:?}", fx.position);
}

#[test]
fn a_moving_effect_catches_up_with_its_path_unseen() {
    let _one = Reset::take();
    let (ticket, mut fx) = late("late/moving", 10.);
    fx.step_at(&VIEW, 10.0).unwrap();
    ticket.set(bound());
    let mut now = 10.3; // 18 ticks behind, more than one frame may run
    fx.step_at(&VIEW, now).unwrap();
    assert!(fx.turn_hidden(), "not where it belongs yet");
    while fx.turn_hidden() {
        now += 1. / 60.;
        assert!(now < 10.4, "still {} ticks", fx.report.live_ticks);
        fx.step_at(&VIEW, now).unwrap();
    }
    assert!((f64::from(fx.position[2]) - (now - 10.0) * 10.).abs() < 0.2, "{:?} at {now}", fx.position);
}

#[test]
fn no_light_shines_before_its_effect() {
    let _one = Reset::take();
    let (ticket, mut fx) = late("late/light", 10.);
    fx.light = true;
    ticket.set(bound());
    fx.step_at(&VIEW, 10.0).unwrap();
    fx.step_at(&VIEW, 10.05).unwrap();
    fx.frames.push((0, crate::map_particles::ParticleFrame { sample: [0; crate::map_particles::SAMPLE], side: BTreeMap::new() }));
    assert!(fx.report.live_ticks > 0 && fx.light_input().is_none(), "its records are not on the GPU");
    gpu_failed("late/light");
    assert!(fx.light_input().is_none(), "nor will they be");
    settled("late/light");
    assert!(fx.light_input().is_some());
}

#[test]
fn nothing_waits_for_ever() {
    let _one = Reset::take();
    let (ticket, mut fx) = late("late/stuck", 0.);
    fx.step_at(&VIEW, 10.0).unwrap();
    ticket.set(bound());
    fx.step_at(&VIEW, 10.5).unwrap();
    assert_eq!(fx.report.live_ticks, 0);
    fx.step_at(&VIEW, 10.0 + HOLD_S + 0.01).unwrap();
    assert!(fx.report.live_ticks > 0, "the GPU never answered");
}

#[test]
fn a_failed_bind_ends_the_effect() {
    let _one = Reset::take();
    let (ticket, mut fx) = late("late/failed", 0.);
    fx.step_at(&VIEW, 10.0).unwrap();
    ticket.set(Err("no such program".into()));
    assert!(fx.step_at(&VIEW, 10.1).unwrap_err().to_string().contains("no such program"));
}

#[test]
fn a_failed_gpu_build_is_tried_again_by_later_casts_only_so_often() {
    let _one = Reset::take();
    let effect = NativeEffect::pending();
    for _ in 1..GPU_TRIES {
        gpu_failed("late/gpu");
        assert!(!coming("late/gpu") && undrawable("late/gpu"));
        assert!(!has_lazy_gpu() && owner().catalogue.is_empty(), "nothing retries it by itself");
        used(None, "late/gpu", &effect);
        assert!(coming("late/gpu"));
        assert_eq!(std::mem::take(&mut owner().catalogue).len(), 1);
    }
    gpu_failed("late/gpu");
    used(None, "late/gpu", &effect);
    assert!(!coming("late/gpu") && owner().catalogue.is_empty());
    retire();
    assert!(!undrawable("late/gpu"), "a new world, or device, starts afresh");
}

#[test]
fn a_cast_never_waits_for_effects_prepared_ahead() {
    let _one = Reset::take();
    let effect = NativeEffect::pending();
    for i in 0..9 {
        owner().submit(format!("q{i}"), effect.effect.clone(), false);
    }
    let sent = std::mem::take(&mut owner().catalogue);
    owner().gpu.extend(sent);
    assert!(take_gpu(true).is_empty());
    assert_eq!(take_gpu(false).keys().collect::<Vec<_>>(), ["q0"], "one at a time");
    // Bound already, still waiting for the GPU: the real cast moves it to the other lane.
    used(None, "q7", &effect);
    used(None, "q3", &effect);
    assert_eq!(take_gpu(true).keys().collect::<Vec<_>>(), ["q3", "q7"]);
    assert_eq!(take_gpu(false).len(), 1);
}

/// A lazy table that refuses every program (its session is never opened).
fn refusing(programs: &[&str]) -> Arc<LazyDirect> {
    Arc::new(LazyDirect {
        repo: PathBuf::new(),
        legacy: PathBuf::new(),
        specs: Default::default(),
        failed: Mutex::new(programs.iter().map(|p| (p.to_string(), "refused".to_string())).collect()),
        bound: Default::default(),
    })
}

#[test]
fn the_worker_answers_every_request_and_leaves_nothing_behind() {
    let _one = Reset::take();
    let lazy = refusing(&["late/a", "late/b", "late/c"]);
    let tickets: Vec<_> = ["late/a", "late/b", "late/c", "late/b"].iter().enumerate().map(|(i, p)| request(&lazy, p, i % 2 == 0)).collect();
    for t in &tickets {
        assert!(t.wait().is_err());
    }
    assert_eq!(first_use_waiting(), 0);
    assert!(owner().jobs.is_empty());
}

#[test]
fn a_retired_world_answers_its_casts_and_passes_nothing_on() {
    let _one = Reset::take();
    let lazy = refusing(&[]);
    let old = owner().world;
    owner().running = true; // the worker is busy with another program
    let ticket = request(&lazy, "late/queued", true);
    enqueue_lazy_effect("late/bound".into(), NativeEffect::pending().effect);
    owner().prefetched.insert(47);
    retire();
    assert!(ticket.get().is_some_and(|r| r.is_err()));
    let g = owner();
    assert!(g.world != old && !g.installed && !g.running);
    assert!(g.jobs.is_empty() && g.open.is_empty() && g.entries.is_empty() && g.catalogue.is_empty() && g.gpu.is_empty() && g.prefetched.is_empty());
}

#[test]
fn a_program_bound_after_its_world_closed_goes_nowhere() {
    let _one = Reset::take();
    let lazy = refusing(&[]);
    let old = owner().world;
    expect("late/gone", true);
    retire();
    let native = NativeEffect::pending();
    deliver(old, &lazy, "late/gone", native.effect.clone(), Arc::new(native));
    assert_eq!(first_use_waiting(), 0);
    assert!(shared_effect("late/gone").is_none() && owner().catalogue.is_empty());
}

#[test]
fn a_program_bound_in_an_earlier_world_is_only_built_again() {
    let _one = Reset::take();
    let lazy = refusing(&[]);
    let native = Arc::new(NativeEffect::pending());
    lazy.bound.lock().unwrap().insert("late/known".into(), (native.effect.clone(), native.clone()));
    let mut state = State { plans: BTreeMap::new(), timelines: None, effects: BTreeMap::new(), announced: BTreeSet::new(), missiles: None, lazy: Some(lazy) };
    assert!(matches!(state.ensure_effect("late/known"), Ok(Bound::Ready(_))));
    assert!(coming("late/known"), "not on this world's GPU yet");
    for _ in 0..64 {
        state.ensure_effect("late/known").unwrap();
    }
    assert_eq!(owner().catalogue.len(), 1, "sent once");
}

#[test]
fn a_gpu_stream_closed_with_its_world_leaves_no_cast_waiting() {
    let _one = Reset::take();
    expect("late/streaming", true);
    drop(crate::map_particles::particle_gpu::stream::Stream::of(["late/streaming".to_string()].into()));
    assert!(!coming("late/streaming"));
}

#[cfg(feature = "map-viewer")]
#[test]
#[ignore = "installed Abyss PVM, isolated CPU process"]
fn installed_abyss_first_tick_tracks_original_deadline() {
    use crate::map_particles::castapi::{self, revealed_missiles as reveals, warlock_fire};
    use std::time::{Duration, Instant};

    use std::sync::atomic::{AtomicBool, Ordering};
    static LIVE: AtomicBool = AtomicBool::new(true);

    let _one = Reset::take();
    castapi::register_warlock_flights(|| LIVE.load(Ordering::SeqCst));
    let game = d2r_assets::gamefiles::require();
    let read = |path: &str| game.read(path).map_err(|e| e.to_string());
    let key = crate::map_monster_missile::plan_key(709);
    let plan = warlock_fire::plans(&read).find(|(k, _)| *k == key).unwrap().1.unwrap();
    assert_eq!(plan.range_frames, 50.);
    // Use real PVM layers, no renderer records. Ticket delivery and readiness
    // are explicit, independent of OS scheduling and worker throughput.
    let mut native = NativeEffect::pending();
    native.program = Arc::new(EffectProgram::bind(&read(&plan.program).unwrap()).unwrap());
    let native = Arc::new(native);
    let frame = Instant::now();
    let at = |ms| frame + Duration::from_millis(ms);
    let expires = at(500);
    let run = |admit_ms: u64, bind_ms: u64, ready_ms: u64, revoke: bool| {
        assert!(admit_ms <= bind_ms && bind_ms <= ready_ms);
        let (reveal, life) = reveals::Reveal::from_view(
            709, frame, expires, at(admit_ms), castapi::warlock_flights_enabled,
        ).unwrap().unwrap();
        let mut u = reveals::unit(709, &plan, [0.; 3], life, (0, 9), false).unwrap();
        u.seed = Some(7);
        let (ticket, fx) = late_unit(u);
        let mut fx = fx.with_reveal(709, life, reveal).unwrap();
        let step = |fx: &mut CastFx, ms: u64| {
            fx.step_projected_with(&VIEW, None, 10. + ms as f64 / 1000., false, || at(ms)).unwrap();
        };
        step(&mut fx, admit_ms);
        assert!(fx.late.is_some() && fx.report.live_ticks == 0);
        ticket.set(Ok(native.clone()));
        step(&mut fx, bind_ms);
        assert_eq!(fx.report.live_ticks, 0);
        let primed = fx.inst.frame;
        settled(&plan.program);
        if revoke {
            LIVE.store(false, Ordering::SeqCst);
            step(&mut fx, ready_ms);
            LIVE.store(true, Ordering::SeqCst);
            assert!(fx.report.finished && fx.report.live_ticks == 0);
            assert_eq!(fx.inst.frame, primed);
            return primed;
        }
        step(&mut fx, ready_ms);
        if ready_ms >= 500 {
            assert!(fx.report.finished && fx.report.live_ticks == 0);
            assert_eq!(fx.late.is_some(), bind_ms >= 500);
            assert_eq!(fx.inst.frame, primed);
        } else {
            assert!(!fx.report.finished && fx.late.is_none());
            assert_eq!(fx.report.live_ticks, 1);
            assert!(fx.inst.spawned_totals.iter().any(|&count| count > 0));
        }
        let first = fx.inst.frame;
        if ready_ms <= 200 {
            // A 100 ms wall advance with one simulation tick must advance only once.
            let sim = 10. + ready_ms as f64 / 1000. + 1. / 60.;
            fx.step_projected_with(&VIEW, None, sim, false, || at(ready_ms + 100)).unwrap();
            assert_eq!((fx.report.live_ticks, fx.inst.frame), (2, first + 1));
            fx.step_projected_with(&VIEW, None, sim + 1. / 60., false, || expires).unwrap();
            assert!(fx.inst.is_stopped());
        }
        first
    };
    let sample = |admit, bind, ready| run(admit, bind, ready, false);
    assert_eq!(run(0, 100, 200, true), 90, "revocation must preempt phase adjustment");
    assert_eq!(sample(0, 0, 0), 91);
    assert_eq!(sample(0, 0, 200), 103, "drawable hold counted twice");
    assert_eq!(sample(0, 100, 200), 103, "mixed bind and drawable hold");
    assert_eq!(sample(0, 499, 499), 120, "last fractional tick");
    assert_eq!(sample(0, 500, 500), 0, "expired before binding");
    assert_eq!(sample(0, 100, 500), 90, "expired while held after binding");
    let floor_wait = sample(200, 200, 200);
    assert_eq!(floor_wait, 103);
    let bind_wait = sample(0, 200, 200);
    assert_eq!(bind_wait, floor_wait, "same deadline and first live tick, different Abyss age");
}
