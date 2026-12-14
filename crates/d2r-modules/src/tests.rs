//! modules CPU tests: parallel ordering, dependency waits, phase gates, failure isolation, timeouts,
//! switches and timing records.

use super::*;
use std::sync::Barrier;
use std::sync::atomic::AtomicUsize;

fn ok<T: Any + Send>(v: T) -> Result<Handle, String> {
    Ok(Box::new(v))
}

fn no_env(_: &str) -> Option<String> {
    None
}

const LONG: Duration = Duration::from_secs(10);

#[test]
fn independent_modules_run_in_parallel() {
    // Both inits wait on one barrier: they can only pass it when both run at the same time.
    let barrier = Arc::new(Barrier::new(2));
    let mut r = Registry::new();
    for name in ["a", "b"] {
        let b = barrier.clone();
        r.add(FnModule::new(name, Phase::Cpu, move |_| {
            b.wait();
            ok(name)
        }));
    }
    let boot = r.start_with(&Switches::default(), &no_env);
    boot.open(Phase::Cpu);
    boot.wait_all(LONG).unwrap();
    assert_eq!(boot.take::<&str>("a"), Some("a"));
    assert_eq!(boot.take::<&str>("b"), Some("b"));
    // Each handle is taken once.
    assert_eq!(boot.take::<&str>("a"), None);
}

#[test]
fn dependencies_finish_first_and_share_services() {
    let order = Arc::new(Mutex::new(Vec::new()));
    let mut r = Registry::new();
    let o = order.clone();
    // Registered before its dependency on purpose.
    r.add(
        FnModule::new("ui", Phase::Cpu, move |ctx| {
            let tables = ctx.require::<Vec<u32>>()?;
            o.lock().unwrap().push("ui");
            ok(tables.len())
        })
        .after(&["tables"]),
    );
    let o = order.clone();
    r.add(FnModule::new("tables", Phase::Cpu, move |ctx| {
        std::thread::sleep(Duration::from_millis(30));
        ctx.provide(vec![1u32, 2, 3]);
        o.lock().unwrap().push("tables");
        ok(())
    }));
    let boot = r.start_with(&Switches::default(), &no_env);
    boot.open(Phase::Cpu);
    assert_eq!(boot.wait_take::<usize>("ui", LONG).unwrap(), 3);
    assert_eq!(*order.lock().unwrap(), ["tables", "ui"]);
    let t = boot.timings();
    let (tables, ui) = (&t[1], &t[0]);
    assert!(ui.started_ms.unwrap() >= tables.finished_ms.unwrap());
}

#[test]
fn phases_gate_the_start() {
    let ran = Arc::new(AtomicUsize::new(0));
    let mut r = Registry::new();
    let n = ran.clone();
    r.add(FnModule::new("gpu", Phase::Device, move |ctx| {
        n.fetch_add(1, Ordering::SeqCst);
        ok(*ctx.require::<u64>()?)
    }));
    let boot = r.start_with(&Switches::default(), &no_env);
    boot.open(Phase::Cpu);
    // Its phase is not open: a wait times out and leaves it waiting, wait_all skips it.
    let late = boot.wait("gpu", Duration::from_millis(20)).unwrap_err();
    assert_eq!(late.status, Status::Waiting);
    boot.wait_all(Duration::from_millis(20)).unwrap();
    assert_eq!(ran.load(Ordering::SeqCst), 0);
    boot.provide(7u64);
    boot.open(Phase::Device);
    assert_eq!(boot.wait_take::<u64>("gpu", LONG).unwrap(), 7);
    assert!(boot.is_open(Phase::Config) && boot.is_open(Phase::Cpu));
}

