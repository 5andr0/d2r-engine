//! vfx-lod: CPU test of the authored LOD reaction (one launch over every installed program that calls
//! `sim.lodQueryPoint`).
//!
//! The original query returns, per particle, the scene LOD at the position plus the particle medium
//! collection's LOD bias plus the effect-instance LOD (STATIC). Vfx Quality drives that bias.
//! The viewer binds the query to the constant 0. This bin rebinds it to each probe value on a clone of the
//! program and ticks the same instance (same seed, default camera, 60 Hz):
//! - live particles per frame (mean and peak over the run), summed over layers;
//! - VM tick time.
//!
//! It also checks the runtime hook (`pvm::lod`): the unmodified program under the process-wide bias 1 must
//! give the LOD 1 rebind result, and the same inside `fixed_scope` (preparation) the LOD 0 result.
//!
//! Last, a closed-loop scene per Vfx Quality tier: every program without tick errors runs at once, and each
//! frame's live particle total (all particles, no culling: a proxy for the drawn count) sets the next frame's
//! bias by the original budget rule (`d2r_quality::vfx`).
//!
//! Usage: vfx-lod [jsonl out] [frames]. Needs `D2R_GAME_FILES` (default `%LOCALAPPDATA%/D2RVS/cache`).
use d2r_particles::pvm::funcs::FnKind;
use d2r_particles::pvm::lod;
use d2r_particles::pvm::{EffectInstance, EffectProgram, InstanceConfig, SeedPolicy};
use std::io::Write;
use std::sync::Arc;

const SYMBOL: &str = "sim.lodQueryPoint_float3_pCtxS";
const PROBES: [f32; 4] = [0.0, 0.25, 0.5, 1.0];

struct Run {
    mean: f64,
    peak: usize,
    ms: f64,
    error: Option<String>,
}

fn rebind(program: &EffectProgram, lod: f32) -> EffectProgram {
    let mut p = program.clone();
    for layer in &mut p.layers {
        for scope in [&mut layer.init, &mut layer.physics, &mut layer.time_fixed, &mut layer.time_varying] {
            for f in &mut scope.functions {
                if f.symbol == SYMBOL {
                    f.kind = FnKind::BetaHost(lod);
                }
            }
        }
    }
    p
}

fn run(program: EffectProgram, frames: usize, seed: u32) -> Run {
    let cfg = InstanceConfig { seed: SeedPolicy::Native { root_word: seed }, effect_id: 1, allow_reference_stubs: true, ..Default::default() };
    let mut inst = match EffectInstance::new(Arc::new(program), cfg) {
        Ok(i) => i,
        Err(e) => return Run { mean: 0.0, peak: 0, ms: 0.0, error: Some(format!("new: {e:?}")) },
    };
    let (mut sum, mut peak) = (0usize, 0usize);
    let t = std::time::Instant::now();
    for frame in 0..frames {
        if let Err(e) = inst.tick_frame(1.0 / 60.0) {
            return Run { mean: sum as f64 / frame.max(1) as f64, peak, ms: t.elapsed().as_secs_f64() * 1e3, error: Some(format!("tick {frame}: {e:?}")) };
        }
        let alive: usize = (0..inst.layer_count()).map(|l| inst.alive(l)).sum();
        sum += alive;
        peak = peak.max(alive);
    }
    Run { mean: sum as f64 / frames as f64, peak, ms: t.elapsed().as_secs_f64() * 1e3, error: None }
}

