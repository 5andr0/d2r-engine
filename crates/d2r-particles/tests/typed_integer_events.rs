//! sorclight guard: the shared lightning caster (light_cast_2 / lightningcast_02) keeps its MainBranch
//! electrical layer (layer 12) alive only with the named integer event payload transport
//! (`pvm::typed_integer_events`, PORT of the accepted Telekinesis capture profile `D2R_TELE_TYPED_INT=1`).
//!
//! Runs the original program from the installed game files (`D2R_GAME_FILES`).
//! - default (ON): MainBranch peak > 0 (prototype typed01: peak 288 in the inspection host).
//! - `D2R_TYPED_INT=0`: MainBranch peak 0 (the former single carrier, the zip -20 state).
use d2r_particles::pvm::{EffectInstance, EffectProgram, InstanceConfig};
use std::sync::Arc;

fn source() -> Vec<u8> {
    let rel = "data/hd/vfx/particles/overlays/sorceress/light_cast_2/lightningcast_02.particles";
    d2r_assets::gamefiles::require().read_io(rel).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

#[test]
fn light_cast_2_mainbranch_needs_named_integer_payloads() {
    let bytes = source();
    let program = Arc::new(EffectProgram::bind(&bytes).expect("bind"));
    assert!(program.unresolved_functions.is_empty(), "{:?}", program.unresolved_functions);
    let cfg = InstanceConfig { allow_reference_stubs: true, ..Default::default() };
    let mut inst = EffectInstance::new(program, cfg).expect("instance");
    let layers = inst.layer_count();
    let mut peak = vec![0usize; layers];
    for _ in 0..120 {
        inst.tick_frame(1.0 / 60.0).expect("tick");
        for (l, p) in peak.iter_mut().enumerate() {
            *p = (*p).max(inst.alive(l));
        }
    }
    let on = d2r_particles::pvm::typed_integer_events::on();
    eprintln!("typedint {} peak per layer {:?}", if on { "ON" } else { "OFF" }, peak);
    assert!(layers > 12);
    if on {
        assert!(peak[12] > 0, "MainBranch (layer 12) stays empty with the named transport: {peak:?}");
    } else {
        assert_eq!(peak[12], 0, "MainBranch without the named transport: {peak:?}");
    }
}

/// Census (ignored; run ON and with `D2R_TYPED_INT=0`, then diff): peak population per layer of every
/// `.particles` under `D2R_CENSUS_DIR` over 240 frames, one line per file into `D2R_CENSUS_OUT`.
#[test]
#[ignore]
fn census() {
    let (Ok(dir), Ok(out)) = (std::env::var("D2R_CENSUS_DIR"), std::env::var("D2R_CENSUS_OUT")) else { return };
    fn walk(d: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "particles") {
                out.push(p);
            }
        }
    }
    let root = std::path::PathBuf::from(dir);
    let mut files = Vec::new();
    walk(&root, &mut files);
    files.sort();
    let mut lines = String::new();
    for f in &files {
        let rel = f.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let Ok(program) = EffectProgram::bind(&std::fs::read(f).unwrap()) else { continue };
        if !program.unresolved_functions.is_empty() {
            continue;
        }
        let Ok(mut inst) = EffectInstance::new(Arc::new(program), InstanceConfig { allow_reference_stubs: true, ..Default::default() }) else { continue };
        let mut peak = vec![0usize; inst.layer_count()];
        let mut err = String::new();
        for _ in 0..240 {
            if let Err(e) = inst.tick_frame(1.0 / 60.0) {
                err = e.0;
                break;
            }
            for (l, p) in peak.iter_mut().enumerate() {
                *p = (*p).max(inst.alive(l));
            }
        }
        lines += &format!("{rel}\t{peak:?}\t{err}\n");
    }
    std::fs::write(out, lines).unwrap();
}