#[test]
fn a_failure_or_panic_disables_only_that_module_and_its_dependents() {
    let mut r = Registry::new();
    r.add(FnModule::new("broken", Phase::Cpu, |_| Err("no tables".into())));
    r.add(FnModule::new("panics", Phase::Cpu, |_| -> Result<Handle, String> { panic!("boom") }));
    r.add(FnModule::new("needs_broken", Phase::Cpu, |_| ok(())).after(&["broken"]));
    r.add(FnModule::new("needs_needs", Phase::Cpu, |_| ok(())).after(&["needs_broken"]));
    r.add(FnModule::new("needs_missing", Phase::Cpu, |_| ok(())).after(&["not_linked"]));
    r.add(FnModule::new("fine", Phase::Cpu, |_| ok(5u8)));
    let boot = r.start_with(&Switches::default(), &no_env);
    boot.open(Phase::Ready);
    boot.wait_all(LONG).unwrap();
    assert_eq!(boot.status("broken"), Some(Status::Failed("no tables".into())));
    assert_eq!(boot.status("panics"), Some(Status::Failed("panicked: boom".into())));
    assert_eq!(boot.status("needs_broken"), Some(Status::Skipped("dependency broken failed".into())));
    assert_eq!(boot.status("needs_needs"), Some(Status::Skipped("dependency needs_broken skipped".into())));
    assert_eq!(boot.status("needs_missing"), Some(Status::Skipped("dependency not_linked not linked".into())));
    assert_eq!(boot.take::<u8>("fine"), Some(5));
    assert!(boot.wait_take::<()>("broken", LONG).unwrap_err().contains("failed (no tables)"));
}

#[test]
fn cycles_fail_and_duplicates_are_refused() {
    let mut r = Registry::new();
    r.add(FnModule::new("x", Phase::Cpu, |_| ok(())).after(&["y"]));
    r.add(FnModule::new("y", Phase::Cpu, |_| ok(())).after(&["x"]));
    r.add(FnModule::new("z", Phase::Cpu, |_| ok(1u8)));
    r.add(FnModule::new("z", Phase::Cpu, |_| ok(2u8)));
    let boot = r.start_with(&Switches::default(), &no_env);
    boot.open(Phase::Cpu);
    boot.wait_all(LONG).unwrap();
    assert_eq!(boot.status("x"), Some(Status::Failed("dependency cycle".into())));
    assert_eq!(boot.status("y"), Some(Status::Failed("dependency cycle".into())));
    assert_eq!(boot.take::<u8>("z"), Some(1));
    assert!(boot.report()[0].contains("MODULE z refused: duplicate module id"));
}

#[test]
fn a_timeout_leaves_the_module_running_and_a_later_wait_gets_it() {
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let rx = Mutex::new(rx);
    let mut r = Registry::new();
    r.add(FnModule::new("slow", Phase::Cpu, move |_| {
        rx.lock().unwrap().recv().map_err(|e| e.to_string())?;
        ok("late")
    }));
    let boot = r.start_with(&Switches::default(), &no_env);
    boot.open(Phase::Cpu);
    let t = Instant::now();
    let late = boot.wait("slow", Duration::from_millis(40)).unwrap_err();
    assert!(t.elapsed() >= Duration::from_millis(40) && t.elapsed() < Duration::from_secs(5));
    assert_eq!(late.status, Status::Running);
    assert!(late.to_string().starts_with("module slow still running after"));
    assert!(boot.wait_all(Duration::from_millis(10)).is_err());
    tx.send(()).unwrap();
    assert_eq!(boot.wait_take::<&str>("slow", LONG).unwrap(), "late");
    // The root's blocked time is recorded.
    assert!(boot.timings()[0].blocked_ms >= 40.);
}

#[test]
fn runtime_switches_turn_modules_off_with_their_dependents() {
    let env = |var: &str| match var {
        "D2R_MODULE_AUDIO_DEVICE" => Some("0".to_owned()),
        "D2R_BESTIARY_VIEW" => Some("0".to_owned()),
        _ => None,
    };
    let mut r = Registry::new();
    r.add(FnModule::new("audio-device", Phase::Cpu, |_| ok(())));
    r.add(FnModule::new("bestiary", Phase::Device, |_| ok(())).legacy("D2R_BESTIARY_VIEW"));
    r.add(FnModule::new("automap", Phase::Cpu, |_| ok(())));
    r.add(FnModule::new("music", Phase::Cpu, |_| ok(())).after(&["audio-device"]));
    r.add(FnModule::new("hud", Phase::Cpu, |_| ok(())));
    let boot = r.start_with(&Switches::parse(Some("-automap")), &env);
    boot.open(Phase::Ready);
    boot.wait_all(LONG).unwrap();
    assert_eq!(boot.status("audio-device"), Some(Status::Off("D2R_MODULE_AUDIO_DEVICE=0".into())));
    assert_eq!(boot.status("bestiary"), Some(Status::Off("D2R_BESTIARY_VIEW=0".into())));
    assert_eq!(boot.status("automap"), Some(Status::Off("D2R_MODULES=-automap".into())));
    assert_eq!(boot.status("music"), Some(Status::Skipped("dependency audio-device off".into())));
    assert_eq!(boot.status("hud"), Some(Status::Done));
    assert_eq!(boot.wait("unknown", LONG), Ok(Status::Off("not linked".into())));
    assert!(!boot.linked("unknown") && boot.linked("hud"));
}

