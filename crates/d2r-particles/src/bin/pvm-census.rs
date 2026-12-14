//! 899 coverage census: bind every `.particles` under a directory and run 600 native frames.
//! Prints one JSON line per file (bind error, unported functions, run error, alive, ms/tick).
use d2r_particles::pvm::{EffectInstance, EffectProgram, InstanceConfig};
use std::sync::Arc;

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
fn main() {
    let root = std::path::PathBuf::from(std::env::args().nth(1).expect("dir"));
    let mut files = Vec::new();
    walk(&root, &mut files);
    files.sort();
    let (mut ok, mut total) = (0, 0);
    let mut missing: std::collections::BTreeMap<String, usize> = Default::default();
    for f in &files {
        total += 1;
        let rel = f.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let bytes = std::fs::read(f).unwrap();
        let program = match EffectProgram::bind(&bytes) {
            Ok(p) => Arc::new(p),
            Err(e) => {
                println!("{{\"file\":{rel:?},\"bind\":{:?}}}", e.0);
                continue;
            }
        };
        if !program.unresolved_functions.is_empty() {
            for n in &program.unresolved_functions {
                *missing.entry(n.clone()).or_default() += 1;
            }
            println!("{{\"file\":{rel:?},\"unported\":{:?}}}", program.unresolved_functions);
            continue;
        }
        let stubs = program.reference_stubs.clone();
        // 904: verified reference warn-and-zero stubs are allowed here and listed per file.
        let mut inst = match EffectInstance::new(program, InstanceConfig { allow_reference_stubs: true, ..Default::default() }) {
            Ok(i) => i,
            Err(e) => {
                println!("{{\"file\":{rel:?},\"instance\":{:?}}}", e.0);
                continue;
            }
        };
        let t = std::time::Instant::now();
        let mut err = None;
        for _ in 0..600 {
            if let Err(e) = inst.tick_frame(1.0 / 60.0) {
                err = Some(e.0);
                break;
            }
        }
        let ms = t.elapsed().as_secs_f64() * 1e3 / 600.0;
        let alive: usize = (0..inst.layer_count()).map(|l| inst.alive(l)).sum();
        match err {
            Some(e) => println!("{{\"file\":{rel:?},\"run\":{e:?}}}"),
            None => {
                ok += 1;
                println!("{{\"file\":{rel:?},\"ok\":true,\"alive\":{alive},\"ms_per_tick\":{ms:.4},\"reference_stubs\":{stubs:?}}}");
            }
        }
    }
    println!("{{\"summary\":{{\"files\":{total},\"run_ok\":{ok},\"unported\":{missing:?}}}}}");
}