fn main() {
    if std::env::var_os(d2r_assets::gamefiles::ENV).is_none() {
        if let Some(l) = std::env::var_os("LOCALAPPDATA") {
            // SAFETY: single-threaded start, before any other thread exists.
            unsafe { std::env::set_var(d2r_assets::gamefiles::ENV, std::path::Path::new(&l).join("D2RVS/cache")) };
        }
    }
    let files = match d2r_assets::gamefiles::init_from_env() {
        Ok(Some(f)) => f,
        other => {
            eprintln!("vfx-lod: GameFiles unavailable: {:?}", other.err());
            std::process::exit(2);
        }
    };
    let mut out = std::env::args().nth(1).map(|p| std::io::BufWriter::new(std::fs::File::create(p).expect("output file")));
    let frames: usize = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(240);
    let paths: Vec<String> = files.paths().filter(|p| p.ends_with(".particles")).map(str::to_owned).collect();
    let (mut users, mut errors, mut reacting) = (0usize, 0usize, 0usize);
    let (mut hook_checked, mut hook_mismatch, mut fixed_mismatch) = (0usize, 0usize, 0usize);
    let mut totals = [0f64; PROBES.len()];
    let mut times = [0f64; PROBES.len()];
    let mut rows = Vec::new();
    let mut scene: Vec<(EffectProgram, u32)> = Vec::new();
    for (k, p) in paths.iter().enumerate() {
        let Ok(bytes) = files.read(p) else { continue };
        let Ok(program) = EffectProgram::bind(&bytes) else { continue };
        let calls = program.layers.iter().any(|l| l.scopes().iter().any(|s| s.functions.iter().any(|f| f.symbol == SYMBOL)));
        if !calls {
            continue;
        }
        users += 1;
        let seed = (k as u32 + 1).wrapping_mul(0x9E37_79B9);
        let runs: Vec<Run> = PROBES.iter().map(|lod| run(rebind(&program, *lod), frames, seed)).collect();
        if let Some(e) = runs.iter().find_map(|r| r.error.clone()) {
            errors += 1;
            if let Some(o) = out.as_mut() {
                writeln!(o, "{}", serde_json::json!({"path": p, "error": e})).unwrap();
            }
            continue;
        }
        // The runtime hook: process-wide bias 1 on the unmodified program, then the same in a preparation scope.
        lod::set_bias(1.0);
        let hooked = run(program.clone(), frames, seed);
        let fixed = {
            let _scope = lod::fixed_scope();
            run(program.clone(), frames, seed)
        };
        lod::set_bias(0.0);
        hook_checked += 1;
        let same = |a: &Run, b: &Run| a.error.is_none() && (a.mean - b.mean).abs() < 1e-9 && a.peak == b.peak;
        if !same(&hooked, &runs[PROBES.len() - 1]) {
            hook_mismatch += 1;
            println!("HOOK MISMATCH {p}: bias 1 mean {} peak {} vs rebind {} {}", hooked.mean, hooked.peak, runs[PROBES.len() - 1].mean, runs[PROBES.len() - 1].peak);
        }
        if !same(&fixed, &runs[0]) {
            fixed_mismatch += 1;
            println!("FIXED-SCOPE MISMATCH {p}: mean {} peak {} vs LOD 0 {} {}", fixed.mean, fixed.peak, runs[0].mean, runs[0].peak);
        }
        for (i, r) in runs.iter().enumerate() {
            totals[i] += r.mean;
            times[i] += r.ms;
        }
        let differs = runs.iter().any(|r| (r.mean - runs[0].mean).abs() > 1e-9 || r.peak != runs[0].peak);
        reacting += differs as usize;
        let row = serde_json::json!({
            "path": p,
            "mean": runs.iter().map(|r| r.mean).collect::<Vec<_>>(),
            "peak": runs.iter().map(|r| r.peak).collect::<Vec<_>>(),
            "ms": runs.iter().map(|r| r.ms).collect::<Vec<_>>(),
            "reacts": differs,
        });
        if let Some(o) = out.as_mut() {
            writeln!(o, "{row}").unwrap();
        }
        rows.push((p.clone(), runs[0].mean, runs[PROBES.len() - 1].mean));
        scene.push((program, seed));
    }
    println!("programs calling {SYMBOL}: {users}; tick errors {errors}; react to the LOD value {reacting}; {frames} frames at 60 Hz each");
    println!("runtime hook: {hook_checked} programs; bias 1 differs from the LOD 1 rebind in {hook_mismatch}; fixed scope differs from LOD 0 in {fixed_mismatch}");
    for (i, lod) in PROBES.iter().enumerate() {
        println!("LOD {lod:4}: mean live particles summed over programs {:10.1} ({:6.1} % of LOD 0); VM tick total {:8.1} ms", totals[i], 100.0 * totals[i] / totals[0].max(1e-9), times[i]);
    }
    rows.sort_by(|a, b| (b.1 - b.2).partial_cmp(&(a.1 - a.2)).unwrap());
    println!("== largest reductions (mean live at LOD 0 -> LOD 1)");
    for (p, a, b) in rows.iter().take(25) {
        println!("{a:9.1} -> {b:9.1}  {p}");
    }
    let grows: Vec<_> = rows.iter().filter(|r| r.2 > r.1 + 1e-9).collect();
    println!("== programs with more particles at LOD 1: {}", grows.len());
    for (p, a, b) in grows.iter().take(10) {
        println!("{a:9.1} -> {b:9.1}  {p}");
    }
    println!("== closed-loop scene: {} programs at once, {frames} frames, count = live particles of the previous frame", scene.len());
    for stored in (0..=4).rev() {
        let tier = d2r_quality::vfx::Tier(stored);
        lod::set_bias(0.0);
        let mut insts: Vec<EffectInstance> = scene
            .iter()
            .filter_map(|(prog, seed)| {
                let cfg = InstanceConfig { seed: SeedPolicy::Native { root_word: *seed }, effect_id: 1, allow_reference_stubs: true, ..Default::default() };
                EffectInstance::new(Arc::new(prog.clone()), cfg).ok()
            })
            .collect();
        let (mut sum, mut peak, mut biased, mut bias_sum, mut failed) = (0usize, 0usize, 0usize, 0f64, 0usize);
        let mut vm = 0f64;
        for _ in 0..frames {
            let t = std::time::Instant::now();
            let mut count = 0usize;
            for inst in insts.iter_mut() {
                if inst.tick_frame(1.0 / 60.0).is_err() {
                    failed += 1;
                    continue;
                }
                count += (0..inst.layer_count()).map(|l| inst.alive(l)).sum::<usize>();
            }
            vm += t.elapsed().as_secs_f64() * 1e3;
            let b = tier.bias(count as u64, 1.0);
            lod::set_bias(b);
            sum += count;
            peak = peak.max(count);
            biased += (b > 0.0) as usize;
            bias_sum += b as f64;
        }
        lod::set_bias(0.0);
        let (lo, hi) = tier.window();
        println!(
            "{:9} window {lo}..{hi}: mean live {:8.1} peak {peak:6}; biased frames {biased:4}/{frames} mean bias {:.3}; VM {vm:8.1} ms ({:.2} ms/frame){}",
            tier.word(),
            sum as f64 / frames as f64,
            bias_sum / frames as f64,
            vm / frames as f64,
            if failed > 0 { format!("; tick failures {failed}") } else { String::new() }
        );
    }
    if hook_mismatch + fixed_mismatch > 0 {
        std::process::exit(1);
    }
}
