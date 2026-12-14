//! well (2026-12-08) CPU probe: the installed well/shrine liquid programs under a live `__a_ObjectState`
//! timeline (the server's well modes: Neutral 0 full, Operating 1 after one drink, Opened 2 after two, D2MOO
//! `OBJECTS_OperateFunction22_Well`). For every drawn layer prints live counts and the first particle's float
//! fields at sample frames, so the per-state water position and scale can be read from the program itself.
//! Usage: well_state <program.particles> [switches like 0@0,1@120,2@300,0@500] [frames] [layer list]
use d2r_particles::pvm::{EffectInstance, EffectProgram, InstanceConfig, SeedPolicy, SlotRule};
use std::sync::Arc;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&a[1]).expect("program");
    let sw: Vec<(usize, i32)> = a
        .get(2)
        .map_or("0@0,1@120,2@300,0@500", |s| s.as_str())
        .split(',')
        .map(|p| {
            let (s, f) = p.split_once('@').unwrap();
            (f.parse().unwrap(), s.parse().unwrap())
        })
        .collect();
    let frames: usize = a.get(3).map_or(700, |v| v.parse().unwrap());
    let only: Option<Vec<u64>> = a.get(4).map(|s| s.split(',').map(|v| v.parse().unwrap()).collect());
    let program = Arc::new(EffectProgram::bind(&bytes).expect("bind"));
    let plans = d2r_particles::pvm::capture::plan(&program).expect("plan");
    let cfg = InstanceConfig {
        seed: SeedPolicy::Native { root_word: 0 },
        slot_rule: SlotRule::ReferenceAddsSlot,
        owner_q: Some([0.0, 0.3826834, 0.0, 0.9238795]),
        allow_reference_stubs: true,
        object_state: Some(sw[0].1),
        ..Default::default()
    };
    let mut inst = EffectInstance::new(program.clone(), cfg).expect("instance");
    let mut samples: Vec<usize> = vec![1, 30, 60];
    for &(f, _) in &sw {
        for d in [0usize, 2, 10, 30, 60, 119, 170] {
            samples.push(f + d);
        }
    }
    for f in 0..frames {
        if let Some((_, s)) = sw.iter().find(|(at, _)| *at == f) {
            inst.cfg.object_state = Some(*s);
        }
        inst.tick_frame(1.0 / 60.0).expect("tick");
        if !samples.contains(&f) {
            continue;
        }
        let alive: Vec<String> = (0..inst.layer_count()).filter(|l| inst.alive(*l) > 0).map(|l| format!("{l}:{}", inst.alive(l))).collect();
        println!("frame {f:4} state {:?} alive [{}]", inst.cfg.object_state, alive.join(" "));
        let j: serde_json::Value = serde_json::from_str(&inst.frame_json(&plans, f as u64, 4096)).expect("json");
        for l in j["layers"].as_array().into_iter().flatten() {
            let idx = l["index"].as_u64().unwrap_or(99);
            if only.as_ref().is_some_and(|o| !o.contains(&idx)) {
                continue;
            }
            for (pi, p) in l["particles"].as_array().into_iter().flatten().take(2).enumerate() {
                let fl: Vec<String> = p["fields"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|x| x["words"].is_array())
                    .map(|x| {
                        let w: Vec<f32> = x["words"].as_array().unwrap().iter().map(|v| f32::from_bits(v.as_u64().unwrap() as u32)).collect();
                        let t = x["type"].as_u64().unwrap_or(0);
                        let n = match t { 31 | 26 | 25 | 1 => 1, 33 => 3, _ => 4 };
                        format!("{}={:?}", x["field"].as_str().unwrap_or("?"), &w[..n].iter().map(|v| (v * 1000.0).round() / 1000.0).collect::<Vec<_>>())
                    })
                    .collect();
                println!("   L{idx} p{pi} {}", fl.join(" "));
            }
        }
    }
}
