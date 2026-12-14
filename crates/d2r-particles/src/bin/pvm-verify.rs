//! 899 verification: run the native particle runtime and compare every frame line byte-for-byte
//! with a probe capture (`captureFrame` JSON, gallery + audit, particle limit 256).
//! Usage: pvm-verify <source.particles> <capture.jsonl|-> [--frames N] [--native-seed WORD]
//!        [--slot-add] [--owner qx,qy,qz,qw] [--state N] [--effect-id N] [--dts a,b,..] [--bench N]
//!        [--cvi N] [--allow-stubs] [--update-context off|update] [--script live.txt]
//!        [--missile FRAMES,HZ] [--camera x,y,z] [--emitter-speed-z S] [--host <D2MTX011 history|poses>]
//! `--host` runs the probe host profile (`pvm::probe_host`, flag set of the 168 skull
//! captures) with the explicit history file or rows built from the owner poses; `--emitter-speed-z`
//! moves the owner along +Z as probe main.cpp (`emitterL2W.m[2][3] = speed * frame/60`).
//! 904: `--script` replays probe live lines, one per frame:
//!        `tick <dt> [pose tx ty tz qx qy qz qw] [vel vx vy vz] [view m0..m15 w h]`.
use d2r_particles::pvm::runtime::ViewInput;
use d2r_particles::pvm::{EffectInstance, EffectProgram, InstanceConfig, SeedPolicy, SlotRule, capture};
use std::io::{BufRead, BufReader};
use std::sync::Arc;

