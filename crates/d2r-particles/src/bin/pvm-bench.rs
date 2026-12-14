//! 899 resident-set benchmark: the traversal's map-effect mix (11 mist_30x30, 11 fog_20x20, 3 FogBase,
//! 2 forest altars) with distinct per-instance native seeds, ticked at 60 Hz on one thread.
//! Usage: pvm-bench <extracted particles dir> [frames] [threads]
use d2r_particles::pvm::{EffectInstance, EffectProgram, InstanceConfig, SeedPolicy};
use std::sync::Arc;

fn main() {
    let root = std::path::PathBuf::from(std::env::args().nth(1).expect("dir"));
    let frames: usize = std::env::args().nth(2).map(|s| s.parse().unwrap()).unwrap_or(3600);
    let threads: usize = std::env::args().nth(3).map(|s| s.parse().unwrap()).unwrap_or(1);
    let set = [
        ("env/act1/outdoors/fx_act1outdoors_mist_30x30.particles", 11, None),
        ("env/act1/outdoors/fx_act1outdoors_fog_20x20.particles", 11, None),
        ("env/act1/outdoors/fx_fogbase.particles", 3, None),
        ("objects/env_stone/forest_altar/vfx_forest_altar.particles", 2, Some([0.0f32, 0.3826834, 0.0, 0.9238795])),
    ];
    let mut insts: Vec<(usize, EffectInstance)> = Vec::new();
    let t = std::time::Instant::now();
    let mut serial = 0u32;
    for (k, (f, n, owner)) in set.iter().enumerate() {
        let program = Arc::new(EffectProgram::bind(&std::fs::read(root.join(f)).unwrap()).unwrap());
        for _ in 0..*n {
            serial += 1;
            let cfg = InstanceConfig { seed: SeedPolicy::Native { root_word: serial.wrapping_mul(0x9E37_79B9) }, effect_id: serial as i32, owner_q: *owner, object_state: owner.map(|_| 0), ..Default::default() };
            insts.push((k, EffectInstance::new(program.clone(), cfg).unwrap()));
        }
    }
    let setup_ms = t.elapsed().as_secs_f64() * 1e3;
    let mut per_kind = [0f64; 4];
    let mut frame_ms = Vec::with_capacity(frames);
    for _ in 0..frames {
        let t = std::time::Instant::now();
        if threads <= 1 {
            for (k, i) in insts.iter_mut() {
                let t1 = std::time::Instant::now();
                i.tick_frame(1.0 / 60.0).unwrap();
                per_kind[*k] += t1.elapsed().as_secs_f64() * 1e3;
            }
        } else {
            let chunk = insts.len().div_ceil(threads);
            std::thread::scope(|s| {
                for c in insts.chunks_mut(chunk) {
                    s.spawn(move || {
                        for (_, i) in c {
                            i.tick_frame(1.0 / 60.0).unwrap();
                        }
                    });
                }
            });
        }
        frame_ms.push(t.elapsed().as_secs_f64() * 1e3);
    }
    let mut sorted = frame_ms.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let q = |p: f64| sorted[((sorted.len() - 1) as f64 * p) as usize];
    let mean = frame_ms.iter().sum::<f64>() / frames as f64;
    let counts = [11.0, 11.0, 3.0, 2.0];
    let alive: usize = insts.iter().map(|(_, i)| (0..i.layer_count()).map(|l| i.alive(l)).sum::<usize>()).sum();
    println!(
        "{{\"instances\":{},\"frames\":{frames},\"threads\":{threads},\"setup_ms\":{setup_ms:.2},\"frame_ms\":{{\"mean\":{mean:.4},\"p50\":{:.4},\"p95\":{:.4},\"p99\":{:.4},\"max\":{:.4}}},\"per_instance_tick_ms\":{{\"mist30\":{:.5},\"fog20\":{:.5},\"fogbase\":{:.5},\"altar\":{:.5}}},\"alive_end\":{alive}}}",
        insts.len(),
        q(0.5),
        q(0.95),
        q(0.99),
        sorted[sorted.len() - 1],
        per_kind[0] / frames as f64 / counts[0],
        per_kind[1] / frames as f64 / counts[1],
        per_kind[2] / frames as f64 / counts[2],
        per_kind[3] / frames as f64 / counts[3]
    );
}