#[test]
fn switch_parsing() {
    assert_eq!(Switches::parse(None), Switches::default());
    assert_eq!(Switches::parse(Some("  ")), Switches::default());
    let s = Switches::parse(Some("only: Bestiary ,hud"));
    let m = FnModule::new("bestiary", Phase::Cpu, |_| ok(()));
    let other = FnModule::new("automap", Phase::Cpu, |_| ok(()));
    assert_eq!(s.off_reason(&m, &no_env), None);
    assert_eq!(s.off_reason(&other, &no_env), Some("D2R_MODULES only-list".into()));
    let s = Switches::parse(Some("-A, -b,c"));
    assert_eq!(s.off_reason(&FnModule::new("a", Phase::Cpu, |_| ok(())), &no_env), Some("D2R_MODULES=-a".into()));
    assert_eq!(s.off_reason(&FnModule::new("c", Phase::Cpu, |_| ok(())), &no_env), None);
    // Legacy values: 0 / off / false / no switch off; anything else (1, rule, …) keeps the module.
    let legacy = FnModule::new("v", Phase::Cpu, |_| ok(())).legacy("D2R_X");
    for (v, off) in [("0", true), ("off", true), ("OFF", true), ("false", true), ("1", false), ("rule", false)] {
        let env = move |var: &str| (var == "D2R_X").then(|| v.to_owned());
        assert_eq!(Switches::default().off_reason(&legacy, &env).is_some(), off, "{v}");
    }
}

#[test]
fn timing_lines_name_every_module() {
    let mut r = Registry::new();
    r.add(FnModule::new("first", Phase::Config, |_| {
        std::thread::sleep(Duration::from_millis(15));
        ok(())
    }));
    r.add(FnModule::new("second", Phase::Cpu, |_| ok(())).after(&["first"]));
    r.add(FnModule::new("later", Phase::Ui, |_| ok(())));
    let boot = r.start_with(&Switches::default(), &no_env);
    boot.open(Phase::Cpu);
    boot.wait_all(LONG).unwrap();
    let t = boot.timings();
    assert!(t[0].run_ms.unwrap() >= 15.);
    assert!(t[1].eligible_ms.unwrap() >= t[0].finished_ms.unwrap());
    assert_eq!(t[2].status, Status::Waiting);
    let lines = boot.report();
    assert!(lines[0].starts_with("MODULE first done phase config start +"), "{}", lines[0]);
    assert!(lines[2].starts_with("MODULE later waiting phase ui start +- ms"), "{}", lines[2]);
    assert!(lines[3].starts_with("MODULES 2/3 done"), "{}", lines[3]);
    assert!(lines[3].contains("slowest first"), "{}", lines[3]);
}

#[test]
fn inits_never_run_on_the_root_thread_and_see_cancel() {
    let root = std::thread::current().id();
    let mut r = Registry::new();
    r.add(FnModule::new("where", Phase::Cpu, move |ctx| {
        assert_ne!(std::thread::current().id(), root);
        assert_eq!(std::thread::current().name(), Some("module where"));
        assert_eq!(ctx.name(), "where");
        ok(ctx.cancelled())
    }));
    let boot = r.start_with(&Switches::default(), &no_env);
    boot.cancel();
    boot.open(Phase::Cpu);
    assert!(boot.wait_take::<bool>("where", LONG).unwrap());
}

#[test]
fn a_wrong_handle_type_is_reported() {
    let mut r = Registry::new();
    r.add(FnModule::new("n", Phase::Cpu, |_| ok(1u32)));
    let boot = r.start_with(&Switches::default(), &no_env);
    boot.open(Phase::Cpu);
    assert!(boot.wait_take::<String>("n", LONG).unwrap_err().contains("another type"));
}