/// Apply one probe live line to the instance; returns the frame dt.
fn apply_line(inst: &mut EffectInstance, line: &str) -> f32 {
    let mut it = line.split_whitespace();
    assert_eq!(it.next(), Some("tick"), "script line {line}");
    let dt: f32 = it.next().unwrap().parse().unwrap();
    let take = |it: &mut std::str::SplitWhitespace, n: usize| -> Vec<f32> { (0..n).map(|_| it.next().unwrap().parse::<f32>().unwrap()).collect() };
    while let Some(k) = it.next() {
        match k {
            "pose" => {
                let v = take(&mut it, 7);
                inst.set_owner_pose([v[0], v[1], v[2]], [v[3], v[4], v[5], v[6]]);
            }
            "vel" => {
                let v = take(&mut it, 3);
                inst.set_owner_velocity([v[0], v[1], v[2]]);
            }
            "view" => {
                let v = take(&mut it, 18);
                let mut view = [0f32; 16];
                view.copy_from_slice(&v[..16]);
                inst.set_view(ViewInput { view });
            }
            x => panic!("script key {x}"),
        }
    }
    dt
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 3 {
        eprintln!("usage: pvm-verify <source.particles> <capture.jsonl|-> [options]");
        std::process::exit(2);
    }
    let mut cfg = InstanceConfig::default();
    let mut frames = usize::MAX;
    let mut dts: Vec<f32> = vec![1.0f32 / 60.0];
    let mut bench = 0usize;
    let mut script: Vec<String> = Vec::new();
    let mut probe_host: Option<String> = None;
    let mut speed_z: Option<f32> = None;
    let mut host_ints: Vec<(String, i32)> = Vec::new();
    let mut update_context: Option<d2r_particles::pvm::UpdateContext> = None;
    let mut i = 3;
    while i < a.len() {
        let v = a.get(i + 1).cloned().unwrap_or_default();
        match a[i].as_str() {
            "--frames" => frames = v.parse().unwrap(),
            "--native-seed" => cfg.seed = SeedPolicy::Native { root_word: v.parse().unwrap() },
            "--slot-add" => {
                cfg.slot_rule = SlotRule::ReferenceAddsSlot;
                i += 1;
                continue;
            }
            "--no-scene-hit" => {
                cfg.no_scene_hit = true;
                i += 1;
                continue;
            }
            "--allow-stubs" => {
                cfg.allow_reference_stubs = true;
                i += 1;
                continue;
            }
            // Masked local-to-world outside init (`pvm::UpdateContext`; unset = instance default).
            "--update-context" => {
                use d2r_particles::pvm::UpdateContext as U;
                update_context = Some(match v.as_str() {
                    "off" => U::Off,
                    "update" => U::Update,
                    o => panic!("--update-context {o}: off|update"),
                });
            }
            "--owner" => {
                let q: Vec<f32> = v.split(',').map(|x| x.parse().unwrap()).collect();
                cfg.owner_q = Some([q[0], q[1], q[2], q[3]]);
            }
            "--state" => cfg.object_state = Some(v.parse().unwrap()),
            "--effect-id" => cfg.effect_id = v.parse().unwrap(),
            "--dts" => dts = v.split(',').map(|x| x.parse().unwrap()).collect(),
            "--bench" => bench = v.parse().unwrap(),
            "--cvi" => cfg.color_variant = Some(v.parse().unwrap()),
            "--script" => script = std::fs::read_to_string(&v).expect("script").lines().map(str::to_owned).collect(),
            "--missile" => {
                let m: Vec<f32> = v.split(',').map(|x| x.parse().unwrap()).collect();
                cfg.missile_frames = Some((m[0], m[1]));
            }
            "--camera" => {
                let c: Vec<f32> = v.split(',').map(|x| x.parse().unwrap()).collect();
                cfg.camera_position = [c[0], c[1], c[2]];
            }
            "--emitter-speed-z" => speed_z = Some(v.parse().unwrap()),
            "--host" => probe_host = Some(v),
            // hitend: an int host attribute before the first tick, e.g. `--host-int __a_WeaponState=0`.
            "--host-int" => {
                let (k, n) = v.split_once('=').expect("--host-int NAME=V");
                host_ints.push((k.to_owned(), n.parse().unwrap()));
            }
            x => panic!("unknown option {x}"),
        }
        i += 2;
    }
    let bytes = std::fs::read(&a[1]).expect("source");
    let t0 = std::time::Instant::now();
    let program = Arc::new(EffectProgram::bind(&bytes).expect("bind"));
    let plans = capture::plan(&program).expect("plan");
    let bind_ms = t0.elapsed().as_secs_f64() * 1e3;
    if bench > 0 {
        let mut inst = EffectInstance::new(program.clone(), cfg.clone()).expect("instance");
        let t = std::time::Instant::now();
        for k in 0..bench {
            let dt = if script.is_empty() { dts[k % dts.len()] } else { apply_line(&mut inst, &script[k % script.len()]) };
            inst.tick_frame(dt).expect("tick");
        }
        let ms = t.elapsed().as_secs_f64() * 1e3;
        let alive: usize = (0..inst.layer_count()).map(|l| inst.alive(l)).sum();
        println!("{{\"bench\":{bench},\"bind_ms\":{bind_ms:.3},\"total_ms\":{ms:.3},\"ms_per_tick\":{:.5},\"alive_end\":{alive}}}", ms / bench as f64);
        return;
    }
    let reader: Box<dyn BufRead> = if a[2] == "-" { Box::new(BufReader::new(std::io::stdin())) } else { Box::new(BufReader::new(std::fs::File::open(&a[2]).expect("capture"))) };
    let mut inst = match &probe_host {
        None => EffectInstance::new(program.clone(), cfg).expect("instance"),
        Some(h) => {
            let rows = (h != "poses").then(|| {
                let b = std::fs::read(h).expect("history");
                let n = u32::from_le_bytes(b[8..12].try_into().unwrap()) as usize;
                d2r_particles::pvm::probe_host::parse_history_d2mtx011(&b, n).expect("history")
            });
            EffectInstance::new_probe_host(program.clone(), cfg, d2r_particles::pvm::probe_host::ProbeHost::skull_capture(rows)).expect("instance")
        }
    };
    for (k, v) in &host_ints {
        inst.set_host_int(k, *v).expect("host int");
    }
    if let Some(c) = update_context {
        inst.set_update_context(c);
    }
    let mut n = 0usize;
    let mut tick_ns = 0u128;
    for line in reader.lines() {
        let line = line.unwrap();
        if !line.starts_with("{\"kind\":\"frame\"") {
            continue;
        }
        if n >= frames {
            break;
        }
        let dt = if script.is_empty() { dts[n % dts.len()] } else { apply_line(&mut inst, &script[n]) };
        if let Some(s) = speed_z {
            inst.set_owner_pose([0.0, 0.0, s * (n as f32 / 60.0)], [0.0, 0.0, 0.0, 1.0]);
        }
        let t = std::time::Instant::now();
        if let Err(e) = inst.tick_frame(dt) {
            println!("{{\"ok\":false,\"frame\":{n},\"error\":{:?}}}", e.0);
            d2r_particles::pvm::funcs::flush_trace();
            std::process::exit(1);
        }
        tick_ns += t.elapsed().as_nanos();
        let mine = inst.frame_json(&plans, n as u64, 256);
        // hitend: PVM_VERIFY_COUNTS=1 compares only the per-layer alive / spawned counts, for captures whose
        // probe seeds its random streams differently (hydra-worker D2R_HYDRA_RNG_SEED).
        if std::env::var("PVM_VERIFY_COUNTS").is_ok() {
            let a = counts(&mine);
            let b = counts(&line);
            if a != b {
                println!("{{\"ok\":false,\"frame\":{n},\"counts\":true}}");
                println!("probe : {b:?}");
                println!("native: {a:?}");
                std::process::exit(1);
            }
            n += 1;
            continue;
        }
        if mine != line {
            let k = mine.bytes().zip(line.bytes()).position(|(x, y)| x != y).unwrap_or(mine.len().min(line.len()));
            let lo = k.saturating_sub(160);
            if let Ok(d) = std::env::var("PVM_VERIFY_DUMP") {
                let _ = std::fs::write(format!("{d}.probe.json"), &line);
                let _ = std::fs::write(format!("{d}.native.json"), &mine);
            }
            println!("{{\"ok\":false,\"frame\":{n},\"offset\":{k}}}");
            println!("probe : ...{}", &line[lo..(k + 160).min(line.len())]);
            println!("native: ...{}", &mine[lo..(k + 160).min(mine.len())]);
            d2r_particles::pvm::funcs::flush_trace();
            std::process::exit(1);
        }
        n += 1;
    }
    d2r_particles::pvm::funcs::flush_trace();
    println!("{{\"ok\":true,\"frames\":{n},\"bind_ms\":{bind_ms:.3},\"ms_per_tick\":{:.5}}}", tick_ns as f64 / 1e6 / n.max(1) as f64);
}


/// hitend: (alive, spawned) per layer of one frame line.
fn counts(frame: &str) -> Vec<(u64, u64)> {
    let num = |s: &str, key: &str| s.find(key).map(|i| s[i + key.len()..].chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0)).unwrap_or(0);
    frame.split("{\"index\":").skip(1).map(|l| (num(l, "\"alive\":"), num(l, "\"spawned\":"))).collect()
}
